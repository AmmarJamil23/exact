use std::{env, fs, path::PathBuf};

#[path = "tests/support/indexed_plans.rs"]
mod indexed_plans;
#[path = "tests/support/selection_cases.rs"]
mod selection_cases;

fn main() {
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    selection_cases::write(&output);
    indexed_plans::write(&output);

    let sources = [
        ("hello", "../../apps/hello/app.contract"),
        (
            "opacity-only",
            "../core-engine/tests/fixtures/opacity-only.contract",
        ),
        (
            "line-clamp",
            "../core-link/tests/fixtures/line-clamp.contract",
        ),
        ("colour", "../core-link/tests/fixtures/colour.contract"),
        ("live-font", "fixtures/live-font.contract"),
        ("grouped-button", "fixtures/grouped-button.contract"),
        ("list", "fixtures/list-product.contract"),
        (
            "display-fill",
            "../core-plan/tests/fixtures/display-length-fill.contract",
        ),
        (
            "display-nested",
            "../core-plan/tests/fixtures/display-length-nested.contract",
        ),
        ("route", "fixtures/route-product.contract"),
    ];
    let fixtures = sources.into_iter().map(|(name, source)| {
        println!("cargo:rerun-if-changed={source}");
        let plan = contract::compile(&fs::read_to_string(source).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        (name, plan)
    });
    for (name, plan) in fixtures.chain(selection_cases::length_aliases(&output)) {
        let links = match name {
            "line-clamp" | "grouped-button" | "direct" | "alias" | "override" => {
                exact_core_link::emit_uikit(&plan, false, false, true, false)
            }
            "live-font" => {
                exact_core_link::emit_uikit_development(&plan, false, false, true, false)
            }
            _ => exact_core_link::emit(&plan),
        }
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        fs::write(output.join(format!("{name}.plan")), plan.encode()).unwrap();
        fs::write(output.join(format!("{name}.links.rs")), links).unwrap();
    }
}
