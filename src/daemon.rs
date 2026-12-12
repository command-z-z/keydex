//! Local IPC for one active Keydex session per user.
mod child;
mod hooks;
mod inspect;
mod server;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    path::PathBuf,
    process::Command,
    time::Duration,
};

const MAX_REQUEST: usize = 128 * 1024;
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
const VERBS: &[&str] = &[
    "daemon", "watch", "status", "run", "toggle", "query", "macro", "reload", "stop", "cancel",
];
const MODES: &[&str] = &[
    "hints",
    "grid",
    "recursive_grid",
    "bisect",
    "scroll",
    "vim",
    "monitor",
    "monitor_select",
    "monitor-select",
    "mode",
];
type Step = Vec<String>;
type Macros = BTreeMap<String, Vec<Step>>;

const HELP: &str = "Keydex session service

  keydex daemon                   Run the service in the foreground
  keydex status                   Show the current mode and available macros as JSON
  keydex watch [--event LIST] [--mode LIST]  Stream JSON events, optionally filtered
  keydex run MODE [OPTIONS]       Run a mode and wait for its result
  keydex toggle [MODE [OPTIONS]]  Same arguments cancel, different ones switch in one step
  keydex cancel                   Cancel the active mode and remaining macro steps
  keydex query MODE [OPTIONS]     Dump hints, grid, vim or monitors without input
  keydex query app|window|cursor  Inspect the active app, window or pointer (Hyprland)
  keydex macro NAME [--dry-run]   Run a named sequence from [macros]
  keydex reload                   Check the config and reload macros
  keydex stop                     Cancel the active mode and stop the daemon

When the daemon is offline, toggle and query run the mode directly.
Use --dry-run after MODE for previews. See keydex --help for mode options.";

#[derive(Parser)]
#[command(name = "keydex watch", disable_help_flag = true)]
struct WatchFilter {
    #[arg(long, value_delimiter = ',', value_parser = ["status","started","step","finished","cancelled","failed","reloaded","stopped"])]
    event: Vec<String>,
    #[arg(long, value_delimiter = ',', value_parser = clap::builder::PossibleValuesParser::new(MODES.iter().copied().chain(["app","window","cursor"])))]
    mode: Vec<String>,
}

impl WatchFilter {
    fn accepts(&self, event: &str, mode: Option<&str>) -> bool {
        (self.event.is_empty() || self.event.iter().any(|v| v == event))
            && (self.mode.is_empty() || self.mode.iter().any(|v| Some(v.as_str()) == mode))
    }
}

enum Request {
    Status,
    Watch(WatchFilter),
    Run(Step),
    Toggle(Step),
    Query(Step),
    Macro(String, bool),
    Cancel,
    Reload,
    Stop,
}

impl Request {
    // Validate on both ends. No control-plane command may be a child step.
    fn parse(args: &[String]) -> Result<Self> {
        let (verb, rest) = args.split_first().context("missing IPC command")?;
        Ok(match verb.as_str() {
            "status" if rest.is_empty() => Self::Status,
            "watch" => Self::Watch(WatchFilter::try_parse_from(args)?),
            "reload" if rest.is_empty() => Self::Reload,
            "cancel" if rest.is_empty() => Self::Cancel,
            "stop" if rest.is_empty() => Self::Stop,
            "run" | "toggle" => {
                let mut step = rest.to_vec();
                if verb == "toggle" && step.first().is_none_or(|s| s.starts_with('-')) {
                    step.insert(0, "hints".into());
                }
                validate_step(&step)?;
                if verb == "run" {
                    Self::Run(step)
                } else {
                    Self::Toggle(step)
                }
            }
            "query" if inspect::accepts(rest) => Self::Query(rest.to_vec()),
            "query" => {
                let mut step = rest.to_vec();
                let mode = step
                    .first_mut()
                    .context("usage: keydex query MODE [OPTIONS]")?;
                if mode == "monitors" {
                    *mode = "monitor".into();
                }
                ensure!(
                    matches!(
                        mode.as_str(),
                        "hints" | "grid" | "recursive_grid" | "bisect" | "vim" | "monitor"
                    ),
                    "query requires a navigation mode, vim, monitors, app, window or cursor"
                );
                step.push("--dump".into());
                validate_step(&step)?;
                Self::Query(step)
            }
            "macro" if rest.len() == 1 || (rest.len() == 2 && rest[1] == "--dry-run") => {
                check_name(&rest[0])?;
                Self::Macro(rest[0].clone(), rest.len() == 2)
            }
            _ => bail!("invalid arguments. Run keydex daemon --help"),
        })
    }
}

fn validate_step(args: &[String]) -> Result<crate::Cli> {
    let mode = args.first().context("missing mode")?;
    ensure!(MODES.contains(&mode.as_str()), "expected a Keydex mode");
    ensure!(
        args.len() <= 64
            && args.iter().all(|v| !v.contains('\0'))
            && args.iter().map(String::len).sum::<usize>() < MAX_REQUEST,
        "invalid or oversized mode arguments"
    );
    let cli = crate::Cli::try_parse_from(
        std::iter::once("keydex").chain(args.iter().map(String::as_str)),
    )?;
    crate::validate_mode_options(&cli)?;
    ensure!(
        cli.targets.as_deref() != Some("-"),
        "stdin targets require the standalone CLI"
    );
    ensure!(
        cli.config.as_ref().is_none_or(|p| p.is_absolute()),
        "daemon config paths must be absolute"
    );
    Ok(cli)
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        (1..=64).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')),
        "invalid macro name"
    );
    Ok(())
}

