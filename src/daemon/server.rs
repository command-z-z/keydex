use super::hooks::{Hooks, Runner};
use super::{
    MAX_REQUEST, Macros, Reply, Request, Step, WatchFilter, child::Worker, parse_macros, preview,
    same_user, send, socket_path,
};
use anyhow::{Context, Result, bail, ensure};
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create},
};
use serde_json::json;
use signal_hook::{
    consts::{SIGCHLD, SIGINT, SIGTERM},
    low_level::pipe,
};
use std::{
    collections::VecDeque,
    fs::{self, DirBuilder, File},
    io::{self, Read, Write},
    os::fd::AsRawFd,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

struct Endpoint {
    socket: UnixListener,
    path: PathBuf,
    inode: u64,
    _lock: File,
}

fn private(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_dir()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && meta.mode() & 0o077 == 0,
        "{} must be a private directory owned by this user",
        path.display()
    );
    Ok(())
}

impl Endpoint {
    fn bind() -> Result<Self> {
        let path = socket_path()?;
        let dir = path.parent().unwrap();
        private(dir.parent().unwrap())?;
        if let Err(e) = DirBuilder::new().mode(0o700).create(dir)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        private(dir)?;
        // Serialize startup before removing a stale socket from an old crash.
        let lock = File::open(dir)?;
        lock.try_lock()
            .context("another keydex daemon is running")?;
        if let Ok(old) = fs::symlink_metadata(&path) {
            ensure!(
                old.file_type().is_socket() && old.uid() == rustix::process::geteuid().as_raw(),
                "unexpected file at {}",
                path.display()
            );
            if !matches!(UnixStream::connect(&path), Err(e) if e.kind()==io::ErrorKind::ConnectionRefused)
            {
                bail!("socket is already in use");
            }
            fs::remove_file(&path)?;
        }
        let socket = UnixListener::bind(&path)?;
        let endpoint = Self {
            socket,
            inode: fs::symlink_metadata(&path)?.ino(),
            path,
            _lock: lock,
        };
        fs::set_permissions(&endpoint.path, fs::Permissions::from_mode(0o600))?;
        Ok(endpoint)
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|m| m.file_type().is_socket() && m.ino() == self.inode)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

// A failed reload must leave both the macro definitions and the settings
// seen by their child processes intact. Each job owns its snapshot until exit.
struct Snapshot {
    macros: Macros,
    config: File,
    hooks: Hooks,
}

impl Snapshot {
    fn load() -> Result<Self> {
        let path = crate::actions::config_path()?;
        let text = if path.try_exists()? {
            crate::config::read_config(&path)?
        } else {
            String::new()
        };
        let mut config = File::from(memfd_create(
            "keydex-config",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?);
        config.set_permissions(fs::Permissions::from_mode(0o600))?;
        config.write_all(text.as_bytes())?;
        fcntl_add_seals(
            &config,
            SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL,
        )?;
        crate::config::validate(Path::new(&format!("/proc/self/fd/{}", config.as_raw_fd())))
            .with_context(|| format!("validate {}", path.display()))?;
        Ok(Self {
            macros: parse_macros(&text)?,
            config,
            hooks: Hooks::parse(&text)?,
        })
    }
}

const MAX_QUERIES: usize = 4;
const MAX_PARTIAL: usize = 32;

// Never block cancellation, child cleanup or hook deadlines waiting for the
// rest of an IPC line. The deadline covers the whole request, including
// clients that periodically send a single byte.
struct Incoming {
    stream: UnixStream,
    bytes: Vec<u8>,
    deadline: Instant,
}

impl Incoming {
    fn new(stream: UnixStream) -> Result<Self> {
        same_user(&stream)?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            bytes: Vec::new(),
            deadline: Instant::now() + Duration::from_secs(2),
        })
    }

