use exact_diag::{ids, Diagnostic};
use exact_native_cache::Cache;
use exact_op::{Outcome, Request};

pub fn run(request: &Request) -> Outcome {
    let refuse = |id, text: String| Outcome::refused(vec![Diagnostic::new(id, text)]);
    let mode = request.target.as_deref().unwrap_or("stats");
    if !matches!(mode, "stats" | "verify" | "prune" | "why") {
        let usage = "choose stats, why, verify or prune";
        return refuse(ids::CLI_UNEXPECTED_ARGUMENT, usage.into());
    }
    match Cache::report(mode) {
        Ok((result, text)) => Outcome::new(result, text),
        Err(e) => refuse(ids::CLI_INTERNAL, format!("Cache {mode} failed. {e}")),
    }
}
