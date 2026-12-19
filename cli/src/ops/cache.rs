use exact_diag::{ids, Diagnostic};
use exact_native_cache::Cache;
use exact_op::{Outcome, Request};
use serde_json::json;

pub fn run(request: &Request) -> Outcome {
    let refuse = |id, text: String| Outcome::refused(vec![Diagnostic::new(id, text)]);
    let mode = request.target.as_deref().unwrap_or("stats");
    if !matches!(mode, "stats" | "verify" | "prune" | "why") {
        let usage = "choose stats, why, verify or prune";
        return refuse(ids::CLI_UNEXPECTED_ARGUMENT, usage.into());
    }
    let cache = Cache::local();
    let trace = cache.as_ref().and_then(Cache::last_trace);
    let (products, bytes, invalid) = match cache.map_or(Ok((0, 0, 0)), |c| c.inspect(mode)) {
        Ok(stats) => stats,
        Err(e) => return refuse(ids::CLI_INTERNAL, format!("Cache {mode} failed. {e}")),
    };
    let missing = "No recorded lookup. Set EXACT_CACHE_TRACE=1 when building.";
    let detail = match mode {
        "verify" => format!(", {invalid} invalid"),
        "why" => format!("\n{}", trace.as_deref().unwrap_or(missing)),
        _ => String::new(),
    };
    let text = format!("{products} native build products, {bytes} bytes{detail}");
    let invalid = (mode == "verify").then_some(invalid);
    let result = json!({"last_trace":trace,"products":products,"bytes":bytes,"invalid":invalid});
    Outcome::new(result, text)
}
