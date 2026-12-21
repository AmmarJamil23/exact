use exact_diag::{catalog, ids, Applicability, Class, Diagnostic, Fix, Id, Severity};
use exact_op::{Outcome, Request};
use exact_toolchain::Refusal;
use std::path::PathBuf;

const OLD_HEAD: Id = Id {
    name: "toolchain.head-old",
    class: Class::Finding,
    severity: Severity::Error,
    title: "The signed head is older than three days",
};

pub fn run(request: &Request) -> Outcome {
    let unset = "set EXACT_TOOLCHAIN_ORIGIN to an HTTPS URL, or run \
                 exact-bootstrap APP DIRECTORY CACHE --airgapped-origin -- update [--check]";
    let check = request.flag("check");
    let releases = request.flag("releases");
    let all_pages = request.flag("all-pages");
    let trust_root_arg = request.path("trust-root");
    let list = ["exact", "update", "--check", "--releases"];
    if !releases && (all_pages || trust_root_arg.is_some()) {
        let (flag, example) = if all_pages {
            ("--all-pages", "--all-pages")
        } else {
            ("--trust-root", "--trust-root <path>")
        };
        let msg = format!("{flag} requires --releases");
        let fix = Fix::command(
            format!("Pass --check --releases {example}"),
            Applicability::None,
            list.into_iter().chain(all_pages.then_some(flag)),
        );
        let d = Diagnostic::new(ids::CLI_UNEXPECTED_ARGUMENT, msg)
            .lost("No catalog or pin was checked.")
            .fix(fix);
        return Outcome::refused(vec![d]);
    }
    if releases && !check {
        return Outcome::refused(vec![Diagnostic::new(
            ids::CLI_MISSING_ARGUMENT,
            "--releases is read-only and requires --check",
        )
        .lost("No catalog was read and app.json was not changed.")
        .fix(Fix::command(
            "List verified releases read-only",
            Applicability::None,
            list.into_iter().chain(["--json"]),
        ))]);
    }
    let env_path = |key| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let refused = |error| Outcome::refused(vec![finding(error)]);
    let anchor = releases.then(|| {
        trust_root_arg
            .or_else(|| env_path("EXACT_TOOLCHAIN_TRUST_ROOT"))
            .unwrap_or_else(|| request.cwd.clone())
    });
    let Some(origin) = env_path("EXACT_TOOLCHAIN_ORIGIN") else {
        return refused(Refusal::new("toolchain.offline", unset));
    };
    if let Some(anchor) = anchor {
        return exact_toolchain::catalog::list_releases(&origin, &anchor, all_pages, false)
            .map(|catalog| Outcome::new(serde_json::json!(catalog), catalog.text()))
            .unwrap_or_else(refused);
    }
    let update = match exact_toolchain::update(&request.cwd, &origin, check) {
        Ok(update) => update,
        Err(error) => return refused(error),
    };
    let mut outcome = Outcome::new(serde_json::json!(update), update.text());
    if check && update.head_age_warning {
        let mut age = Diagnostic::new(
            OLD_HEAD,
            "Confirm the current head with the release operator.",
        )
        .lost("The toolchain pin is unchanged.")
        .fix(Fix::command(
            "Recheck after confirming the current head",
            Applicability::None,
            ["exact", "update", "--check"],
        ));
        age.doc = "LLP 1172.025.001".into();
        outcome.findings.push(age);
    }
    outcome
}

fn finding(error: Refusal) -> Diagnostic {
    let diagnostic = if let Some(entry) = catalog::find(error.code) {
        let own = error.remedy.iter().map(|remedy| format!("; {remedy}"));
        let said = own.fold(error.reason.clone(), |said, own| said + &own);
        Diagnostic::new(entry.id, said)
    } else {
        Diagnostic::new(ids::CLI_INTERNAL, error.to_string()).actual(error.code)
    };
    diagnostic
        .lost(match error.code {
            "toolchain.durability-uncertain" => {
                "The new pin is visible. Its survival across a restart is uncertain."
            }
            "toolchain.app-cleanup-pending" => {
                "Nothing: app.json holds the pin named above, durably; the next update removes the displaced copy and the exchange record."
            }
            "toolchain.app-saved" => {
                "Nothing was discarded: app.json and the saved file named above are both kept, and app.json may hold the new pin."
            }
            _ => "The toolchain pin is unchanged.",
        })
        .fix(Fix::command(
            "Check the origin after repairing the reported input",
            Applicability::None,
            ["exact", "update", "--check"],
        ))
}