    fn read(&mut self) -> Result<Option<Request>> {
        let mut buf = [0; 8192];
        loop {
            ensure!(Instant::now() < self.deadline, "IPC request timed out");
            let n = match self.stream.read(&mut buf) {
                Ok(0) => bail!("incomplete request"),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            let newline = buf[..n].iter().position(|b| *b == b'\n');
            let len = newline.unwrap_or(n);
            ensure!(self.bytes.len() + len < MAX_REQUEST, "oversized request");
            self.bytes.extend_from_slice(&buf[..len]);
            if newline.is_some() {
                let args: Vec<String> = serde_json::from_slice(&self.bytes)?;
                return Request::parse(&args).map(Some);
            }
        }
    }
}

struct Job {
    steps: Vec<Step>,
    index: usize,
    name: Option<String>,
    client: Option<UnixStream>,
    worker: Worker,
    snapshot: Rc<Snapshot>,
    query: bool,
}

enum Progress {
    Pending,
    Next,
    Finished,
    Cancelled(&'static str),
}

// Only fixed text may reach watch, status and the service journal. Raw stderr
// (potentially including edited text, paths and config) goes to the caller.
fn safe_reason(stderr: &str) -> &'static str {
    const REASONS: &[(&str, &str)] = &[
        (
            "focused text at caret",
            "OCR text does not match the editable field",
        ),
        (
            "editable text field",
            "could not verify an editable text field",
        ),
        ("active window", "active window changed or unavailable"),
        ("display changed", "display changed"),
        ("no matching targets", "no matching targets, try grid"),
        (
            "unknown mode",
            "unknown custom mode, check the configuration",
        ),
        (
            "keymap TOML",
            "invalid or missing custom mode configuration",
        ),
        (
            "load config",
            "cannot load configuration, run keydex config check",
        ),
        ("hints array", "invalid target data"),
        ("words array", "invalid word data"),
        ("tesseract", "OCR failed, check Tesseract and language data"),
        ("grim", "screen capture failed, check grim"),
        ("wtype", "keyboard input failed, check wtype"),
        ("wl-copy", "clipboard copy failed"),
        ("wl-paste", "clipboard paste failed"),
        ("virtual pointer", "virtual pointer protocol unavailable"),
        ("layer-shell", "layer-shell protocol unavailable"),
        ("Wayland", "Wayland connection or output unavailable"),
        ("hyprctl", "Hyprland session unavailable"),
        ("swaymsg", "Sway session unavailable"),
        ("AT-SPI", "accessibility scan failed"),
    ];
    REASONS
        .iter()
        .find_map(|(needle, message)| stderr.contains(needle).then_some(*message))
        .unwrap_or("check keydex doctor or retry with keydex run")
}

impl Job {
    fn advance(&mut self) -> Result<Progress> {
        if self.client.as_ref().is_some_and(disconnected) {
            return Ok(Progress::Cancelled("client closed"));
        }
        let Some((response, success)) = self.worker.finish()? else {
            return Ok(Progress::Pending);
        };
        let Reply::Output { ref stderr, .. } = response else {
            unreachable!("worker returned a non-output reply")
        };
        if !success && self.name.is_some() && stderr.trim().ends_with("macro cancelled") {
            return Ok(Progress::Cancelled("macro cancelled"));
        }
        if let Some(client) = &mut self.client {
            send(client, &response)?;
        }
        ensure!(
            success,
            "{} failed at step {}: {}",
            self.steps[self.index][0],
            self.index + 1,
            safe_reason(stderr)
        );
        if self.index + 1 == self.steps.len() {
            return Ok(Progress::Finished);
        }
        self.worker = Worker::start(&self.steps[self.index + 1], true, &self.snapshot.config)?;
        self.index += 1;
        Ok(Progress::Next)
    }
}

struct Server {
    snapshot: Rc<Snapshot>,
    hooks: Runner,
    watchers: Vec<(UnixStream, WatchFilter)>,
    // At most one interactive job and a bounded number of read-only queries.
    jobs: Vec<Job>,
    last_error: Option<String>,
}

fn disconnected(stream: &UnixStream) -> bool {
    let mut fds = [PollFd::new(stream, PollFlags::IN)];
    poll(&mut fds, Some(&Default::default())).is_ok_and(|n| n != 0)
}

impl Server {
    fn active(&self) -> Option<usize> {
        self.jobs.iter().position(|job| !job.query)
    }

    fn status(&self, event: &str, index: Option<usize>) -> serde_json::Value {
        let job = index.map(|i| &self.jobs[i]);
        json!({
            "event": event,
            "running": event != "stopped",
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "mode": job.map(|j| &j.steps[j.index][0]),
            "macro": job.and_then(|j| j.name.as_ref()),
            "step": job.map(|j| j.index + 1),
            "query": job.is_some_and(|j| j.query),
            "macros": self.snapshot.macros.keys().collect::<Vec<_>>(),
            "last_error": self.last_error,
        })
    }

