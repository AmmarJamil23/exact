//! Interruptible transport for private, non-replayable browser tests.
use super::*;
use rustix::{
    event::{poll, PollFd, PollFlags},
    fs::{fcntl_getfl, fcntl_setfl, OFlags},
    process::{kill_process_group, test_kill_process_group, Pid, Signal},
};
use std::{
    io::ErrorKind,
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
        let mut line = Vec::new();
        self.pipe_failed = true;
        loop {
            if cancel.load(Ordering::Relaxed) {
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
        let stopped = stop_group(&mut self.child, accepted);
        self.leases.clear();
        stopped
    }
}

// The helper leads a private group from spawn. Its browser inherits that group
// before launch can publish a PID or answer the first exchange.
fn stop_group(child: &mut Child, closed: bool) -> Result<(), String> {
    let group = Pid::from_child(child);
    let mut forced = false;
    let mut deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if !forced && (!closed || Instant::now() >= deadline) {
            match kill_process_group(group, Signal::KILL) {
                Ok(()) | Err(rustix::io::Errno::SRCH) => {}
                Err(e) => return Err(format!("Stop browser group {group}: {e}")),
            }
            forced = true;
            deadline = Instant::now() + Duration::from_secs(2);
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            match test_kill_process_group(group) {
                Err(rustix::io::Errno::SRCH) if closed && forced => {
                    return Err("Browser group required forced termination".into())
                }
                Err(rustix::io::Errno::SRCH) if closed && !status.success() => {
                    return Err(format!("Browser helper exited with {status}"))
                }
                Err(rustix::io::Errno::SRCH) => return Ok(()),
                Err(e) => return Err(format!("Check browser group {group}: {e}")),
                Ok(()) => {}
            }
        }
        if forced && Instant::now() >= deadline {
            return Err(format!("Browser group {group} did not exit"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
