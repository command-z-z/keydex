use super::{
    MAX_REQUEST, Macros, Reply, Request, Step, child::Worker, parse_macros, preview, same_user,
    send, socket_path,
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
    fs::{self, DirBuilder, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::AsRawFd,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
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
    config: Rc<File>,
}

impl Snapshot {
    fn load() -> Result<Self> {
        let path = crate::actions::config_path()?;
        let mut text = String::new();
        if path.try_exists()? {
            let mut input = File::open(&path)?;
            let meta = input.metadata()?;
            ensure!(
                meta.is_file()
                    && meta.uid() == rustix::process::geteuid().as_raw()
                    && meta.mode() & 0o022 == 0,
                "config must be a regular file you own without group or other write access"
            );
            input.read_to_string(&mut text)?;
        }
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
            config: Rc::new(config),
        })
    }
}

struct Job {
    steps: Vec<Step>,
    index: usize,
    name: Option<String>,
    client: Option<UnixStream>,
    worker: Worker,
    _config: Rc<File>,
}

impl Job {
    fn respond(&mut self, reply: Reply) -> Result<()> {
        if let Some(client) = &mut self.client {
            send(client, &reply)?;
        }
        Ok(())
    }
}

struct Server {
    snapshot: Snapshot,
    watchers: Vec<UnixStream>,
    job: Option<Job>,
}

fn disconnected(stream: &UnixStream) -> bool {
    let mut fds = [PollFd::new(stream, PollFlags::IN)];
    poll(&mut fds, Some(&Default::default())).is_ok_and(|n| n != 0)
}

impl Server {
    fn status(&self, event: &str) -> serde_json::Value {
        json!({
            "event": event,
            "running": event != "stopped",
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "mode": self.job.as_ref().map(|j| &j.steps[j.index][0]),
            "macro": self.job.as_ref().and_then(|j| j.name.as_ref()),
            "step": self.job.as_ref().map(|j| j.index + 1),
            "macros": self.snapshot.macros.keys().collect::<Vec<_>>(),
        })
    }

    fn publish(&mut self, event: &str, reply: &Reply) {
        let mut data = self.status(event);
        if let Reply::Error(error) = reply {
            data["error"] = json!(error);
        }
        let data = Reply::Event(data);
        self.watchers.retain_mut(|s| send(s, &data).is_ok());
    }

    fn end(&mut self, event: &str, reply: Reply) {
        if self.job.is_some() {
            self.publish(event, &reply);
            let mut job = self.job.take().unwrap();
            // Drop the worker before acknowledging cancellation.
            drop(job.worker);
            if let Some(ref mut stream) = job.client {
                let _ = send(stream, &reply);
            }
        }
    }

    fn next(&mut self) -> Result<()> {
        let Some(job) = &mut self.job else {
            return Ok(());
        };
        if job.client.as_ref().is_some_and(disconnected) {
            self.end("cancelled", Reply::Error("client closed".into()));
            return Ok(());
        }
        let Some((response, success)) = job.worker.finish()? else {
            return Ok(());
        };
        let cancelled = !success
            && job.name.is_some()
            && matches!(&response,Reply::Output {stderr,..} if stderr.trim().ends_with("macro cancelled"));
        if cancelled {
            self.end("cancelled", Reply::Error("macro cancelled".into()));
            return Ok(());
        }
        job.respond(response)?;
        ensure!(
            success,
            "{} failed at step {}",
            job.steps[job.index][0],
            job.index + 1
        );
        if job.index + 1 == job.steps.len() {
            self.end("finished", Reply::Done);
        } else {
            job.worker = Worker::start(&job.steps[job.index + 1], true)?;
            job.index += 1;
            self.publish("step", &Reply::Done);
        }
        Ok(())
    }