    fn publish(&mut self, event: &str, index: Option<usize>, reply: &Reply) {
        let mut data = self.status(event, index);
        if let Reply::Error(error) = reply {
            data["error"] = json!(error);
        }
        let mode = index.map(|i| {
            let job = &self.jobs[i];
            job.steps[job.index][0].as_str()
        });
        let data = Reply::Event(data);
        self.watchers
            .retain_mut(|(s, filter)| !filter.accepts(event, mode) || send(s, &data).is_ok());
    }

    fn end(&mut self, index: usize, event: &'static str, reply: Reply) {
        if event == "failed"
            && !self.jobs[index].query
            && let Reply::Error(error) = &reply
        {
            self.last_error = Some(error.clone());
            if self.jobs[index].client.is_none() {
                eprintln!("keydex: {error}");
            }
        }
        self.publish(event, Some(index), &reply);
        let mut job = self.jobs.swap_remove(index);
        if !job.query {
            self.hooks
                .mode(&job.snapshot.hooks, &job.steps[job.index], event);
        }
        // Drop the worker before acknowledging cancellation.
        drop(job.worker);
        if let Some(ref mut stream) = job.client {
            let _ = send(stream, &reply);
        }
    }

    fn next(&mut self) {
        // Iterate in reverse because end() uses swap_remove.
        for index in (0..self.jobs.len()).rev() {
            match self.jobs[index].advance() {
                Ok(Progress::Pending) => {}
                Ok(Progress::Next) => {
                    let job = &self.jobs[index];
                    self.hooks
                        .mode(&job.snapshot.hooks, &job.steps[job.index - 1], "finished");
                    self.hooks
                        .mode(&job.snapshot.hooks, &job.steps[job.index], "started");
                    self.publish("step", Some(index), &Reply::Done)
                }
                Ok(Progress::Finished) => self.end(index, "finished", Reply::Done),
                Ok(Progress::Cancelled(reason)) => {
                    self.end(index, "cancelled", Reply::Error(reason.into()))
                }
                Err(error) => self.end(index, "failed", Reply::Error(error.to_string())),
            }
        }
    }

    fn start(
        &mut self,
        steps: Vec<Step>,
        name: Option<String>,
        client: Option<UnixStream>,
        query: bool,
    ) -> Result<()> {
        if query {
            ensure!(
                self.jobs.iter().filter(|job| job.query).count() < MAX_QUERIES,
                "too many concurrent queries"
            );
        } else {
            ensure!(
                self.active().is_none(),
                "another mode is active. Use keydex cancel first"
            );
        }
        let snapshot = self.snapshot.clone();
        let worker = Worker::start(&steps[0], name.is_some(), &snapshot.config)?;
        if !query {
            self.hooks.mode(&snapshot.hooks, &steps[0], "started");
            self.last_error = None;
        }
        self.jobs.push(Job {
            steps,
            index: 0,
            name,
            client,
            worker,
            snapshot,
            query,
        });
        self.publish("started", Some(self.jobs.len() - 1), &Reply::Done);
        Ok(())
    }

