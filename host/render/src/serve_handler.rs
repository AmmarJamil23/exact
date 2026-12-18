//! In-process request handler over [`super::Shared`]: same render workers, page cache,
//! compression variants, and checkpoint store as [`super::Server`] without a loopback socket.
use super::{finish, invalid_header, parse_request, respond, Request, Response, Serve, Shared};
use exact_plan::Plan;
use exact_runner::DataSource;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};

/// A response produced in-process by [`Handler::handle`].
pub struct Handled {
    /// HTTP status code.
    pub status: u16,
    /// Response headers as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
    /// Response body bytes (empty for `HEAD` and `304`).
    pub body: Vec<u8>,
}

struct Job {
    request: Request,
    reply: mpsc::SyncSender<Handled>,
}

/// In-process render handler backed by the same worker pool and caches as [`super::Server`].
pub struct Handler {
    shared: Arc<Shared>,
    waiting: Arc<(Mutex<(VecDeque<Job>, usize)>, Condvar)>,
    stop: Arc<AtomicBool>,
}

impl Handler {
    /// Start render workers and file compression warmer without binding a TCP listener.
    pub fn start<D: DataSource + 'static>(
        serve: Serve,
        plan: Plan,
        grants: &str,
        data: fn() -> D,
    ) -> std::io::Result<Handler> {
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared::build(
            serve,
            plan,
            grants,
            "the plan served",
            stop.clone(),
        )?);
        let waiting = Arc::new((Mutex::new((VecDeque::<Job>::new(), 0usize)), Condvar::new()));
        for _ in 0..shared.serve.renders.max(1) {
            let (shared, waiting, stop) = (shared.clone(), waiting.clone(), stop.clone());
            std::thread::spawn(move || {
                crate::executor::set_http_cache(shared.http_cache.clone());
                let (state, ready) = &*waiting;
                crate::make_realm(data, &shared.plan);
                loop {
                    let job = {
                        let mut state = state.lock().unwrap();
                        state.1 += 1;
                        loop {
                            if let Some(job) = state.0.pop_front() {
                                state.1 -= 1;
                                break job;
                            }
                            if stop.load(Ordering::Relaxed) {
                                crate::shutdown_render_thread();
                                return;
                            }
                            state = ready.wait(state).unwrap();
                        }
                    };
                    let _ = job.reply.send(run_job(job.request, &shared, data));
                }
            });
        }
        Ok(Handler {
            shared,
            waiting,
            stop,
        })
    }

    /// Handle one request in-process on the render worker pool.
    /// Returns 503 immediately when the queue is full (same backpressure as [`super::Server`]).
    pub fn handle(&self, method: &str, target: &str, headers: &[(&str, &str)]) -> Handled {
        if !target.starts_with('/') || target.chars().any(char::is_control) {
            return Handled {
                status: 400,
                headers: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
                body: b"bad request\n".to_vec(),
            };
        }
        let request = parse_request(method, target, "HTTP/1.1", false, headers);
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let (state, ready) = &*self.waiting;
            let mut state = state.lock().unwrap();
            if self.stop.load(Ordering::Relaxed)
                || state.0.len() >= state.1 + self.shared.serve.queue
            {
                return Handled {
                    status: 503,
                    headers: vec![
                        ("Content-Type".into(), "text/plain; charset=utf-8".into()),
                        ("Cache-Control".into(), "no-store".into()),
                    ],
                    body: b"busy\n".to_vec(),
                };
            }
            state.0.push_back(Job { request, reply: tx });
            ready.notify_one();
        }
        rx.recv().unwrap_or_else(|_| Handled {
            status: 500,
            headers: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
            body: b"render worker stopped\n".to_vec(),
        })
    }

    /// The primary `Content-Security-Policy` value computed for this site's documents.
    pub fn csp(&self) -> Option<&str> {
        self.shared
            .csp
            .lines()
            .find_map(|line| line.strip_prefix("Content-Security-Policy: "))
    }

    /// Look up a deferred checkpoint (`/.exact/checkpoint/<hex>.json`) directly in memory.
    pub fn checkpoint(&self, path: &str) -> Option<Arc<str>> {
        let hash = path
            .strip_prefix("/.exact/checkpoint/")?
            .strip_suffix(".json")?;
        if hash.len() != 32
            || !hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return None;
        }
        self.shared.checkpoints.get(hash)
    }

    /// Stop workers once queued work finishes.
    pub fn stop(&self) {
        // Synchronize with the workers' final check before they go to sleep.
        let _guard = self.waiting.0.lock().unwrap();
        self.stop.store(true, Ordering::SeqCst);
        self.waiting.1.notify_all();
    }
}

