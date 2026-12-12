mod accessibility;
mod actions;
mod commands;
mod config;
mod daemon;
mod desktop;
mod navigation;
mod overlay;
mod pointer;
mod search;
mod session;
mod vim;
mod vision;

use anyhow::{Context, Result, ensure};
use clap::{CommandFactory, FromArgMatches, Parser, ValueEnum};
use desktop::{Desktop, Window};
use pointer::Action;
use session::Target;
use std::{
    io::{self, Read},
    process::Command,
    sync::mpsc,
    time::Duration,
};

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
#[value(rename_all = "snake_case")]
enum CommandName {
    Hints,
    Grid,
    RecursiveGrid,
    Bisect,
    Scroll,
    Vim,
    #[value(alias = "monitor_select", alias = "monitor-select")]
    Monitor,
    Mode,
    Doctor,
    Config,
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Strategy {
    Auto,
    Axtree,
    Contour,
    Vision,
    Segment,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum CaptureScope {
    #[default]
    Auto,
    Window,
    Screen,
}

#[derive(Parser, Debug)]
#[command(
    version,
    about = "Navigate Wayland, edit text and automate desktop actions with the keyboard",
    after_help = "Use keydex config init, config check or config path for settings.
Session commands: daemon, status, run, toggle, cancel, reload, query, watch, macro, stop.
Run keydex daemon --help for details."
)]
struct Cli {
    /// Start navigation, or check dependencies without capturing the screen.
    #[arg(default_value = "hints")]
    mode: CommandName,

    /// Name of the custom keymap for "keydex mode NAME".
    name: Option<String>,
    /// Allow Vim editing of verified editable fields.
    #[arg(long)]
    edit: bool,

    /// Open hint search, optionally with a text, pinyin or initials filter.
    #[arg(long, num_args=0..=1, default_missing_value="")]
    search: Option<String>,

    /// Restrict hints to matching text or pinyin before assigning labels.
    #[arg(long)]
    text: Option<String>,

    /// Restrict hints to a semantic role such as button or entry.
    #[arg(long)]
    role: Option<String>,

    /// Re-scan after each navigation selection or successful live Vim action.
    #[arg(long, short = 'r')]
    repeat: bool,

    /// Return to one selection even if repeat is configured.
    #[arg(long, conflicts_with = "repeat")]
    once: bool,

    /// Rescan idle hints periodically (0 disables, otherwise at least 500 ms).
    #[arg(long, default_value_t = 0)]
    refresh_ms: u64,

    /// Wait for pixel adjustments and Enter before committing each navigation point.
    #[arg(long)]
    precise: bool,

    /// Select the center after the row and column keys, without a subgrid.
    #[arg(long)]
    no_subgrid: bool,

    /// Animate pointer motion for 0..2000 ms (drags default to 180 ms).
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u64).range(..=2000))]
    smooth_ms: u64,

    /// Global settings and custom modes (default $XDG_CONFIG_HOME/keydex/config.toml).
    #[arg(long, value_name = "FILE")]
    config: Option<std::path::PathBuf>,

    /// Auto tries AT-SPI, then screenshot contours, then the grid.
    #[arg(long, value_enum, default_value = "auto")]
    strategy: Strategy,

    /// Region for visual hints and Vim. Auto uses the focused window when available.
    #[arg(long, value_enum, default_value = "auto", conflicts_with = "targets")]
    capture_scope: CaptureScope,

    /// Minimum OCR confidence, in percent.
    #[arg(long, default_value_t = 35, value_parser=clap::value_parser!(u8).range(0..=100),conflicts_with="targets")]
    min_confidence: u8,

    /// Global hints JSON or Vim words JSON. Use - for stdin.
    #[arg(long, conflicts_with = "strategy", value_name = "JSON")]
    targets: Option<String>,

    /// Tesseract languages for vim and hints --strategy vision, e.g. chi_sim+eng.
    #[arg(long, default_value = "eng")]
    lang: String,

    /// Letters to use for hints, in priority order.
    #[arg(long, default_value = "asdfghjkl")]
    alphabet: String,

    /// Alternate left- and right-hand QWERTY letters within each hint.
    #[arg(long)]
    alternate_hands: bool,

    /// Use fixed-length labels varying the first key fastest.
    #[arg(long)]
    reverse: bool,

    /// Default click action (left_click). For navigation hold Shift for right click, Ctrl for middle click,
    /// Alt for double click or Space to move only when completing a selection.
    #[arg(long, value_enum)]
    action: Option<Action>,

    /// Preview only. Print coordinates, text or actions without sending input or running commands.
    #[arg(long, conflicts_with = "dump")]
    dry_run: bool,

    /// Print the initial labels and global rectangles as JSON, without opening an overlay.
    #[arg(long)]
    dump: bool,
}

