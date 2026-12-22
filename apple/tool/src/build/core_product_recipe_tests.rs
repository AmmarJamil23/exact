use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn recipe(
    directory: &str,
    target: &str,
    development: bool,
    catalogue: &str,
    piece: &str,
    images: bool,
    tier2: bool,
    links: Option<&str>,
) -> Vec<String> {
    recipe_with_options(
        directory,
        target,
        development,
        catalogue,
        piece,
        images,
        false,
        tier2,
        false,
        false,
        false,
        links,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recipe_with_options(
    directory: &str,
    target: &str,
    development: bool,
    catalogue: &str,
    piece: &str,
    images: bool,
    worlds: bool,
    tier2: bool,
    gestures: bool,
    ibex_carrier: bool,
    tier2_stress_lab: bool,
    links: Option<&str>,
) -> Vec<String> {
    let mut selected = Selected::of(&BuildAction::LinkOwn(if tier2 {
        Own::Tier2
    } else {
        Own::Core
    }));
    selected.config.images = images;
    selected.config.worlds = worlds;
    selected.config.gestures = gestures;
    selected.config.ibex_carrier = ibex_carrier;
    selected.stress_lab = tier2_stress_lab;
    let plan = selected.ios_plan(development, (catalogue, target, piece), false);
    core_archive_recipe(directory, &plan, links).unwrap()
}

#[test]
fn only_described_buttons_select_the_hint_publisher() {
    for (element, enabled) in [
        (r#"button "Share" title="Send""#, false),
        (r#"button "Share" aria-description="Send""#, true),
        (
            r#"input aria-label="Name" aria-description="Full name""#,
            false,
        ),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {element}\n")).unwrap();
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        own.select_app_providers(&plan, &serde_json::json!({}), true)
            .unwrap();
        for catalogue in ["rust", "rust-native", "rust-admission"] {
            let archive = own.ios_plan(false, (catalogue, "aarch64-apple-ios", "inputs"), true);
            let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
            assert_eq!(
                args.iter().any(|arg| arg.contains("exact_advisory")),
                enabled,
                "{element} in {catalogue}"
            );
        }
    }
}

#[test]
fn uikit_release_links_stacking_only_when_the_plan_needs_paint_order() {
    for (sibling, stacking) in [("", false), ("      box height=80\n", true)] {
        let plan = contract::compile(&format!(
            r#"component App:
  view:
    column position="relative":
{sibling}      column height=40:
        text "Badge" position="absolute" top=0 left=0
"#
        ))
        .unwrap();
        let selected = registered_product(&plan, Own::Core, false, false);
        for target in ["aarch64-apple-ios", "aarch64-apple-ios-sim"] {
            let archive = selected.ios_plan(false, ("rust", target, "session"), false);
            let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
            assert_eq!(
                args.iter().any(|arg| arg.contains(NO_STD)),
                !stacking,
                "{target}"
            );
        }
    }
}

#[test]
fn slider_text_links_only_for_described_sliders_or_reload() {
    let dir = tempfile::tempdir().unwrap();
    for description in ["", r#"aria-valuetext="Half""#] {
        let app = contract::compile(&format!(
            r#"component App:
  view:
    column:
      input type="range" value=50 aria-label="Volume" {description}
      box aria-valuetext="Other"
"#
        ))
        .unwrap();
        for reload in [false, true] {
            let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
            let hooks = swift_link::select_opt_in_hosts(
                &app,
                dir.path(),
                false,
                reload,
                false,
                &mut Vec::new(),
                &own,
            )
            .unwrap();
            let expected = reload || !description.is_empty();
            let mut swift = String::new();
            hooks.emit(&mut swift);
            assert!(swift.contains(&format!("linksSliderText() -> Bool {{ {expected} }}")));
            own.config.slider_text = hooks.slider_text;
            let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
            let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
            assert_eq!(
                args.iter().any(|a| a.contains("exact_slider_text")),
                expected
            );
        }
    }
}

#[test]
fn file_picker_links_cancellation_only_for_file_listeners_or_reload() {
    let dir = tempfile::tempdir().unwrap();
    for listener in ["", "cancel=reset"] {
        let app = contract::compile(&format!(
            r#"component App:
  state count = 0
  action reset:
    count = 0
  view:
    column:
      input type="file" aria-label="Upload" {listener}
      dialog id="draft" aria-label="Draft" cancel=reset:
        text "Draft"
"#
        ))
        .unwrap();
        for reload in [false, true] {
            let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
            let hooks = swift_link::select_opt_in_hosts(
                &app,
                dir.path(),
                false,
                reload,
                false,
                &mut Vec::new(),
                &own,
            )
            .unwrap();
            let expected = reload || !listener.is_empty();
            assert!(hooks.file_picker);
            assert_eq!(hooks.file_cancel, expected);
            own.config.file_picker = hooks.file_picker;
            own.config.file_cancel = hooks.file_cancel;
            let plan = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
            let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
            assert_eq!(
                args.iter().any(|a| a.contains("exact_file_cancel")),
                expected
            );
        }
    }
}

#[test]
fn only_computed_after_selects_the_delay_reader() {
    for simulator in [false, true] {
        assert!(archive_recipes(simulator)
            .iter()
            .all(|args| args.iter().any(|s| s.contains("exact_literal_timers"))));
    }
    for (delay, computed) in [("250", false), ("ms", true)] {
        let plan = contract::compile(&format!(
            r#"component App:
  state ms = 250
  action stop:
    ms = 0
  task retry when ms > 0:
    after({delay}, stop)
  view:
    text "Retry"
"#
        ))
        .unwrap();
        let mut selected = Selected::of(&BuildAction::Link);
        selected
            .select_app_providers(&plan, &serde_json::Value::Null, true)
            .unwrap();
        assert_eq!(selected.is_core(), computed);
        let product = selected.ios_plan(false, ("rust", "aarch64-apple-ios", "inputs"), false);
        let args = core_archive_recipe("out", &product, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|s| s.contains("exact_literal_timers")),
            !computed
        );
    }
}

#[test]
fn only_a_fixed_literal_uses_the_text_session() {
    use exact_plan::input::TEXT_ROOT_TABLES;
    use exact_plan::{table_id, Plan, PlanError};
    let literal = contract::compile("component App:\n  view:\n    text \"Other text\"\n").unwrap();
    assert!(Plan::decode_admitted::<TEXT_ROOT_TABLES>(&literal.encode()).is_ok());
    let mut extra = literal.clone();
    extra.add_hatch("badge", Plan::hatch_platform_bit("web"));
    assert!(matches!(
        Plan::decode_admitted::<TEXT_ROOT_TABLES>(&extra.encode()),
        Err(PlanError::UnadmittedTable {
            id: table_id::HATCHES,
            ..
        })
    ));
    let boxes = contract::compile("component App:\n  view:\n    box:\n      text \"Other text\"\n")
        .unwrap();
    for (plan, development, updates, expected) in [
        (&literal, false, false, "session"),
        (&extra, false, false, "transport"),
        (&literal, true, false, "transport"),
        (&literal, false, true, "transport"),
        (&boxes, false, false, "transport"),
    ] {
        let mut selected = Selected::for_build(&BuildAction::Link, development);
        selected.config.delivery_check = updates;
        let piece = selected.base_session(plan);
        let (_, registry) = register(
            &mut selected,
            plan,
            false,
            false,
            false,
            ("header", "registry"),
        );
        let archive = selected
            .archive(
                Path::new("/out"),
                Options {
                    development,
                    ..Options::release(false)
                },
                Path::new("/catalogue"),
                ("rust", "aarch64-apple-ios", piece),
                false,
            )
            .unwrap();
        assert!(archive.ends_with(format!("libexact_apple_{expected}.a")));
        assert_eq!(registry.contains(OPENS), expected == "session");
        assert_eq!(registry.contains("fixedTextRoot"), expected == "session");
    }
}

#[test]
fn the_slot_parent_decides_whether_a_link_needs_inline_controls() {
    let calls = "      Panel():\n        text \"Other\" href=\"/\"\n".repeat(64);
    let source = format!(
        r#"component App:
  view:
    column:
      button "Save" -exact-control-size="small"
{calls}component Panel:
  slot
  view:
    column:
      children
"#
    );
    let mut plan = contract::compile(&source).unwrap();
    assert_eq!(plan.component_uses.len(), 64);
    assert_eq!(plan.component_use_frames.len(), 64);
    let titles = button_metrics::content(&plan).titles;
    assert_eq!(titles, [((1, 2), ["Save".to_owned()].into())].into());
    let inline = |plan: &exact_plan::Plan| {
        swift_link::text_sources(&mut Vec::new(), false, false, plan, false)
    };
    assert!(!inline(&plan));
    // Contract only permits explicit runs in a paragraph. A decoded plan can use a slot.
    let parent = plan.component_slots[0].parent.unwrap();
    plan.nodes.to_mut()[parent.0 as usize].node_type = exact_schema::NodeType::Text as u8;
    assert!(inline(&exact_plan::Plan::decode(&plan.encode()).unwrap()));
}

#[test]
fn only_macos_release_archives_merge_functions_and_tails() {
    let own = Selected::of(&BuildAction::LinkOwn(Own::Core));
    for (target, development, debug_info, merge, outline) in [
        ("aarch64-apple-darwin", false, true, true, true),
        ("aarch64-apple-darwin", false, false, true, true),
        ("x86_64-apple-darwin", false, true, true, false),
        ("aarch64-apple-darwin", true, false, false, false),
        ("aarch64-apple-ios", false, false, false, false),
        ("aarch64-apple-ios-sim", false, false, false, false),
    ] {
        let mut plan = own.ios_plan(development, ("rust-native", target, "inputs"), true);
        plan.appkit_host = target.ends_with("-darwin");
        plan.debug_info = debug_info;
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        for (flag, expected) in [
            ("-Cpasses=mergefunc", merge),
            ("-Cllvm-args=-mergefunc-use-aliases", merge),
            ("-Cllvm-args=-tail-merge-size=2", merge),
            ("-Cllvm-args=-enable-machine-outliner=always", outline),
            ("-Cllvm-args=-machine-outliner-reruns=2", outline),
        ] {
            let count = args
                .iter()
                .filter(|arg| arg.starts_with("build.rustflags="))
                .map(|arg| arg.matches(&format!("'{flag}'")).count())
                .sum::<usize>();
            assert_eq!(count, usize::from(expected), "{flag} in {args:?}");
        }
    }
}