fn parse_macros(text: &str) -> Result<Macros> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        macros: Macros,
        #[serde(default)]
        modes: BTreeMap<String, serde::de::IgnoredAny>,
    }
    let Config { macros, modes } = toml::from_str(text)?;
    for (name, steps) in &macros {
        check_name(name)?;
        ensure!(
            (1..=32).contains(&steps.len()),
            "macro {name} requires 1 to 32 steps"
        );
        for (index, step) in steps.iter().enumerate() {
            let cli =
                validate_step(step).with_context(|| format!("macro {name}, step {}", index + 1))?;
            ensure!(!cli.repeat, "macro {name} cannot use --repeat or -r");
            if cli.config.is_none()
                && let Some(mode) = cli.name
            {
                ensure!(
                    modes.contains_key(&mode),
                    "macro {name} references unknown mode {mode}"
                );
            }
        }
    }
    Ok(macros)
}

pub(crate) fn validate_hooks(text: &str) -> Result<()> {
    hooks::Hooks::parse(text).map(drop)
}

pub fn validate_macros(text: &str) -> Result<()> {
    parse_macros(text).map(drop)
}

// A custom mode name may be a positional argument after "--", even when
// the name itself looks like a flag.
fn is_preview(step: &[String]) -> bool {
    step.iter()
        .take_while(|arg| arg.as_str() != "--")
        .any(|arg| matches!(arg.as_str(), "--dump" | "--dry-run"))
}

fn preview(steps: &mut [Step]) {
    for step in steps {
        if !is_preview(step) {
            step.insert(1, "--dry-run".into());
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Event(serde_json::Value),
    Output { stdout: String, stderr: String },
    Error(String),
    Done,
}

fn send(stream: &mut UnixStream, data: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(data)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    Ok(())
}

fn socket_path() -> io::Result<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no absolute XDG_RUNTIME_DIR"))?;
    Ok(runtime.join("keydex/daemon.sock"))
}

fn same_user(stream: &UnixStream) -> Result<()> {
    ensure!(
        rustix::net::sockopt::socket_peercred(stream)?.uid == rustix::process::geteuid(),
        "socket peer is not this user"
    );
    Ok(())
}

fn client(args: &[String], request: Request) -> Result<()> {
    let mut socket = match socket_path().and_then(UnixStream::connect) {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            match request {
                Request::Status => {
                    println!("{}", json!({"running":false,"mode":null}));
                    return Ok(());
                }
                Request::Query(args) if inspect::accepts(&args) => return inspect::run(&args[0]),
                Request::Query(args) | Request::Toggle(args) => {
                    return Err(Command::new(env::current_exe()?).args(args).exec().into());
                }
                _ => bail!("Keydex is not running. Start keydex daemon first"),
            }
        }
        Err(e) => return Err(e.into()),
    };
    same_user(&socket)?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    ensure!(
        serde_json::to_vec(args)?.len() < MAX_REQUEST,
        "request too large"
    );
    send(&mut socket, &args)?;
    let mut reader = BufReader::new(socket);
    loop {
        let mut line = Vec::new();
        reader
            .by_ref()
            .take((MAX_OUTPUT * 12 + 1024) as u64)
            .read_until(b'\n', &mut line)?;
        ensure!(
            line.last() == Some(&b'\n'),
            "incomplete response from keydex daemon"
        );
        match serde_json::from_slice(&line)? {
            Reply::Event(data) => {
                writeln!(io::stdout(), "{data}")?;
            }
            Reply::Output { stdout, stderr } => {
                io::stdout().write_all(stdout.as_bytes())?;
                io::stderr().write_all(stderr.as_bytes())?;
            }
            Reply::Done => return Ok(()),
            Reply::Error(e) => bail!("{e}"),
        }
    }
}

pub fn dispatch() -> Result<bool> {
    let mut args = env::args_os().skip(1);
    let Some(verb) = args.next() else {
        return Ok(false);
    };
    if !verb.to_str().is_some_and(|v| VERBS.contains(&v)) {
        return Ok(false);
    }
    let args = std::iter::once(verb)
        .chain(args)
        .map(|v| {
            v.into_string()
                .map_err(|_| anyhow::anyhow!("IPC arguments must be UTF-8"))
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        env::var_os("KEYDEX_HOOK").is_none() || matches!(args[0].as_str(), "status" | "query"),
        "hooks may only use status and query over IPC"
    );
    if args[0] == "query" && inspect::accepts(&args[1..]) && env::var_os("KEYDEX_WORKER").is_some()
    {
        // This process already belongs to the service. Never send the query
        // back through its socket or wait in the main event loop on hyprctl.
        inspect::run(&args[1])?;
    } else if args.len() == 2 && matches!(args[1].as_str(), "-h" | "--help") {
        println!("{HELP}");
    } else if args == ["daemon"] {
        server::serve()?;
    } else {
        client(&args, Request::parse(&args)?)?;
    }
    Ok(true)
}
