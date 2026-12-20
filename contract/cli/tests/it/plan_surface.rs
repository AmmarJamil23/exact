//! LLP 1101.003 D9: a plan says which medium it was compiled for, and each
//! host's decoder takes only its own: a terminal plan is refused by every
//! GUI host, a GUI plan by the terminal.

use exact_plan::{Plan, PlanError};

const SOURCE: &str =
    "type Note = {\n  text: string,\n}\ncomponent App:\n  view:\n    text \"Hello\"\n";

#[test]
fn every_compile_writes_its_surface_and_decoding_refuses_the_other() {
    let dir = std::env::temp_dir().join(format!("contract-plan-surface-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    std::fs::write(&path, SOURCE).unwrap();
    let gui = [
        contract::compile(SOURCE).unwrap(),
        contract::compile_path(&path).unwrap(),
    ];
    let terminal = [
        contract::compile_terminal(SOURCE).unwrap(),
        contract::compile_path_terminal(&path).unwrap(),
    ];
    let _ = std::fs::remove_dir_all(&dir);
    for plan in &gui {
        assert_eq!(plan.surface, "gui");
        let bytes = plan.encode();
        assert_eq!(Plan::decode(&bytes).unwrap().surface, "gui");
        assert_eq!(
            Plan::decode_terminal(&bytes).unwrap_err(),
            PlanError::WrongSurface {
                plan: "gui".into(),
                host: "terminal"
            }
        );
    }
    for plan in &terminal {
        assert_eq!(plan.surface, "terminal");
        let bytes = plan.encode();
        assert_eq!(Plan::decode_terminal(&bytes).unwrap().surface, "terminal");
        assert_eq!(
            Plan::decode(&bytes).unwrap_err(),
            PlanError::WrongSurface {
                plan: "terminal".into(),
                host: "gui"
            }
        );
        // The generators read a plan of either surface.
        assert!(contract::rust(plan, &Default::default())
            .unwrap()
            .contains("struct Note"));
        contract::typescript(plan).unwrap();
    }
}

/// `contract build --surface terminal`: a GUI source lowered for the
/// terminal, so the terminal host measures it (LLP 1121 stage 11 C), with
/// what a terminal entry refuses said as warnings; with no `--surface`, the
/// GUI plan.
#[test]
fn a_gui_source_builds_for_the_terminal_with_its_refusals_as_warnings() {
    let app = crate::diagnostics::App::new("surface");
    app.write(
        "app.contract",
        "component App\n  view\n    column width=120 padding=8\n      text \"Hello\"\n",
    );
    let built = app.run(&[
        "app.contract",
        "-o",
        "t.plan",
        "--surface",
        "terminal",
        "--json",
    ]);
    let said = crate::diagnostics::diagnostics(&built, 0);
    let refusals: Vec<&str> = (said.iter())
        .map(|d| d["id"].as_str().unwrap())
        .filter(|id| id.starts_with("terminal-"))
        .collect();
    assert_eq!(refusals, ["terminal-length", "terminal-length"], "{said:?}");
    assert!(said.iter().all(|d| d["severity"] == "warning"), "{said:?}");
    let bytes = std::fs::read(app.0.join("t.plan")).unwrap();
    assert_eq!(Plan::decode_terminal(&bytes).unwrap().surface, "terminal");

    let built = app.run(&["app.contract", "-o", "g.plan", "--errors-only"]);
    assert!(built.status.success(), "{built:?}");
    let bytes = std::fs::read(app.0.join("g.plan")).unwrap();
    assert_eq!(Plan::decode(&bytes).unwrap().surface, "gui");

    for refused in [
        &["app.contract", "-o", "x.plan", "--surface", "print"][..],
        &[
            "app.contract",
            "-o",
            "x.plan",
            "--surface",
            "terminal",
            "--entry",
            "w",
        ],
    ] {
        assert_eq!(app.run(refused).status.code(), Some(2), "{refused:?}");
    }
}

#[test]
fn terminal_admission_follows_arguments_and_ignores_discarded_fills() {
    let make = |size: &str| {
        format!("component App\n  view\n    Box(size=\"{size}\")\ncomponent Box\n  props\n    size: string\n  view\n    column width=size\n      text \"x\"\n")
    };
    let src = make("12px");
    assert_eq!(
        contract::compile_terminal(&src).unwrap_err().id,
        "terminal-length"
    );
    contract::compile_terminal(&make("4ch")).unwrap();
    let app = crate::diagnostics::App::new("terminal-props");
    let path = app.write("app.contract", &src);
    let errors = contract::compile_path_terminal(&path).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].id, "terminal-length");
    let built = app.run(&[
        "app.contract",
        "--surface",
        "terminal",
        "--json",
        "-o",
        "t.plan",
    ]);
    let shown = crate::diagnostics::diagnostics(&built, 0);
    assert!(
        shown
            .iter()
            .any(|d| d["id"] == "terminal-length" && d["severity"] == "warning"),
        "{shown:?}"
    );
    let dropped = "component App\n  view\n    Static()\n      column width=12\n        text \"unused\"\ncomponent Static\n  slot\n  view\n    text \"used\"\n";
    contract::compile_terminal(dropped).unwrap();
    let unused = "component App\n  view\n    text \"used\"\ncomponent Extra\n  view\n    text \"other\" width=12\n";
    assert_eq!(
        contract::compile_terminal(unused).unwrap_err().id,
        "terminal-length"
    );
}