    fn start(
        &mut self,
        mut steps: Vec<Step>,
        name: Option<String>,
        client: Option<UnixStream>,
    ) -> Result<()> {
        ensure!(
            self.job.is_none(),
            "another mode is active. Use keydex cancel first"
        );
        let config = self.snapshot.config.clone();
        for step in &mut steps {
            if !step
                .iter()
                .any(|a| a == "--config" || a.starts_with("--config="))
            {
                step.insert(
                    1,
                    format!(
                        "--config=/proc/{}/fd/{}",
                        std::process::id(),
                        config.as_raw_fd()
                    ),
                );
            }
        }
        let worker = Worker::start(&steps[0], name.is_some())?;
        self.job = Some(Job {
            steps,
            index: 0,
            name,
            client,
            worker,
            _config: config,
        });
        self.publish("started", &Reply::Done);
        Ok(())
    }

    fn accept(&mut self, stream: &mut UnixStream) -> Result<bool> {
        same_user(stream)?;
        stream.set_read_timeout(Some(Duration::from_millis(300)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let mut raw = Vec::new();
        BufReader::new(&*stream)
            .take(MAX_REQUEST as u64)
            .read_until(b'\n', &mut raw)?;
        ensure!(raw.last() == Some(&b'\n'), "invalid or oversized request");
        let args: Vec<String> = serde_json::from_slice(&raw)?;
        let cancelled = || Reply::Error("mode cancelled".into());
        match Request::parse(&args)? {
            Request::Status => send(stream, &Reply::Event(self.status("status")))?,
            Request::Watch => {
                self.watchers.retain(|s| !disconnected(s));
                ensure!(self.watchers.len() < 32, "too many watchers");
                send(stream, &Reply::Event(self.status("status")))?;
                stream.set_nonblocking(true)?;
                self.watchers.push(stream.try_clone()?);
                return Ok(false);
            }
            Request::Reload => {
                self.snapshot = Snapshot::load()?;
                self.publish("reloaded", &Reply::Done);
            }
            Request::Stop => return Ok(true),
            Request::Cancel => self.end("cancelled", cancelled()),
            Request::Toggle(step) => {
                if self.job.is_some() {
                    self.end("cancelled", cancelled());
                } else {
                    self.start(vec![step], None, None)?;
                }
                send(stream, &Reply::Event(self.status("status")))?;
            }
            Request::Run(step) | Request::Query(step) => {
                self.start(vec![step], None, Some(stream.try_clone()?))?;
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
                self.start(steps, Some(name), Some(stream.try_clone()?))?;
                return Ok(false);
            }
        }
        send(stream, &Reply::Done)?;
        Ok(false)
    }
}

pub(super) fn serve() -> Result<()> {
    let mut server = Server {
        snapshot: Snapshot::load()?,
        watchers: Vec::new(),
        job: None,
    };
    // Sleep when idle. SIGCHLD wakes the server between macro steps.
    let (exit, shutdown) = UnixStream::pair()?;
    pipe::register(SIGTERM, shutdown.try_clone()?)?;
    pipe::register(SIGINT, shutdown)?;
    let (mut wake, child_exit) = UnixStream::pair()?;
    pipe::register(SIGCHLD, child_exit)?;
    let endpoint = Endpoint::bind()?;
    let stopper = loop {
        let mut fds = vec![
            PollFd::new(&exit, PollFlags::IN),
            PollFd::new(&wake, PollFlags::IN),
            PollFd::new(&endpoint.socket, PollFlags::IN),
        ];
        if let Some(client) = server.job.as_ref().and_then(|j| j.client.as_ref()) {
            fds.push(PollFd::new(client, PollFlags::IN));
        }
        match poll(&mut fds, None) {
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
        if let Err(e) = server.next() {
            server.end("failed", Reply::Error(format!("{e:#}")));
        }
        if incoming {
            let (mut client, _) = endpoint.socket.accept()?;
            match server.accept(&mut client) {
                Ok(true) => break Some(client),
                Ok(false) => {}
                Err(e) => {
                    let _ = send(&mut client, &Reply::Error(format!("{e:#}")));
                }
            }
        }
    };
    server.end("cancelled", Reply::Error("daemon stopped".into()));
    drop(endpoint);
    server.publish("stopped", &Reply::Done);
    for mut watcher in server.watchers {
        let _ = send(&mut watcher, &Reply::Done);
    }
    if let Some(mut stream) = stopper {
        let _ = send(&mut stream, &Reply::Done);
    }
    Ok(())
}