fn accessible(window: Option<Window>, timeout: Duration) -> Result<Vec<Target>> {
    let Some(w) = window else {
        return Ok(Vec::new());
    };
    // Keep libatspi on one thread across refreshes. Don't start an unbounded
    // number of scans if an unresponsive app exceeds its time budget.
    type Request = (Window, mpsc::SyncSender<Result<Vec<Target>>>);
    static SCANNER: std::sync::OnceLock<mpsc::SyncSender<Request>> = std::sync::OnceLock::new();
    let scanner = SCANNER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        std::thread::spawn(move || {
            while let Ok((w, reply)) = rx.recv() {
                let _ = reply.send(accessibility::detect(w.pid, w.rect));
            }
        });
        tx
    });
    let (tx, rx) = mpsc::sync_channel(1);
    scanner
        .try_send((w, tx))
        .map_err(|_| anyhow::anyhow!("AT-SPI scanner busy"))?;
    rx.recv_timeout(timeout).context("AT-SPI scan timed out")?
}

fn doctor(desk: &Desktop) -> Result<()> {
    let r = desk.screen;
    println!(
        "Output: {}  {}x{}  origin ({}, {})",
        desk.output, r.w, r.h, r.x, r.y
    );
    pointer::check()?;
    match accessible(desk.window()?, Duration::from_secs(2)) {
        Ok(rects) => println!("AT-SPI: {} candidates in the active window", rects.len()),
        Err(e) => println!("AT-SPI: {e}"),
    }
    let wtype = std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|p| p.join("wtype").is_file()));
    println!(
        "Vim editing helper: {}",
        if wtype {
            "wtype available"
        } else {
            "wtype missing (--edit unavailable)"
        }
    );
    let grim = Command::new("grim").arg("-h").output().is_ok();
    println!(
        "grim: {}",
        if grim {
            "installed"
        } else {
            "missing (contour and OCR disabled)"
        }
    );
    if let Some(path) = vision::local_tessdata("eng") {
        let names = std::fs::read_dir(&path)?
            .flatten()
            .filter_map(|e| {
                e.file_name()
                    .to_str()?
                    .strip_suffix(".traineddata")
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>();
        println!(
            "Keydex OCR languages: {} ({})",
            names.join(", "),
            path.display()
        );
    }
    for (helper, feature) in [("wl-copy", "copy"), ("wl-paste", "paste")] {
        if Command::new(helper)
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success())
        {
            println!("{helper}: installed");
        } else {
            println!("{helper}: unavailable (Vim {feature} disabled)");
        }
    }
    if let Ok(output) = Command::new("tesseract").arg("--list-langs").output() {
        println!(
            "Tesseract languages: {}",
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .skip(1)
                .collect::<Vec<_>>()
                .join(", ")
        );
    } else {
        println!("Tesseract: missing (OCR disabled)");
    }
    Ok(())
}

fn read_targets(raw: &str) -> Result<Vec<u8>> {
    if raw != "-" {
        return Ok(raw.as_bytes().to_vec());
    }
    let mut bytes = Vec::new();
    const MAX: u64 = 4 * 1024 * 1024;
    io::stdin().take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX, "targets JSON exceeds 4 MiB");
    Ok(bytes)
}

