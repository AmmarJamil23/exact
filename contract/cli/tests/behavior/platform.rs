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
    assert_eq!(selected.resources.len(), 1);
    assert!(!plain.regions.is_empty());
    assert!(selected.regions.is_empty());
    let expected = trace(plain);
    assert_eq!(expected, trace(selected));
}

#[test]
fn platform_arm_and_slot_are_unique_per_target() {
    let path = Path::new("tests/fixtures/page-platform/app.contract");
    for &host in contract::MODULE_TARGETS {
        let PortCompiled::Ordinary(plan, map) =
            contract::compile_path_ported_for_target(path, host).unwrap()
        else {
            panic!()
        };
        assert!(map
            .component_costs()
            .iter()
            .any(|(name, uses, _)| name == "Counter" && *uses == 1));
        let presses = plan
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| {
                node.handlers
                    .iter()
                    .any(|id| plan.handler(id).event == exact_plan::EventKind::Press)
            })
            .map(|(i, _)| {
                let (_, (span, _)) = map.node(i).unwrap();
                span.line
            })
            .collect::<Vec<_>>();
        assert_eq!(presses, [30], "{host}");
        let lines = (0..plan.nodes.len())
            .filter_map(|i| map.node(i).map(|(_, (span, _))| span.line))
            .collect::<Vec<_>>();
        for (line, needed) in [(19, host == "web"), (22, host != "web"), (11, true)] {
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
    assert_eq!(selected.resources.len(), 1);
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
    assert_eq!(selected.resources.len(), 1);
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
fn platform_route_guard_is_unchanged() {
    for source in [
        GUARDED.to_string(),
        GUARDED.replace("when isWeb", "when page.platform == \"wbe\""),
    ] {
        let (plain, named) = plans(&source, "ios");
        assert!(plain.encode() == named.encode());
    }
}

#[test]
fn platform_only_selects_direct_comparisons_of_the_local_resource() {
    let source = r##"style Hot:
  color="#008800"
type Facts = { platform: string }
component App:
  resource info = exactPage() as shape Facts
  state page = Facts(platform="web")
  derive Hot = info.platform == "web"
  view:
    column:
      if page.platform == "web":
        text "User"
      if Hot:
        text "Binding"
      if !(info.platform == "web"):
        text "Negated"
      text (info.platform == "wbe" ? "One" : "Two") class=Hot
"##;
    let (plain, named) = plans(source, "ios");
    assert!(plain.encode() == named.encode());
    let (_, added) = plans(
        &format!("{source}      if \"ios\" != info.platform:\n        text \"Wrong\"\n"),
        "ios",
    );
    assert!(named.encode() == added.encode());
}

#[test]
fn platform_preserves_pending_route_dependencies() {
    let source = r#"type Page = { platform: string }
type Session = { signedIn: bool }
source getSession() -> Session:
  url "https://notes.example/session"
routes nav pending=Splash:
  home "/" Home
  private "/private" Private:
    when page.platform == "ios" || session.signedIn else redirect home
component App:
  resource page = exactPage() as shape Page
  resource session = getSession() as shape Session else empty()
  view:
    column:
      outlet
component Splash:
  view:
    text "Waiting"
component Home:
  view:
    text "Home"
component Private:
  view:
    text "Private"
"#;
    let (plain, named) = plans(source, "ios");
    assert!(plain.encode() == named.encode());
    let guarded = source.replace(
        "      outlet",
        "      outlet\n      if page.platform != \"ios\":\n        text \"Other\"",
    );
    let (_, selected) = plans(&guarded, "ios");
    assert!(plain.encode() == selected.encode());
}

#[test]
fn platform_literal_is_checked_in_source_text() {
    let source = include_str!("../fixtures/page-platform/app.contract");
    let error = contract::compile(&source.replace("\"web\"", "\"wbe\""))
        .err()
        .unwrap();
    assert_eq!(error.id, "type-page-platform");
    assert_eq!(error.span.line, 18);
}

#[test]
fn platform_keeps_the_callers_page_and_declared_type() {
    let source = r#"type Page = { platform: enum<"web", "ios"> }
component App:
  resource page = exactPage() as shape Page
  derive os = page.platform
  view:
    column:
      if page.platform != "web":
        text os
      text "Ready"
"#;
    let (_, selected) = plans(source, "web");
    let (hand, _) = plans(
        &source.replace("      if page.platform != \"web\":\n        text os\n", ""),
        "web",
    );
    assert_eq!(selected.resources.len(), 1);
    assert_eq!(selected.derives.len(), 1);
    assert!(hand.encode() == selected.encode());
    contract::check(&selected).unwrap();
}
