//! Interruptible transport for private, non-replayable browser tests.
use super::*;
use rustix::{
    event::{poll, PollFd, PollFlags},
    fs::{fcntl_getfl, fcntl_setfl, OFlags},
    process::{kill_process, Pid, Signal},
};
use std::{
    io::{self, ErrorKind},
    os::fd::AsFd,
    time::{Duration, Instant},
};

impl Web {
    pub fn launch_test(app: &Path, dir: &Path, cancel: Arc<AtomicBool>) -> Result<Self, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Test interrupted".into());
        }
        Self::start_with(
            app,
            dir.parent().ok_or("Missing test directory")?,
            "web",
            &installed_helper()?,
            Some(cancel),
        )
    }

    pub(super) fn ready_port(&mut self) -> Result<(), String> {
        if self.test.is_some() {
            for fd in [self.input.as_fd(), self.output.get_ref().as_fd()] {
                fcntl_getfl(fd)
                    .and_then(|flags| fcntl_setfl(fd, flags | OFlags::NONBLOCK))
                    .map_err(|e| e.to_string())?;
            }
        }
        let ready = self.transact(&[])?;
        let port = self
            .claim_port(ready["port"].as_u64())
            .map_err(|error| format!("Web launch: {ready}; {error}"))?;
        if self.test.is_some() && ready["authored"] != true {
            return Err("Update the installed browser helper to run authored tests".into());
        }
        self.leases.push(port);
        Ok(())
    }

    pub(super) fn transact(&mut self, mut bytes: &[u8]) -> Result<serde_json::Value, String> {
        let Some(cancel) = &self.test else {
            self.input
                .write_all(bytes)
                .and_then(|_| self.input.flush())
                .map_err(|e| e.to_string())?;
            return self.read();
        };
        if self.pipe_failed {
            return Err("Browser transport stopped".into());
        }
        // One deadline covers partial writes, partial replies and a silent helper.
        let deadline = Instant::now() + Duration::from_secs(30);
        // Let launch publish the browser PID before acting on an interrupt.
        let launching = bytes.is_empty();
        let mut line = Vec::new();
        self.pipe_failed = true;
        loop {
            if !launching && cancel.load(Ordering::Relaxed) {
                return Err("Test interrupted".into());
            }
            if Instant::now() >= deadline {
                return Err("Browser timed out after 30 seconds".into());
            }
            let pending = if bytes.is_empty() {
                match exact_session_host::read_reply(&mut self.output, &mut line) {
                    Ok(0) => return Err("Browser closed before answering".into()),
                    Ok(_) => {
                        let reply = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
                        self.pipe_failed = false;
                        return Ok(reply);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        PollFd::new(self.output.get_ref(), PollFlags::IN)
                    }
                    Err(e) => return Err(e.to_string()),
                }
            } else {
                match self.input.write(bytes) {
                    Ok(0) => return Err("Browser closed before reading".into()),
                    Ok(n) => {
                        bytes = &bytes[n..];
                        continue;
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        PollFd::new(&self.input, PollFlags::OUT)
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.to_string()),
                }
            };
            let wait = Duration::from_millis(100).try_into().unwrap();
            if let Err(e) = poll(&mut [pending], Some(&wait)) {
                if e != rustix::io::Errno::INTR {
                    return Err(e.to_string());
                }
            }
        }
    }

    pub(super) fn release_test(&mut self, accepted: bool) -> Result<(), String> {
        self.closed = true;
        let mut failures = Vec::new();
        if let Err(e) = stop_helper(&mut self.child, accepted) {
            failures.push(e);
        }
        if let Err(e) = self.check_browser_exit() {
            failures.push(e);
        }
        self.leases.clear();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join(". "))
        }
    }

    fn check_browser_exit(&self) -> Result<(), String> {
        let record = match std::fs::read(self.dir.join("resources.json")) {
            Ok(record) => record,
            Err(e) if self.leases.len() == 1 && e.kind() == io::ErrorKind::NotFound => {
                return Ok(())
            }
            Err(e) => return Err(format!("Read browser receipt: {e}")),
        };
        let record: serde_json::Value =
            serde_json::from_slice(&record).map_err(|e| e.to_string())?;
        let pid = record["browser"]
            .as_i64()
            .and_then(|pid| i32::try_from(pid).ok())
            .filter(|pid| *pid > 0)
            .and_then(Pid::from_raw)
            .ok_or("Missing browser PID")?;
        let running =
            || exact_session_host::lease::process_identity(pid.as_raw_nonzero().get() as u32);
        if running()?.is_none() {
            return Ok(());
        }
        let profile = format!(
            "--user-data-dir={}/profile-{}",
            self.dir.display(),
            self.child.id()
        );
        let ps = Command::new("ps")
            .args(["-ww", "-p", &pid.to_string(), "-o", "command="])
            .output()
            .map_err(|e| e.to_string())?;
        if !String::from_utf8_lossy(&ps.stdout).contains(&profile) {
            return if running()?.is_none() {
                Ok(())
            } else {
                Err("Could not identify the remaining browser".into())
            };
        }
        kill_process(pid, Signal::KILL).map_err(|e| format!("Stop browser: {e}"))?;
        let until = Instant::now() + Duration::from_secs(2);
        while running()?.is_some() {
            if Instant::now() > until {
                return Err(format!("Browser {pid} did not exit"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(format!("Browser {pid} required forced termination"))
    }
}

fn stop_helper(child: &mut Child, closed: bool) -> Result<(), String> {
    let wait = |child: &mut Child| -> Result<_, String> {
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Ok(status);
            }
            if Instant::now() >= until {
                return Err("Browser helper did not exit".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    if closed {
        if let Ok(status) = wait(child) {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("Browser helper exited with {status}"))
            };
        }
    }
    child
        .kill()
        .map_err(|e| format!("Stop browser helper: {e}"))?;
    wait(child)?;
    if closed {
        Err("Browser helper required forced termination".into())
    } else {
        Ok(())
    }
}
