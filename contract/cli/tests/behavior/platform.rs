use crate::exact_runner::{DataError, DataSource, Event, Kernel, Runner};
use contract::PortCompiled;
use exact_plan::{Plan, Value};
use std::path::Path;

struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

fn trace(plan: Plan) -> Vec<String> {
    let mut app = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut frames = Vec::new();
    for n in 0..3 {
        let tree = app.kernel();
        let buttons = tree.find_by_test_id("SlotFill");
        assert_eq!(buttons.len(), 1);
        let frame = tree.export(None).unwrap();
        assert!(frame.contains(&format!("Clicks {n}")), "{frame}");
        frames.push(frame);
        if n < 2 {
            app.dispatch(buttons[0], Event::Press).unwrap();
        }
    }
    frames
}

#[test]
fn platform_selection_preserves_stateful_slot_and_press_trace() {
    let shell = include_str!("../fixtures/page-platform/app.contract");
    let target = std::env::consts::OS;
    let (plain, selected) = plans(shell, target);
    assert!(selected.resources.is_empty());
    let expected = trace(plain);
    assert_eq!(expected, trace(selected));
    for (input, call) in [("props", "Frame(web=isWeb)"), ("inject", "Frame()")] {
        let (start, frame) = shell.split_once("component Frame:\n  slot\n").unwrap();
        let (guard, arms) = frame.split_once("      column testId=").unwrap();
        let (bindings, _) = guard.split_once("  view:").unwrap();
        let parent = start
            .replace(
                "  action follow",
                &format!("{bindings}  provide:\n    web = isWeb\n  action follow"),
            )
            .replace("Frame()", call);
        let source=format!("{parent}component Frame:\n  slot\n  {input}:\n    web: bool\n  view:\n    if web:\n      column testId={arms}");
        let (plain, selected) = plans(&source, target);
        assert!(plain.encode() == selected.encode(), "{input}");
        assert_eq!(trace(plain), trace(selected));
    }
}

#[test]
fn platform_arm_and_slot_are_unique_per_target() {
    let path = Path::new("tests/fixtures/page-platform/app.contract");
    for &host in exact_plan::page::PLATFORMS {
        let PortCompiled::Ordinary(plan, map) =
            contract::compile_path_ported_for_target(path, host).unwrap()
        else {
            panic!()
        };
        let lines = (0..plan.nodes.len())
            .filter_map(|i| map.node(i).map(|(_, (span, _))| span.line))
            .collect::<Vec<_>>();
        for (line, needed) in [(21, host == "web"), (24, host != "web"), (11, true)] {
            assert_eq!(
                lines.iter().filter(|&&n| n == line).count(),
                usize::from(needed),
                "{host} {lines:?}"
            );
        }
    }
}

fn plans(source: &str, host: &str) -> (Plan, Plan) {
    let path = Path::new("tests/fixtures/page-platform/app.contract")
        .canonicalize()
        .unwrap();
    let mut session = contract::CompileSession::new();
    session.set_contract_overlay(&path, source.to_owned());
    let PortCompiled::Ordinary(a, _) = session.compile_path_ported(&path).unwrap() else {
        panic!()
    };
    let PortCompiled::Ordinary(b, _) = session.compile_path_ported_for_target(&path, host).unwrap()
    else {
        panic!()
    };
    (a, b)
}

#[test]
fn platform_keeps_unproven_plans_byte_identical() {
    for binding in [
        r#"state page = Page(platform="web")"#,
        "resource page = exactPage() when active as shape Page",
        "resource page = exactPage() as shape Page",
    ] {
        let condition = if binding.ends_with("() as shape Page") {
            "page.platform == name"
        } else {
            "page.platform == \"web\""
        };
        let (plain, web) = plans(
            &format!(
                r#"type Page = {{ platform: string }}
component App:
  state active = true
  state name = "ios"
  {binding}
  view:
    column:
      if {condition}:
        text "first"
      else:
        text "second"
"#
            ),
            "web",
        );
        assert!(plain.encode() == web.encode(), "{binding}");
    }
}

#[test]
fn platform_drops_dead_child_facts_and_keeps_live_fields() {
    let (_, web) = plans(
        r#"type Page = { platform: string, hasFocus: bool }
component App:
  resource page = exactPage() as shape Page
  view:
    column:
      if page.hasFocus && page.platform != "web":
        Hidden()
      else:
        text (page.platform == "web" ? (page.hasFocus ? "Focused" : "Blurred") : "Other")
component Hidden:
  resource facts = exactPage() as shape Page
  view:
    text facts.platform
"#,
        "web",
    );
    assert_eq!(web.resources.len(), 1);
    assert_eq!(web.str(web.resources[0].name), "page");
    assert!(web.encode().windows(7).any(|s| s == b"Focused"));
    assert!(!web.encode().windows(5).any(|s| s == b"Other"));
}

#[test]
fn platform_preserves_trapping_left_operand() {
    let source = r#"type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  state n = 1
  action change:
    n = 1.5
  view:
    column:
      button "Change" testId="change" press=change
      let ok = range(n).length > 0
      if ok || page.platform == "ios":
        text "live"
"#;
    for (op, target) in [("||", "ios"), ("&&", "android")] {
        let (plain, selected) = plans(&source.replace("||", op), target);
        let press = |plan| {
            let mut app = Runner::boot(
                plan,
                NoData,
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let button = app.kernel().find_by_test_id("change")[0];
            app.dispatch(button, Event::Press).err()
        };
        let trap = press(plain);
        assert!(
            trap.as_deref().is_some_and(|e| e.contains("RangeCount")),
            "{op}: {trap:?}"
        );
        assert_eq!(press(selected), trap, "{op}");
    }
}

#[test]
fn platform_discarded_fill_does_not_hoist_device_facts() {
    let source = r#"type Page = { platform: string }
component App:
  view:
    Frame():
      Details()
component Frame:
  slot
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform != "web":
        children
      else:
        text "Other"
type Facts = { frozen: bool }
component Details:
  resource info = exactPage() as shape Facts
  view:
    text (info.frozen ? "Cold" : "Warm")
"#;
    let (plain, selected) = plans(source, "web");
    assert_eq!(plain.resources.len(), 2);
    assert!(selected.resources.is_empty());
}

#[test]
fn platform_preserves_route_components() {
    let (_, selected) = plans(
        r#"routes nav:
  home "/" Home
type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  view:
    column:
      if page.platform == "web":
        text "web"
      outlet
component Home:
  view:
    text "Home"
"#,
        "ios",
    );
    assert!(selected.resources.is_empty());
    assert!(selected.encode().windows(4).any(|s| s == b"Home"));
}

const GUARDED: &str = r#"routes nav:
  home "/"
  private "/private":
    when isWeb else redirect home
type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  derive isWeb = page.platform == "web"
  view:
    column:
      text top(nav).name
"#;

#[test]
fn platform_resolves_root_bindings_in_route_guards() {
    let (_, selected) = plans(GUARDED, "ios");
    assert!(selected.resources.is_empty());
}

#[test]
fn platform_checks_route_guard_literals_without_a_target() {
    let typo = GUARDED
        .replace("when isWeb", "when page.platform == \"wbe\"")
        .replace("  derive isWeb = page.platform == \"web\"\n", "");
    let err = contract::compile(&typo).unwrap_err();
    assert_eq!(err.id, "type-page-platform");
}
