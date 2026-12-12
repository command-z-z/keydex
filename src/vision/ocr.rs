//! Capture before mapping the overlay, then recognize off the Wayland thread.
use super::{Frame, Options, Scan, local_tessdata};
use anyhow::{Context, Result, ensure};
use rustix::process::{Pid, Signal, kill_process_group};
use std::{
    io::{Read, Write},
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    thread::{self, JoinHandle},
};

pub struct Reading {
    child: Option<Child>,
    worker: Option<JoinHandle<Result<Scan>>>,
    languages: String,
    separate_group: bool,
}

impl Reading {
    pub(super) fn start(ppm: Vec<u8>, options: Options, languages: &str) -> Result<Self> {
        ensure!(
            languages.split('+').all(|lang| !lang.is_empty()
                && lang.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')),
            "expected a Tesseract language list such as eng or chi_sim+eng"
        );

        let mut command = Command::new("tesseract");
        if let Some(path) = local_tessdata(languages) {
            command.env("TESSDATA_PREFIX", path);
        }
        // Sparse-text layout recognizes scattered UI labels.
        command.args([
            "stdin",
            "stdout",
            "-l",
            languages,
            "--psm",
            "11",
            "-c",
            "tessedit_create_tsv=1",
        ]);
        Self::spawn(command, ppm, options, languages)
    }

    fn spawn(
        mut command: Command,
        ppm: Vec<u8>,
        options: Options,
        languages: &str,
    ) -> Result<Self> {
        // A daemon worker already owns a process group. Keep its OCR helper
        // in that group so IPC cancellation also stops recognition.
        let separate_group = std::env::var_os("KEYDEX_WORKER").is_none();
        if separate_group {
            command.process_group(0);
        }
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("cannot run tesseract for OCR")?;
        // Own the subprocess before taking its pipes so even a thread creation
        // failure passes through the same cancellation path as Escape.
        let mut reading = Self {
            child: Some(child),
            worker: None,
            languages: languages.to_owned(),
            separate_group,
        };
        let child = reading.child.as_mut().unwrap();
        let mut input = child.stdin.take().context("missing OCR stdin")?;
        let mut output = child.stdout.take().context("missing OCR stdout")?;
        reading.worker = Some(thread::Builder::new().name("keydex-ocr".into()).spawn(
            move || {
                let frame = Frame::parse(&ppm)?;
                let mut tsv = Vec::new();
                // Drain stdout while feeding the image. Either pipe can fill.
                thread::scope(|scope| -> Result<()> {
                    let bytes = &ppm[..];
                    let writer = scope.spawn(move || input.write_all(bytes));
                    output.read_to_end(&mut tsv).context("reading OCR output")?;
                    writer
                        .join()
                        .map_err(|_| anyhow::anyhow!("OCR writer panicked"))?
                        .context("sending screenshot to tesseract")
                })?;
                frame.scan(&tsv, options)
            },
        )?);
        Ok(reading)
    }

    pub fn poll(&mut self) -> Result<Option<Scan>> {
        if !self
            .worker
            .as_ref()
            .context("OCR result already consumed")?
            .is_finished()
        {
            return Ok(None);
        }
        let Some(status) = self.child.as_mut().unwrap().try_wait()? else {
            return Ok(None);
        };
        self.finish(status).map(Some)
    }

    pub fn wait(mut self) -> Result<Scan> {
        let status = self
            .child
            .as_mut()
            .unwrap()
            .wait()
            .context("waiting for tesseract")?;
        self.finish(status)
    }

    fn finish(&mut self, status: ExitStatus) -> Result<Scan> {
        self.child.take(); // Process has been reaped; never signal this PID again.
        let result = self.worker.take().unwrap().join();
        ensure!(
            status.success(),
            "Tesseract failed for {}. Check tesseract --list-langs",
            self.languages
        );
        result.map_err(|_| anyhow::anyhow!("OCR worker panicked"))?
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // A wrapper may pass the pipes to a helper process. Close both ends
            // by stopping the private process group before joining the worker.
            if self.separate_group
                && let Some(group) = Pid::from_raw(child.id() as i32)
            {
                let _ = kill_process_group(group, Signal::KILL);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn simulated_ocr(script: &str) -> Reading {
        // Larger than the pipe buffer, including when a child never reads it.
        let mut ppm = b"P6\n512 256\n255\n".to_vec();
        ppm.resize(ppm.len() + 512 * 256 * 3, 255);
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", script]);
        Reading::spawn(
            cmd,
            ppm,
            Options {
                rect: crate::session::Rect {
                    x: 0,
                    y: 0,
                    w: 256,
                    h: 128,
                },
                segment: false,
                hints: false,
                confidence: 35,
            },
            "eng",
        )
        .unwrap()
    }

    #[test]
    fn dropping_a_pending_reading_reaps_the_process_and_unblocks_io() {
        let mut reading = simulated_ocr("exec sleep 10");
        let pid = reading.child.as_ref().unwrap().id();
        assert!(reading.poll().unwrap().is_none());
        drop(reading);
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn poll_scales_result_once_and_does_not_deadlock_on_full_pipes() {
        let mut reading = simulated_ocr(
            r#"
            printf 'level\tpage_num\theader\n'
            head -c 262144 /dev/zero
            cat >/dev/null
            printf '\n5\t1\t1\t1\t1\t1\t10\t20\t40\t16\t90\tHello\n'
        "#,
        );
        let start = Instant::now();
        let words = loop {
            if let Some(words) = reading.poll().unwrap() {
                break words.words;
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(words[0].text, "Hello");
        assert_eq!(words[0].rect.x, 5);
        assert_eq!(words[0].rect.h, 8);
        assert!(reading.poll().is_err());
    }

    #[test]
    fn blocking_reader_reports_child_exit_and_tsv_errors() {
        let failure = simulated_ocr("exit 3").wait().unwrap_err();
        assert!(failure.to_string().contains("Tesseract failed for eng"));
        let invalid = simulated_ocr("cat >/dev/null; echo invalid")
            .wait()
            .unwrap_err();
        assert!(invalid.to_string().contains("TSV header"));
    }
}