#[test]
fn surface_only_errors_respect_the_normal_limit() {
    let app = crate::diagnostics::App::new("limit-surface");
    app.write(
        ".shells/surfaces.json",
        r#"{"playfield":[{"name":"level"}]}"#,
    );
    let mut src = "component App\n  view\n    column\n".to_owned();
    for n in 0..contract::MAX_DIAGNOSTICS + 9 {
        src.push_str(&format!("      canvas surface=playfield(item{n}=1)\n"));
    }
    let path = app.write("app.contract", &src);
    let errors = contract::compile_path_all(&path, false).err().unwrap();
    assert_eq!(errors.len(), contract::MAX_DIAGNOSTICS);
    let json = crate::diagnostics::diagnostics(&app.run(&["app.contract", "--json"]), 1);
    assert_eq!(json.len(), contract::MAX_DIAGNOSTICS);
    for (n, row) in json.iter().enumerate() {
        assert_eq!(row["id"], "analyze-surface-arguments");
        assert_eq!(row["line"], n + 4);
        assert_eq!(row["message"], errors[n].message);
    }
    let human = app.run(&["app.contract"]);
    let text = String::from_utf8(human.stderr).unwrap();
    assert_eq!(
        text.matches("[analyze-surface-arguments]").count(),
        contract::MAX_DIAGNOSTICS
    );
    app.write(
        "app.json",
        r#"{"app":{"id":"com.example.playfield","name":"Playfield"}}"#,
    );
    app.write(
        "with-data.contract",
        &src.replace("column", "column data-mode=\"active\""),
    );
    let with_data = crate::diagnostics::diagnostics(&app.run(&["with-data.contract", "--json"]), 1);
    assert_eq!(with_data[0]["id"], "bake-undeclared-data");
    assert_eq!(with_data.len(), 1 + contract::MAX_DIAGNOSTICS);
    for (error, plain) in with_data[1..].iter().zip(json) {
        assert_eq!(error["message"], plain["message"]);
    }
}