    fn dispatch(&mut self, stream: &mut UnixStream, request: Request) -> Result<bool> {
        stream.set_nonblocking(false)?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let cancelled = || Reply::Error("mode cancelled".into());
        match request {
            Request::Status => send(stream, &Reply::Event(self.status("status", self.active())))?,
            Request::Watch(filter) => {
                self.watchers.retain(|(s, _)| !disconnected(s));
                ensure!(self.watchers.len() < 32, "too many watchers");
                let status = self.status("status", self.active());
                if filter.accepts("status", status["mode"].as_str()) {
                    send(stream, &Reply::Event(status))?;
                }
                stream.set_nonblocking(true)?;
                self.watchers.push((stream.try_clone()?, filter));
                return Ok(false);
            }
            Request::Reload => {
                self.snapshot = Rc::new(Snapshot::load()?);
                self.hooks.reloaded(&self.snapshot.hooks);
                self.publish("reloaded", self.active(), &Reply::Done);
            }
            Request::Stop => return Ok(true),
            Request::Cancel => {
                if let Some(index) = self.active() {
                    self.end(index, "cancelled", cancelled());
                }
            }
            Request::Toggle(step) => {
                let mut same = false;
                if let Some(index) = self.active() {
                    let job = &self.jobs[index];
                    same = job.name.is_none() && job.steps[0] == step;
                    self.end(index, "cancelled", cancelled());
                }
                if !same {
                    self.start(vec![step], None, None, false)?;
                }
                send(stream, &Reply::Event(self.status("status", self.active())))?;
            }
            Request::Run(step) => {
                self.start(vec![step], None, Some(stream.try_clone()?), false)?;
                return Ok(false);
            }
            Request::Query(step) => {
                self.start(vec![step], None, Some(stream.try_clone()?), true)?;
                return Ok(false);
            }
            Request::Macro(name, dry) => {
                let mut steps = self
                    .snapshot
                    .macros
                    .get(&name)
                    .with_context(|| format!("unknown macro {name}"))?
                    .clone();
                if dry {
                    preview(&mut steps);
                }
                self.start(steps, Some(name), Some(stream.try_clone()?), false)?;
                return Ok(false);
            }
        }
        send(stream, &Reply::Done)?;
        Ok(false)
    }
}

pub(super) fn serve() -> Result<()> {
    let mut server = Server {
        snapshot: Rc::new(Snapshot::load()?),
        hooks: Runner::default(),
        watchers: Vec::new(),
        jobs: Vec::new(),
        last_error: None,
    };
    // Sleep when idle. SIGCHLD wakes the server between macro steps.
    let (exit, shutdown) = UnixStream::pair()?;
    pipe::register(SIGTERM, shutdown.try_clone()?)?;
    pipe::register(SIGINT, shutdown)?;
    let (mut wake, child_exit) = UnixStream::pair()?;
    pipe::register(SIGCHLD, child_exit)?;
    let endpoint = Endpoint::bind()?;
    let mut pending: VecDeque<Incoming> = VecDeque::new();
    let stopper = 'serve: loop {
        let mut fds = vec![
            PollFd::new(&exit, PollFlags::IN),
            PollFd::new(&wake, PollFlags::IN),
            PollFd::new(&endpoint.socket, PollFlags::IN),
        ];
        for client in server.jobs.iter().filter_map(|j| j.client.as_ref()) {
            fds.push(PollFd::new(client, PollFlags::IN));
        }
        for client in &pending {
            fds.push(PollFd::new(&client.stream, PollFlags::IN));
        }
        let expiry = pending
            .front()
            .map(|p| p.deadline.saturating_duration_since(Instant::now()));
        let timeout = server
            .hooks
            .tick()
            .into_iter()
            .chain(expiry)
            .min()
            .map(TryInto::try_into)
            .transpose()?;
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
        if !fds[0].revents().is_empty() {
            break None;
        }
        let incoming = !fds[2].revents().is_empty();
        if !fds[1].revents().is_empty() {
            wake.read_exact(&mut [0; 1])?;
        }
        server.next();
        if incoming {
            let (stream, _) = endpoint.socket.accept()?;
            if let Ok(client) = Incoming::new(stream) {
                pending.push_back(client);
            }
        }
        // Keep partial frames in arrival order so the first deadline is the
        // earliest. A complete request needs no slot even if the queue is full.
        for mut client in std::mem::take(&mut pending) {
            let result = match client.read() {
                // The listener may become readable just before the sender
                // writes its first byte. Keep one empty accept slot so an
                // immediate cancel can still arrive with 32 partial frames.
                Ok(None)
                    if pending.len() < MAX_PARTIAL
                        || (pending.len() == MAX_PARTIAL && client.bytes.is_empty()) =>
                {
                    pending.push_back(client);
                    continue;
                }
                Ok(None) => Err(anyhow::anyhow!("too many incomplete requests")),
                Ok(Some(request)) => server.dispatch(&mut client.stream, request),
                Err(e) => Err(e),
            };
            match result {
                Ok(true) => break 'serve Some(client.stream),
                Ok(false) => {}
                Err(e) => {
                    let _ = send(&mut client.stream, &Reply::Error(format!("{e:#}")));
                }
            }
        }
    };
    for i in (0..server.jobs.len()).rev() {
        server.end(i, "cancelled", Reply::Error("daemon stopped".into()));
    }
    drop(endpoint);
    server.publish("stopped", None, &Reply::Done);
    for (mut watcher, _) in server.watchers {
        let _ = send(&mut watcher, &Reply::Done);
    }
    if let Some(mut stream) = stopper {
        let _ = send(&mut stream, &Reply::Done);
    }
    Ok(())
}
