//! Optional lifecycle commands. Only static configuration and three closed
//! sets of metadata reach a hook. No IPC payloads, shell or worker streams.
use anyhow::{Result, ensure};
use rustix::process::{Pid, Signal, kill_process_group};
use serde::Deserialize;
use std::{
    collections::VecDeque,
    env,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const CAPACITY: usize = 16;
const DEADLINE: Duration = Duration::from_secs(2);
const INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Hooks {
    on_mode_enter: Option<Vec<String>>,
    on_mode_exit: Option<Vec<String>>,
    on_failure: Option<Vec<String>>,
    on_config_reload: Option<Vec<String>>,
}

impl Hooks {
    pub(super) fn parse(text: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Settings {
            #[serde(default)]
            hooks: Hooks,
        }
        let hooks = toml::from_str::<Settings>(text)?.hooks;
        for (event, command) in [
            ("on_mode_enter", &hooks.on_mode_enter),
            ("on_mode_exit", &hooks.on_mode_exit),
            ("on_failure", &hooks.on_failure),
            ("on_config_reload", &hooks.on_config_reload),
        ] {
            if let Some(args) = command {
                ensure!(
                    args.first().is_some_and(|s| !s.trim().is_empty())
                        && args.len() <= 32
                        && args.iter().all(|s| !s.contains('\0'))
                        && args.iter().map(String::len).sum::<usize>() <= 8192,
                    "invalid hooks.{event}: expected [program, args...] with 1..32 items and at most 8192 bytes"
                );
            }
        }
        Ok(hooks)
    }
}

struct Task {
    args: Vec<String>,
    event: &'static str,
    mode: String,
    result: &'static str,
}

impl Task {
    fn start(self) -> std::io::Result<Child> {
        let mut cmd = Command::new(&self.args[0]);
        cmd.args(&self.args[1..]).env_clear();
        for name in [
            "HOME",
            "PATH",
            "LANG",
            "LC_ALL",
            "XDG_RUNTIME_DIR",
            "XDG_CONFIG_HOME",
            "XDG_CURRENT_DESKTOP",
            "WAYLAND_DISPLAY",
            "DISPLAY",
            "DBUS_SESSION_BUS_ADDRESS",
            "HYPRLAND_INSTANCE_SIGNATURE",
            "SWAYSOCK",
        ] {
            if let Some(value) = env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd.env("KEYDEX_EVENT", self.event)
            .env("KEYDEX_MODE", self.mode)
            .env("KEYDEX_RESULT", self.result)
            .env("KEYDEX_HOOK", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
    }
}

struct Running {
    child: Child,
    since: Instant,
}

impl Drop for Running {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = kill_process_group(Pid::from_child(&self.child), Signal::KILL);
            let _ = self.child.wait();
        }
    }
}

// A single bounded queue runs hooks in order. The daemon polls the next
// timeout alongside client requests and SIGCHLD, never waiting on a script.
#[derive(Default)]
pub(super) struct Runner {
    queue: VecDeque<Task>,
    running: Option<Running>,
    last_launch: Option<Instant>,
}

impl Runner {
    fn enqueue(
        &mut self,
        args: &Option<Vec<String>>,
        event: &'static str,
        mode: &str,
        result: &'static str,
    ) {
        if let Some(args) = args
            && self.queue.len() < CAPACITY
        {
            self.queue.push_back(Task {
                args: args.clone(),
                event,
                mode: mode.into(),
                result,
            });
        }
    }

    pub(super) fn reloaded(&mut self, hooks: &Hooks) {
        self.enqueue(&hooks.on_config_reload, "on_config_reload", "", "reloaded");
    }

    pub(super) fn mode(&mut self, hooks: &Hooks, step: &[String], result: &'static str) {
        if super::is_preview(step) {
            return;
        }
        if result == "started" {
            self.enqueue(&hooks.on_mode_enter, "on_mode_enter", &step[0], result);
        } else {
            self.enqueue(&hooks.on_mode_exit, "on_mode_exit", &step[0], result);
            if result == "failed" {
                self.enqueue(&hooks.on_failure, "on_failure", &step[0], result);
            }
        }
    }

    pub(super) fn tick(&mut self) -> Option<Duration> {
        if let Some(running) = self.running.as_mut() {
            let left = DEADLINE.saturating_sub(running.since.elapsed());
            if !left.is_zero() && matches!(running.child.try_wait(), Ok(None)) {
                return Some(left);
            }
            self.running = None;
        }
        if self.queue.is_empty() {
            return None;
        }
        if let Some(last) = self.last_launch {
            let wait = INTERVAL.saturating_sub(last.elapsed());
            if !wait.is_zero() {
                return Some(wait);
            }
        }
        let now = Instant::now();
        self.last_launch = Some(now);
        match self.queue.pop_front().unwrap().start() {
            Ok(child) => {
                self.running = Some(Running { child, since: now });
                Some(DEADLINE)
            }
            Err(_) => {
                eprintln!("keydex: could not start a configured hook");
                Some(INTERVAL)
            }
        }
    }
}
