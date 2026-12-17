use exact_diag::{ids, Diagnostic};
use exact_native_cache::Cache;
use exact_op::{Outcome, Request};
use serde_json::json;

pub fn run(request: &Request) -> Outcome {
    let mode = request.target.as_deref().unwrap_or("stats");
    if !matches!(mode, "stats" | "verify" | "prune" | "why") {
        return Outcome::refused(vec![Diagnostic::new(
            ids::CLI_UNEXPECTED_ARGUMENT,
            "choose stats, why, verify or prune",
        )]);
    }
    let cache = Cache::local();
    let trace = cache.as_ref().and_then(Cache::last_trace);
    let result = cache.map_or(Ok((0, 0, 0)), |cache| cache.inspect(mode));
    match result {
        Ok((products, bytes, invalid)) => {
            let mut text = format!("{products} native build products, {bytes} bytes");
            if mode == "verify" {
                text.push_str(&format!(", {invalid} invalid"));
            }
            if mode == "why" {
                text.push_str("\n");
                text.push_str(
                    trace
                        .as_deref()
                        .unwrap_or("No recorded lookup. Set EXACT_CACHE_TRACE=1 when building."),
                );
            }
            Outcome::new(
                json!({"last_trace":trace,"products":products,"bytes":bytes,"invalid":(mode=="verify").then_some(invalid)}),
                text,
            )
        }
        Err(e) => Outcome::refused(vec![Diagnostic::new(
            ids::CLI_INTERNAL,
            format!("Cannot {mode} native cache. {e}"),
        )]),
    }
}