fn validate_mode_options(cli: &Cli) -> Result<()> {
    use CommandName::*;
    ensure!(
        (cli.mode == Mode) == cli.name.is_some(),
        "use keydex mode NAME for a custom mode"
    );
    ensure!(
        cli.mode == Hints || cli.strategy == Strategy::Auto,
        "--strategy requires hints mode"
    );
    ensure!(
        matches!(cli.mode, Hints | Vim) || cli.targets.is_none(),
        "--targets requires hints or vim"
    );
    ensure!(
        !matches!(cli.mode, Scroll | Mode | Doctor) || !cli.dump,
        "--dump requires a navigation, vim or monitor mode"
    );
    ensure!(
        !matches!(cli.mode, Scroll | Mode | Monitor | Doctor) || cli.action.is_none(),
        "--action requires a navigation mode or vim"
    );
    ensure!(
        matches!(cli.mode, Hints | Vim)
            || (cli.capture_scope == CaptureScope::Auto && cli.min_confidence == 35),
        "capture settings require hints or vim"
    );
    ensure!(
        !cli.precise || matches!(cli.mode, Hints | Grid | RecursiveGrid | Bisect),
        "--precise requires a navigation mode"
    );
    ensure!(
        !cli.no_subgrid || cli.mode == Grid,
        "--no-subgrid requires grid"
    );
    ensure!(cli.mode == Vim || !cli.edit, "--edit requires vim");
    ensure!(
        !cli.edit || cli.targets.is_none(),
        "--edit requires a live capture"
    );
    ensure!(
        !matches!(cli.mode, Vim) || !cli.action.is_some_and(Action::is_drag),
        "drag requires two navigation points"
    );
    ensure!(
        cli.mode == Hints
            || (cli.search.is_none()
                && cli.role.is_none()
                && cli.text.is_none()
                && cli.refresh_ms == 0),
        "hint filters and refresh require hints"
    );
    ensure!(
        cli.refresh_ms == 0 || cli.refresh_ms >= 500,
        "refresh interval must be zero or at least 500 ms"
    );
    ensure!(
        cli.refresh_ms == 0 || cli.targets.is_none(),
        "cannot rescan static targets"
    );
    ensure!(
        !cli.repeat
            || matches!(cli.mode, Hints | Grid | RecursiveGrid | Bisect)
            || (cli.mode == Vim && cli.targets.is_none()),
        "repeat requires a navigation mode or live vim"
    );
    session::alphabet_keys(&cli.alphabet)?;
    if cli.alternate_hands {
        ensure!(cli.mode == Hints, "--alternate-hands requires hints");
        session::alternating::check(&cli.alphabet)?;
    }
    ensure!(
        !cli.edit || cli.action.is_none(),
        "--edit and --action cannot be combined"
    );
    ensure!(
        !(cli.repeat && cli.dump),
        "--repeat needs an interactive mode"
    );
    Ok(())
}

fn main() -> Result<()> {
    if daemon::dispatch()? {
        return Ok(());
    }
    let args = Cli::command().get_matches();
    let mut cli = Cli::from_arg_matches(&args)?;
    use CommandName::*;
    let config_path = match &cli.config {
        Some(path) => path.clone(),
        None => actions::config_path()?,
    };
    if cli.mode == Config {
        match cli.name.as_deref() {
            Some("init") => {
                config::init(&config_path)?;
                println!("Created {}", config_path.display());
            }
            Some("path") => println!("{}", config_path.display()),
            Some("check") => {
                config::validate(&config_path)?;
                println!("OK {}", config_path.display());
            }
            _ => anyhow::bail!("use keydex config init, config check or config path"),
        }
        return Ok(());
    }
    if cli.mode == Doctor {
        println!("Keydex {}", env!("CARGO_PKG_VERSION"));
        if cli.config.is_some() || config_path.try_exists()? {
            config::validate(&config_path)?;
            println!("Config: OK {}", config_path.display());
        } else {
            println!(
                "Config: using defaults. Run keydex config init to create {}",
                config_path.display()
            );
        }
    } else {
        config::apply(&mut cli, &args, &config_path)?;
    }
    validate_mode_options(&cli)?;
    if let Some(name) = cli.name.as_deref() {
        let commands = commands::Commands::custom(name, &config_path)?;
        return actions::commands(&Desktop::current()?, commands, cli.dry_run);
    }
    let desktop = Desktop::current()?;
    match cli.mode {
        Doctor => return doctor(&desktop),
        Scroll => return actions::commands(&desktop, commands::Commands::scroll(), cli.dry_run),
        Monitor => return actions::monitor(&desktop, &cli),
        Vim => return actions::vim(&desktop, &cli),
        _ => {}
    }
    navigation::run(desktop, cli)
}