#[test]
fn shortcuts_and_tool_faces_belong_to_the_main_entry() {
    let app = crate::diagnostics::App::new("entry-launch-settings");
    app.write(
        "time.contract",
        "component Timepiece\n  view\n    text \"time\"\n",
    );
    let console = app.write("console.contract", SOURCE);
    let main = app.write("app.contract", SOURCE);
    for (section, error) in [
        (
            r#""shortcuts":[{"name":"Tasks","url":"/tasks"}]"#,
            "quick-actions-root",
        ),
        (
            r#""intents":{"tools":{"begin":{"title":"Begin","doors":["apple"]}}}"#,
            "intents-tool",
        ),
    ] {
        app.write("app.json", &format!(r#"{{"app":{{"id":"com.example.demo","name":"Demo"}},"watch":{{"source":"time.contract","component":"Timepiece"}},{section}}}"#));
        let entry = contract::Manifest::read(&app.0)
            .unwrap()
            .watch()
            .unwrap()
            .unwrap();
        assert_eq!(contract::compile_path(&main).unwrap_err().id, error);
        for plan in [
            contract::compile_path_terminal(&console),
            contract::compile_watch(&app.0, &entry),
        ] {
            assert_eq!(plan.unwrap().app_id, "com.example.demo");
        }
    }
}

#[test]
fn terminal_class_rows_respect_overrides_and_shorthand_units() {
    for (style, own, refused) in [
        ("width=\"18px\"", "", true),
        ("padding=\"1ch 6px\"", "", true),
        ("width=\"3ch\"", "", false),
        ("width=\"18px\"", " width=\"3ch\"", false),
    ] {
        let src = format!("style Box\n  {style}\ncomponent App\n  view\n    column class=Box{own}\n      text \"ok\"\n");
        let result = contract::compile_terminal(&src);
        assert_eq!(
            result.err().map(|e| e.id),
            refused.then(|| "terminal-length".to_owned()),
            "{src}"
        );
    }
}

#[test]
fn cell_calculations_are_checked_before_simplification() {
    for (text, refused) in [
        ("calc(2ch + 1lh)", false),
        ("min(2ch, 3ch) 1ch", false),
        ("clamp(1ch, 50%, max(1lh, 4ch))", false),
        ("calc(space.sm * 2)", false),
        ("calc(2ch + 8px - 8px)", true),
        ("calc(2ch + 1rem)", true),
    ] {
        let src =
            format!("component App\n  view\n    column padding=\"{text}\"\n      text \"Hi\"\n");
        let error = contract::compile_terminal(&src).err();
        assert_eq!(
            error.as_ref().map(|e| e.id.as_str()),
            refused.then_some("terminal-length"),
            "{text}: {error:?}"
        );
    }
}

#[test]
fn terminal_lengths_follow_design_aliases_and_all_overrides() {
    let app = crate::diagnostics::App::new("terminal-lengths");
    for (name, rows, refused) in [
        ("space.sm", "  space.sm = 13px", true),
        ("calc(space.sm * 2)", "  space.sm = 13px", true),
        ("pad", "  pad: length = space.sm", false),
        ("pad", "  pad = calc(space.sm * 2)", false),
        ("pad", "  pad = space.sm\n    when density=tight: 6px", true),
    ] {
        let path = app.write(
            "app.contract",
            &format!(
                "component App\n  view\n    column padding=\"{name}\"\n      text \"Hello\"\n"
            ),
        );
        app.write(
            "app.forma",
            &format!("forma app\n\naxes\n  density = loose | tight\n\ntheme\n{rows}\n"),
        );
        let errors = contract::compile_path_terminal(&path)
            .err()
            .unwrap_or_default();
        let ids: Vec<_> = errors.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            refused.then_some("terminal-length").as_slice(),
            "{rows}: {errors:?}"
        );
    }
}

#[test]
fn host_refusals_point_to_the_first_unsupported_feature_before_writing_a_plan() {
    let app = crate::diagnostics::App::new("section-reorder");
    let source = include_str!("../../../tests/fixtures/section-reorder.contract");
    let both = source.replace(
        "  view:",
        "  action count(e: MouseEvent):\n    moved = e.detail.toString()\n  view:",
    );
    let reorder = "lower-reorder-collection";
    let remove = "remove `reorderdrop`";
    for (input, flag, target, id, line, hint) in [
        (source, "--surface", "terminal", reorder, 8, remove),
        (source, "--target", "windows", reorder, 8, remove),
        (&both, "--target", "windows", reorder, 10, remove),
        (&both, "--target", "ios", "mouse-detail-target", 7, "Omit"),
    ] {
        app.write("app.contract", input);
        let built = app.run(&["app.contract", "-o", "app.plan", flag, target, "--json"]);
        let said = &crate::diagnostics::diagnostics(&built, 1)[0];
        assert_eq!(said["id"], id, "{said}");
        assert_eq!(said["line"], line);
        assert!(said["message"].as_str().unwrap().contains(hint));
        assert!(!app.0.join("app.plan").exists());
    }
}
