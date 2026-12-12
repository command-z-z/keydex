//! One process group per step. Cancelling an overlay must also stop OCR and
//! screenshot helpers that could still be working on its behalf.
use super::{MAX_OUTPUT, Reply, Step};
use anyhow::{Result, ensure};
use rustix::{
    fs::{MemfdFlags, memfd_create},
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use std::{
    fs::File,
    io::{Read, Seek},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Child, Command, Stdio},
};

pub(super) struct Worker {
    child: Child,
    stdout: File,
    stderr: File,
}

impl Worker {
    pub(super) fn start(step: &Step, in_macro: bool, config: &File) -> Result<Self> {
        // Anonymous output avoids a full pipe stalling the worker, and lets
        // the service reply even if a launched application inherited stderr.
        let stdout = File::from(memfd_create("keydex-out", MemfdFlags::CLOEXEC)?);
        let stderr = File::from(memfd_create("keydex-err", MemfdFlags::CLOEXEC)?);
        // Keep the same CLI and config schema across an atomic executable upgrade.
        let mut command = Command::new("/proc/self/exe");
        if in_macro {
            command.env("KEYDEX_MACRO_STEP", "1");
        }
        // Keep the original arguments intact so toggle can compare them even
        // across configuration reloads with different snapshot descriptors.
        if super::inspect::accepts(step) {
            command.arg("query").args(step);
        } else {
            command.arg(&step[0]);
            if !step
                .iter()
                .take_while(|a| a.as_str() != "--")
                .any(|a| a == "--config" || a.starts_with("--config="))
            {
                command.arg(format!(
                    "--config=/proc/{}/fd/{}",
                    std::process::id(),
                    config.as_raw_fd()
                ));
            }
            command.args(&step[1..]);
        }
        let child = command
            .env("KEYDEX_WORKER", "1")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .spawn()?;
        Ok(Self {
            child,
            stdout,
            stderr,
        })
    }

    // Leave the leader waitable until cleanup. Reaping first could let its
    // numeric PID be reused for a different process group before killpg.
    fn outcome(&self) -> rustix::io::Result<Option<bool>> {
        let id = WaitId::Pid(Pid::from_child(&self.child));
        let flags = WaitIdOptions::NOHANG | WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        loop {
            match waitid(id.clone(), flags) {
                Err(rustix::io::Errno::INTR) => continue,
                status => return status.map(|s| s.map(|s| s.exit_status() == Some(0))),
            }
        }
    }

    pub(super) fn finish(&mut self) -> Result<Option<(Reply, bool)>> {
        let Some(success) = self.outcome()? else {
            return Ok(None);
        };
        fn read(file: &mut File) -> Result<String> {
            file.rewind()?;
            let mut bytes = Vec::new();
            file.take(MAX_OUTPUT as u64 + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= MAX_OUTPUT, "mode output exceeded 8 MiB");
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
        Ok(Some((
            Reply::Output {
                stdout: read(&mut self.stdout)?,
                stderr: read(&mut self.stderr)?,
            },
            success,
        )))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // A failed leader may have left a screenshot/OCR helper running.
        // Successful modes may intentionally launch apps or clipboard owners.
        if matches!(self.outcome(), Ok(None | Some(false))) {
            let _ = kill_process_group(Pid::from_child(&self.child), Signal::KILL);
        }
        let _ = self.child.wait();
    }
}