impl Drop for Handler {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_job<D: DataSource + 'static>(
    request: Request,
    shared: &Arc<Shared>,
    data: fn() -> D,
) -> Handled {
    let head = request.method == "HEAD";
    let response = if request.method != "GET" && !head {
        Response::text(405, "GET or HEAD\n").header("Allow", "GET, HEAD")
    } else {
        finish(respond(&request, shared, data, None), &request)
    };
    if response.headers.iter().any(|(_, v)| invalid_header(v)) {
        return Handled {
            status: 500,
            headers: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())],
            body: b"invalid response header\n".to_vec(),
        };
    }
    let page = response
        .headers
        .iter()
        .any(|(name, value)| *name == "Content-Type" && value.starts_with("text/html"));
    let mut headers: Vec<(String, String)> = Vec::new();
    if response.status == 304 {
        for (name, value) in &response.headers {
            if matches!(*name, "ETag" | "Cache-Control" | "Vary" | "Expires" | "Age") {
                headers.push(((*name).into(), value.clone()));
            }
        }
        if page {
            for line in shared.page_headers.lines() {
                if let Some((k, v)) = line.split_once(": ") {
                    if k == "Vary" {
                        headers.push((k.into(), v.into()));
                    }
                }
            }
        }
        return Handled {
            status: 304,
            headers,
            body: Vec::new(),
        };
    }
    for (name, value) in &response.headers {
        headers.push(((*name).into(), value.clone()));
    }
    if page {
        for block in [&shared.csp, &shared.page_headers] {
            for line in block.lines() {
                if let Some((k, v)) = line.split_once(": ") {
                    headers.push((k.into(), v.into()));
                }
            }
        }
    }
    if !response
        .headers
        .iter()
        .any(|(name, _)| *name == "Referrer-Policy")
    {
        headers.push((
            "Referrer-Policy".into(),
            "strict-origin-when-cross-origin".into(),
        ));
    }
    headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
    let body = if head {
        Vec::new()
    } else if let Some((file, size)) = response.file {
        let Some(bytes) = read_file(file.as_ref(), size) else {
            return Handled {
                status: 500,
                headers: vec![("Cache-Control".into(), "no-store".into())],
                body: b"file read failed\n".to_vec(),
            };
        };
        bytes
    } else {
        response.body
    };
    Handled {
        status: response.status,
        headers,
        body,
    }
}

// A file that changed after the size check must not yield a partial success.
fn read_file(reader: impl Read, size: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(size).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == size).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_runner::{DataError, Value};

    #[derive(Default)]
    struct Empty;
    impl exact_runner::HostWork for Empty {}
    impl DataSource for Empty {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    #[test]
    fn file_response_requires_the_declared_bytes() {
        assert_eq!(read_file(&b"ab"[..], 3), None);
        assert_eq!(read_file(&b"abc"[..], 2).unwrap(), b"ab");
    }

    #[test]
    fn handles_health_and_static_files_without_binding_a_socket() {
        let dir = std::env::temp_dir().join(format!("exact-handler-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let plan = exact_plan::Plan::default();
        std::fs::write(
            dir.join("shell.html"),
            r#"<!doctype html><div id="exact-root"></div>"#,
        )
        .unwrap();
        std::fs::write(dir.join("app.plan"), plan.encode()).unwrap();
        std::fs::write(dir.join("hello.txt"), "hello exact").unwrap();

        let serve = Serve {
            dist: dir.clone(),
            port: 0,
            name: "test".into(),
            origin: None,
            deadline: crate::DEADLINE,
            renders: 1,
            queue: 4,
            viewport: exact_runner::Viewport::default(),
            lifetime: std::time::Duration::from_secs(60),
            generations: None,
        };
        let handler = Handler::start(serve, plan, "", Empty::default).unwrap();
        assert!(handler.csp().is_some());

        let health = handler.handle("GET", "/.exact/health", &[]);
        assert_eq!(health.status, 200);
        assert_eq!(health.body, b"ok\n");

        let file = handler.handle("GET", "/hello.txt", &[]);
        assert_eq!(file.status, 200);
        assert_eq!(file.body, b"hello exact");

        let metadata = handler.handle("HEAD", "/hello.txt", &[]);
        assert_eq!(metadata.status, 200);
        assert!(metadata.body.is_empty());
        let refused = handler.handle("POST", "/hello.txt", &[]);
        assert_eq!(refused.status, 405);

        assert!(handler
            .checkpoint("/.exact/checkpoint/00000000000000000000000000000000.json")
            .is_none());
        handler.stop();
        assert_eq!(handler.handle("GET", "/hello.txt", &[]).status, 503);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
