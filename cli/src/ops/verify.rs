//! Authored tests and hostless counterexample replays.
use exact_diag::Applicability;
use exact_op::{Outcome, Request};
use serde_json::Value;

pub fn test(request: &Request) -> Outcome {
    if request.host != Some("web") {
        return exact_session::cli::test_with_builder(request, crate::APP_BUILDER);
    }
    // A refused case must not need a browser or fetch its tools.
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hook = match signal_hook::flag::register(signal_hook::consts::SIGINT, cancelled.clone()) {
        Ok(hook) => hook,
        Err(e) => return Outcome::refused(vec![crate::internal(&e.to_string(), None)]),
    };
    let parts = std::sync::OnceLock::new();
    let launch = std::sync::Arc::new(move |app: &std::path::Path, dir: &std::path::Path| {
        if let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") {
            let install =
                || crate::install_parts(root.as_ref(), exact_toolchain::Use::Browser, app);
            parts
                .get_or_init(install)
                .as_ref()
                .map_err(ToString::to_string)?;
        }
        Ok(Box::new(exact_session_web::Web::launch_test(
            app,
            dir,
            cancelled.clone(),
        )?) as _)
    });
    let hosts = exact_session::Hosts::default().carrier("web", launch);
    let result = exact_session::cli::web_test(request, hosts);
    signal_hook::low_level::unregister(hook);
    result
}

pub fn verify(request: &Request) -> Outcome {
    if let Some(out) = super::check::configured(request, "app.contract", false) {
        if out.result["ok"] != true {
            return Outcome::refused(out.findings);
        }
    }
    with_replays(exact_session::cli::verify(request))
}

pub fn wait(request: &Request) -> Outcome {
    with_replays(exact_session::cli::wait(request))
}

fn with_replays(mut outcome: Outcome) -> Outcome {
    outcome.next.extend(replays(&outcome.result));
    outcome
}

fn replay_argv(input: &str) -> Option<Vec<String>> {
    let positional =
        |s: &str| (s == "-" || !s.starts_with('-')) && !crate::table::HOSTS.contains(&s);
    if input == "back" {
        return Some(vec!["exact".into(), "back".into()]);
    }
    let (op, arg) = input.split_once(' ')?;
    let mut argv = vec!["exact".into(), op.into()];
    match op {
        "open" if positional(arg) => argv.push(arg.into()),
        "press" if positional(arg) && !arg.starts_with("node ") => argv.push(arg.into()),
        "clock" => {
            let ms: f64 = arg.strip_prefix('+')?.parse().ok()?;
            (ms.is_finite() && ms >= 0.).then_some(())?;
            argv.push(arg.into());
        }
        "type" => {
            // The journal writes the text as a JSON string. A test ID can contain spaces.
            let (target, text) = arg.match_indices(" \"").find_map(|(i, _)| {
                serde_json::from_str::<String>(&arg[i + 1..])
                    .ok()
                    .map(|text| (&arg[..i], text))
            })?;
            let target = positional(target).then_some(target)?;
            argv.extend([target.into(), format!("--text={text}")]);
        }
        _ => return None,
    }
    argv.iter().all(|arg| !arg.contains('\0')).then_some(argv)
}

/// A counterexample gets replay commands only when every input can be repeated by name.
fn replays(result: &Value) -> Vec<exact_op::Next> {
    let uikit = |model: &Value| model == exact_session_verify::UIKIT_MODEL;
    if result["world"]
        .as_array()
        .is_some_and(|world| world.iter().any(uikit))
    {
        return vec![];
    }
    let claims = ["claims", "properties"]
        .into_iter()
        .flat_map(|k| result[k].as_array().into_iter().flatten());
    let mut next = vec![];
    for claim in claims.filter(|c| c["verdict"] == "false") {
        let inputs = claim["counterexample"]["inputs"]
            .as_array()
            .into_iter()
            .flatten();
        let commands: Option<Vec<_>> = inputs.map(|value| replay_argv(value.as_str()?)).collect();
        let fact = claim["fact"].as_str().unwrap_or_default();
        let why = format!(
            "replays the {fact} counterexample from launch, in a session with no other journal"
        );
        next.extend(commands.into_iter().flatten().map(|argv| exact_op::Next {
            argv,
            why: why.clone(),
            applicability: Applicability::None,
        }));
    }
    next
}

#[cfg(test)]
mod tests {
    use super::replay_argv;

    #[test]
    fn hostless_replays_require_a_positional_target_and_an_os_argument() {
        for input in [
            "press web",
            "press --help",
            r#"type ios "x""#,
            r#"type title "\u0000""#,
        ] {
            assert!(replay_argv(input).is_none(), "{input}");
        }
        assert_eq!(replay_argv("press -").unwrap(), ["exact", "press", "-"]);
    }
}
