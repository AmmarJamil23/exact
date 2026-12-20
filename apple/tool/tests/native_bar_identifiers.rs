#![cfg(target_os = "macos")]

//! Native bar identifiers and search editors (LLP 1172.007 E7, LLP 1172.015 E9).

use exact_apple_tool::{
    build::{self, Options},
    run_swift_in, sdk_tool,
    simulator::{simctl_output, Simulator},
    strings,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

struct Mutation {
    file: &'static str,
    anchor: &'static str,
    /// The harness substitutes a command-line guard for each '$active'.
    replacement: &'static str,
    failure: &'static str,
}

struct Probe {
    name: &'static str,
    binaries: tempfile::TempDir,
    success: &'static str,
    failures: Vec<&'static str>,
    hosted_failures: Vec<&'static str>,
}

fn prepare(
    name: &'static str,
    sources: &[&Path],
    defines: &[&str],
    success: &'static str,
    mutations: &[Mutation],
    hosted: &[Mutation],
) -> Probe {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let sdk = sdk_tool(
        "xcrun",
        &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )
    .unwrap();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let compile = |files: &[&Path], output: &str| {
        let binary = dir.join(output);
        let mut args = strings(&[
            "swiftc",
            "-parse-as-library",
            "-whole-module-optimization",
            "-swift-version",
            "5",
            "-sdk",
            &sdk,
            "-target",
            &format!("{arch}-apple-ios17.0-simulator"),
            "-framework",
            "UIKit",
            "-framework",
            "Foundation",
        ]);
        for flag in defines {
            args.extend(strings(&["-D", flag]));
        }
        args.extend(files.iter().map(|file| file.to_str().unwrap().to_owned()));
        args.extend(strings(&["-o", binary.to_str().unwrap()]));
        run_swift_in(dir, &args, dir).unwrap();
    };
    compile(sources, name);
    // One binary serves all mutations. Its clean run checks that the guards are inert.
    assert!(!mutations.is_empty());
    let mut inputs = sources
        .iter()
        .map(|path| path.to_path_buf())
        .collect::<Vec<_>>();
    let spawned = mutations
        .iter()
        .enumerate()
        .map(|(i, m)| (i.to_string(), m));
    let foreground = hosted
        .iter()
        .enumerate()
        .map(|(i, m)| (format!("hosted-{i}"), m));
    for (case, mutation) in spawned.chain(foreground) {
        let Mutation {
            file,
            anchor,
            replacement,
            ..
        } = *mutation;
        let input = inputs.iter_mut().find(|path| path.ends_with(file)).unwrap();
        let text = fs::read_to_string(&*input).unwrap();
        assert_eq!(text.matches(anchor).count(), 1, "{file}: {anchor}");
        assert!(replacement.contains("$active"));
        let test = format!("(CommandLine.arguments.last == \"{case}\")");
        let changed = text.replace(anchor, &replacement.replace("$active", &test));
        *input = dir.join(file);
        fs::write(&*input, changed).unwrap();
    }
    let files = inputs.iter().map(PathBuf::as_path).collect::<Vec<_>>();
    compile(&files, "seeded");
    Probe {
        name,
        binaries: tmp,
        success,
        failures: mutations.iter().map(|m| m.failure).collect(),
        hosted_failures: hosted.iter().map(|m| m.failure).collect(),
    }
}

// A spawned process reports its exit status for the mutations, but only a
// foreground scene drives UIKit's animated transition to completion.
fn hosted_bar(device: &Simulator, program: &Path, case: &str) -> std::process::Output {
    let identifier = "org.exact.native-bars";
    let bundle = program.with_extension(format!("{case}.app"));
    fs::create_dir(&bundle).unwrap();
    let executable = bundle.join("Bars");
    fs::copy(program, &executable).unwrap();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Bars</string>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundleName</key><string>Bars</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>MinimumOSVersion</key><string>17.0</string>
<key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict>
<key>UIApplicationSupportsMultipleScenes</key><false/>
</dict></dict></plist>"#
    );
    fs::write(bundle.join("Info.plist"), plist).unwrap();
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &strings(&["--force", "--sign", "-", bundle.to_str().unwrap()]),
    )
    .unwrap();
    let install = simctl_output(
        &["install", &device.id, bundle.to_str().unwrap()],
        Duration::from_secs(60),
    )
    .unwrap();
    assert!(install.status.success(), "{install:?}");
    let output = simctl_output(
        &["launch", "--console", &device.id, identifier, case],
        Duration::from_secs(60),
    )
    .unwrap();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if line.starts_with("Tab transition sampled ") {
            eprintln!("{case} {line}");
        }
    }
    output
}

#[path = "support/automation.rs"]
mod automation;

fn exercise(probe: Probe) {
    automation::with_simulator(probe.name, |device| check_probe(device, probe));
}

fn check_probe(device: &Simulator, probe: Probe) {
    let Probe {
        name,
        binaries,
        success,
        failures,
        hosted_failures,
    } = probe;
    let clean = binaries.path().join(name);
    let seeded = binaries.path().join("seeded");
    let run = |path: &Path, case: &str, seconds| {
        simctl_output(
            &["spawn", &device.id, path.to_str().unwrap(), case],
            Duration::from_secs(seconds),
        )
        .unwrap()
    };
    let check = |output: std::process::Output, expected: &str| {
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .any(|line| line == expected),
            "{name}: {output:?}"
        );
    };
    // The first UIKit process may wait for services that start after SpringBoard.
    check(run(&clean, "clean", 120), success);
    check(run(&seeded, "clean", 30), success);
    if !hosted_failures.is_empty() {
        for program in [&clean, &seeded] {
            check(
                hosted_bar(device, program, "hosted"),
                "NATIVE_BAR_WINDOW_PASSED",
            );
        }
    }
    for (index, failure) in hosted_failures.into_iter().enumerate() {
        let case = format!("hosted-{index}");
        // launch --console reports simctl's status. The app reports its refusal on stderr.
        let output = hosted_bar(device, &seeded, &case);
        assert!(output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut errors = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("FAIL: "));
        assert_eq!(errors.next(), Some(failure), "{output:?}");
        assert_eq!(errors.next(), None, "{output:?}");
        eprintln!("{name} refused: {failure} ({case})");
    }
    for (index, failure) in failures.into_iter().enumerate() {
        let output = run(&seeded, &index.to_string(), 30);
        assert_eq!(output.status.code(), Some(2), "{name} {index}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let observed = stderr.lines().find_map(|line| line.strip_prefix("FAIL: "));
        assert_eq!(observed, Some(failure), "{name} {index}: {output:?}");
        eprintln!("{name} refused: {failure} ({index})");
    }
}

#[test]
fn failed_startup_and_assertions_keep_the_cleanup_error_and_retry_deletion() {
    automation::check_cleanup(|| {
        exercise(Probe {
            name: "cleanup",
            binaries: tempfile::tempdir().unwrap(),
            success: "clean",
            failures: Vec::new(),
            hosted_failures: Vec::new(),
        });
    });
}

#[test]
#[ignore = "runs the search editor on a reserved iOS simulator"]
fn search_font_survives_editor_changes_and_style_removal() {
    exercise(search_fonts());
}

fn search_fonts() -> Probe {
    let root = repo_root();
    let probe = root.join("apple/tool/tests/navigation/SearchFontProbe.swift");
    let source = root.join("apple/swift/SearchFont.swift");
    let mutations = [
        ("return true\n}", "return !$active\n}", "native default"),
        (
            "guard let editor = field as? UISearchTextField else { return false }",
            "guard let editor = field as? UISearchTextField else { return $active }",
            "ordinary field",
        ),
        ("$0.weight != 0", "($active ? $0.alignment : $0.weight) != 0", "alignment alone"),
        ("$0.family != 0", "(!$active && $0.family != 0)", "authored face"),
        ("if previous == nil {", "if $active || previous == nil {", "restore first"),
        ("editor.font = previous.font", "editor.font = $active ? nil : previous.font", "restore first"),
        (
            "editor.adjustsFontForContentSizeCategory = false",
            "if !$active { editor.adjustsFontForContentSizeCategory = false }",
            "restore current size",
        ),
        (
            "editor.adjustsFontForContentSizeCategory = previous.scales",
            "editor.adjustsFontForContentSizeCategory = $active || previous.scales",
            "restore replacement",
        ),
        (
            "objc_setAssociatedObject(editor, SearchFont.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)",
            "if !$active { objc_setAssociatedObject(editor, SearchFont.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC) }",
            "live change",
        ),
    ];
    prepare(
        "search_font",
        &[&source, &probe],
        &[],
        "Search fonts passed",
        &mutations.map(|(anchor, replacement, failure)| Mutation {
            file: "SearchFont.swift",
            anchor,
            replacement,
            failure,
        }),
        &[],
    )
}

#[test]
#[ignore = "runs native Back and tab identifiers on a reserved iOS simulator"]
fn native_back_and_tab_bar_identifiers_bind_rename_clear_with_w1_seeds() {
    let (native, shared) = bar_identifiers();
    automation::with_simulator(native.name, |device| {
        check_probe(device, native);
        check_probe(device, shared);
    });
}

fn bar_identifiers() -> (Probe, Probe) {
    let root = repo_root();
    let sources: &[&Path] = &[
        &root.join("apple/swift/Chrome.swift"),
        &root.join("apple/swift/TestIdentifiers.swift"),
        &root.join("apple/tabs/TabBarHost.swift"),
        &root.join("apple/tool/tests/navigation/BarIdentifiers.swift"),
    ];
    let success = "NATIVE_BAR_IDENTIFIERS_SIM_PASSED";
    // Native tabs ship with hints. Also exercise the shared-outlet fallback.
    let shared = prepare(
        "shared_bar_ids",
        sources,
        &["NAVIGATION", "NAV_CHROME", "TEST_IDENTIFIERS"],
        success,
        &[Mutation {
            file: "TabBarHost.swift",
            anchor: "guard #available(iOS 26.0, *), !UIAccessibility.isReduceMotionEnabled,",
            replacement:
                "guard #available(iOS 26.0, *), !$active, !UIAccessibility.isReduceMotionEnabled,",
            failure: "a glass tap must continue the native animation when motion is enabled",
        }],
        &[],
    );
    let native = prepare(
        "native_bar_ids",
        sources,
        &["NAVIGATION", "NAV_CHROME", "NATIVE_HINTS", "TEST_IDENTIFIERS"],
        success,
        &[
            Mutation {
                file: "Chrome.swift",
                anchor: "backButton.accessibilityIdentifier = back.testId",
                replacement: "if !$active { backButton.accessibilityIdentifier = back.testId }",
                failure: "native Back item must bind authored-back; got nil",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "controller.navigationItem.leftBarButtonItem === backButton,",
                replacement: "($active || controller.navigationItem.leftBarButtonItem === backButton),",
                failure: "a stale Back item must not pop the active route",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "if old.controller === controller, prior == next,",
                replacement: "if old.controller === controller, prior == next || ($active && prior.back?.testId != nil),",
                failure: "native Back item must live-rename to renamed-back; got Optional(\"authored-back\")",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "tab.accessibilityIdentifier = spec.identifier\n          vc.tabBarItem.accessibilityIdentifier",
                replacement: "if !$active { tab.accessibilityIdentifier = spec.identifier }\n          vc.tabBarItem.accessibilityIdentifier",
                failure: "UITab[0] must bind home-tab; got nil",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "if let session = sessionView {\n        rebuildTabController(on: session)",
                replacement: "if !$active, let session = sessionView {\n        rebuildTabController(on: session)",
                failure: "live tab testId update on iOS 18+ must rebuild UITabBarController before mounting",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "      adoptOne(nav)",
                replacement: "      if !$active || container === slotControllers[0] { adoptOne(nav) }",
                failure: "the committed tab must immediately own the navigation stack",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "      !UIAccessibility.isReduceMotionEnabled\n    {",
                replacement: "      UIAccessibility.isReduceMotionEnabled == $active\n    {",
                failure: "a visible tab change must respect the system motion preference",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "    return chrome\n",
                replacement: "    return $active ? [tbc.tabBar] : chrome\n",
                failure: "publish the tab controller's separate strip exactly once",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "if changed || nodesRemoved || !itemRoutes.isEmpty {",
                replacement: "if $active || changed || nodesRemoved || !itemRoutes.isEmpty {",
                failure: "a flag change must use the retained Back binding",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "if bound != nil && backAction != nil { backAction = nil }",
                replacement: "if !$active && bound != nil && backAction != nil { backAction = nil }",
                failure: "a second UIKit Back action must not synthesize a duplicate",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "route == back.routeNode",
                replacement: "($active ? route != nil : route == back.routeNode)",
                failure: "inactive Back retained the retagged controller",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "if !keep { ui.projectBackTestIdentifier(id, native: false) }",
                replacement: "if !$active && !keep { ui.projectBackTestIdentifier(id, native: false) }",
                failure: "root lost its former Back identifier",
            },
            Mutation {
                file: "Chrome.swift",
                anchor: "backButton.isEnabled = !back.disabled",
                replacement: "backButton.isEnabled = $active || !back.disabled",
                failure: "a disabled Back control must disable the bar item",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "guard let session = sessionView, let snapshot = session.snapshot,\n        let node = snapshot.node(currentItems[index].node),",
                replacement: "if $active { return true }\n      guard let session = sessionView, let snapshot = session.snapshot,\n        let node = snapshot.node(currentItems[index].node),",
                failure: "a lazy tab must wait for its stack",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "session.acknowledgement == nil,",
                replacement: "!$active, session.acknowledgement == nil,",
                failure: "a realized tab must select directly and send one press",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "session.switchPrimaryNavigation(outlet: outletNode, to: nav)",
                replacement: "if !$active { session.switchPrimaryNavigation(outlet: outletNode, to: nav) }",
                failure: "the first visit must install a separate tab stack",
            },
        ],
        &[
            Mutation {
                file: "TabBarHost.swift",
                anchor: "syncAccessory(accessoryId: bar.accessory, tbc: tbc, on: session)",
                replacement: r#"syncAccessory(accessoryId: bar.accessory, tbc: tbc, on: session)
    if $active, selectedTabIndex == 1, let nav = adoptedNav {
      tbc.transitionCoordinator?.animate(alongsideTransition: nil) { _ in
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0
        fade.toValue = 0
        fade.duration = 60
        nav.view.layer.add(fade, forKey: "hidden-stack")
      }
    }"#,
                failure: "the navigation stack must be visible when the tab transition finishes",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "syncHidden(tbc: tbc, isHidden: bar.hidden != 0)",
                replacement: r#"syncHidden(tbc: tbc, isHidden: bar.hidden != 0)
    if $active, let transition = tbc.transitionCoordinator, transition.isAnimated {
      let curtain = UIView(frame: tbc.view.bounds)
      curtain.backgroundColor = .black
      tbc.view.addSubview(curtain)
      transition.animate(alongsideTransition: nil, completion: { _ in curtain.removeFromSuperview() })
    }"#,
                failure: "a tab change must keep page content visible throughout the transition",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "transition.animate(alongsideTransition: nil)",
                replacement: r#"if $active {
        transition.animate(alongsideTransition: nil) { _ in destination.view.isHidden = true }
      }
      transition.animate(alongsideTransition: nil)"#,
                failure: "the transferred stack must be visible after the handoff",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "for child in container.children {",
                replacement: "for child in container.children where !$active {",
                failure: "the destination must own only the live stack before selection",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "preview.removeFromSuperview()",
                replacement: "if !$active { preview.removeFromSuperview() }",
                failure: "the outgoing tab must release the handoff preview",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "let preview = preview(of: source, in: source)",
                replacement: "!$active, let preview = preview(of: source, in: source)",
                failure: "the visible tab needs one preview during the handoff",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "self.selectTab(tbc: tbc, index: self.selectedTabIndex)",
                replacement: "self.selectTab(tbc: tbc, index: self.selectedTabIndex)\n          if $active { self.adoptedNav?.view.isHidden = true }",
                failure: "the restored stack must be visible after a refused press",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "!activeNavs.contains(where: { $0 === existing })",
                replacement: "(!$active || nav.parent === container), !activeNavs.contains(where: { $0 === existing })",
                failure: "the destination must own only the live stack before selection",
            },
            Mutation {
                file: "TabBarHost.swift",
                anchor: "self.pendingSelectionToken == token,",
                replacement: "!$active, self.pendingSelectionToken == token,",
                failure: "a refused press must restore the original tab and its content",
            },
        ],
    );
    (native, shared)
}

#[test]
fn native_bar_probes_and_mutations_compile_without_a_simulator() {
    search_fonts();
    bar_identifiers();
    link_menu();
}

#[test]
fn test_identifiers_fixture_compiles_for_ios_in_development_and_release() {
    let fixture = repo_root().join("apple/tool/tests/test_identifiers/app.contract");
    for development in [false, true] {
        build::compile_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "test-identifiers",
            &fixture,
        )
        .unwrap_or_else(|e| panic!("test-identifiers development={development}: {e}"));
    }
}

#[test]
#[ignore = "checks row previews and live submenu changes on a reserved iOS simulator"]
fn link_menu_tracks_the_opening_and_live_submenu() {
    exercise(link_menu());
}

fn link_menu() -> Probe {
    let dir = tempfile::tempdir().unwrap();
    let fixture = dir.path().join("LinkFixture.swift");
    fs::write(
        &fixture,
        r#"
import UIKit

enum SceneTable { case invocation, authored, dialogpart, contextmenu, site, paint }
enum SceneRole { case none, list }
struct ExactSceneSite { var grouped_edges: UInt32 }
struct ExactScenePaint { var background_light: UInt32, background_dark: UInt32 }
enum SceneFlag { static let disabled: UInt32 = 1, authoredInert: UInt32 = 2 }
enum SceneState { static let displayNone: UInt32 = 1, checked: UInt32 = 2 }
enum Event { case activate, contextmenu }
struct ExactSceneAuthored { var state: UInt32 }
struct ExactSceneInvocation {
  let target: UInt32
  let command: UInt32 = 6
}
struct ExactSceneContextMenu { var target: UInt32 }
struct ExactSceneDialogPart { var owner: UInt32, part: UInt32 = 4, style: UInt32 = 0 }
struct ExactSceneNode { var node: UInt32, generation: UInt32 = 1, flags: UInt32 = 0 }
struct ExactSceneEntry { var visit: UInt64 }

final class Snapshot {
  var header = (session: 1, generation: 1, revision: 1)
  var submenu: UInt32? = 4
  var binding: UInt32 = 2
  var covered = false
  var menuInert = false
  var generation: UInt32 = 1
  var menuParent: Int64 = 1
  var groupParent: Int64 = 2
  // The link, row, card, section and list are distinct scene nodes.
  var parents: [UInt32: Int64] = [10: 11, 11: 12, 12: 13, 13: 14, 14: -1]
  var destination = "/lake"
  var enabled = true
  var checked = false
  func hrefValue(_ id: UInt32) -> String { destination }
  func node(_ id: UInt32) -> ExactSceneNode? {
    let flags: UInt32 = id == 2 && menuInert ? SceneFlag.authoredInert : 0
    return ExactSceneNode(node: id, generation: id == 3 ? generation : 1,
      flags: id == 3 && !enabled ? SceneFlag.disabled : flags)
  }
  func children(_ id: UInt32) -> [UInt32] { id == 2 ? [3, 4] : [5] }
  func role(_ id: UInt32) -> SceneRole { id == 14 ? .list : .none }
  func parent(_ id: UInt32) -> Int64 {
    if let parent = parents[id] { return parent }
    if id == 2 { return menuParent }
    if id == 4 { return groupParent }
    return id == 5 ? 4 : 2
  }
  func name(_ id: UInt32) -> String { id == 3 ? "Collections" : "Trip" }
  func inert(_ id: UInt32) -> Bool { covered }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    !inert(id) && node(id)?.generation == generation
  }
  func nativeTarget(_ id: UInt32) -> UInt32? { id }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .invocation:
      if id == 7 { return ExactSceneInvocation(target: binding) as? T }
      if id == 3, let submenu { return ExactSceneInvocation(target: submenu) as? T }
      return nil
    case .contextmenu: return ExactSceneContextMenu(target: 2) as? T
    case .site: return parents[id] == 12 ? ExactSceneSite(grouped_edges: 3) as? T : nil
    case .paint:
      guard id == 11 else { return nil }
      return ExactScenePaint(background_light: 0xff0000ff, background_dark: 0x0000ffff) as? T
    case .dialogpart: return id == 4 ? nil : ExactSceneDialogPart(owner: id == 3 ? 2 : 4) as? T
    case .authored: return ExactSceneAuthored(state: id == 5 && checked ? 2 : 0) as? T
    }
  }
}
@MainActor
final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var acknowledgement: Int?
  var presses: [UInt32] = []
  func nativeInput(_ id: UInt32, _ event: Event) { presses.append(id) }
  var aims: [UInt32] = []
  func postNativeInput(_ id: UInt32, _ event: Event) -> Bool {
    aims.append(id)
    return true
  }
  var posted: [(Bool) -> Void] = []
  var postedRuns = 1
  func runPosted(shown: Bool, immediately: Bool = false, completion: @escaping (Bool) -> Void) {
    if immediately { completion(true) } else { posted.append(completion) }
  }
  let item = UIBarButtonItem()
  let nav = UINavigationController()
  let controllers: [UInt64: UIViewController] = [10: UIViewController(), 20: UIViewController()]
  var entries: [ExactSceneEntry] = []
  func popStack(_ nav: UINavigationController) -> (UInt32, [ExactSceneEntry])? {
    nav === self.nav ? (1, entries) : nil
  }
  func sharingBarItem(_ id: UInt32, in window: UIWindow) -> (UIViewController, UIBarButtonItem)? {
    guard let home = controllers[10], nav.topViewController === home else { return nil }
    return (home, item)
  }
}

@MainActor func menuSymbol(_ host: SessionView, _ scene: Snapshot, _ id: UInt32) -> UIImage? { nil }

@main enum Test {
  @MainActor static func checkBarReturn(_ host: SessionView, _ scene: Snapshot) {
    host.nav.setViewControllers([host.controllers[10]!, host.controllers[20]!], animated: false)
    host.nav.popViewController(animated: false)
    let home = ExactSceneEntry(visit: 10)
    let detail = ExactSceneEntry(visit: 20)
    func barChoice() -> UIAction {
      let first = barMenuElements(host, 7, host.item).first!
      return ((first as? UIMenu)?.children.first ?? first) as! UIAction
    }
    func choose(_ action: UIAction) {
      UIButton(primaryAction: action).sendActions(for: .primaryActionTriggered)
    }
    func returningChoice() -> UIAction {
      host.entries = [home, detail]
      scene.covered = true
      let action = barChoice()
      precondition(!action.attributes.contains(.disabled), "first opening captured the departing page")
      return action
    }
    func finishPop() {
      host.entries = [home]
      scene.covered = false
      BarPop.settle(host, true)
    }
    scene.submenu = nil
    scene.covered = true
    host.entries = [home, detail, ExactSceneEntry(visit: 30)]
    precondition(barChoice().attributes.contains(.disabled), "only the previous visit can return")
    host.entries = [home, detail]
    scene.enabled = false
    precondition(barChoice().attributes.contains(.disabled), "explicitly disabled choice")
    scene.enabled = true
    scene.menuInert = true
    precondition(barChoice().attributes.contains(.disabled), "authored inert menu")
    scene.menuInert = false
    choose(returningChoice())
    BarPop.settle(host, true)
    precondition(host.presses.isEmpty, "pressed through the cover")
    finishPop()
    BarPop.settle(host, true)
    precondition(host.presses == [3], "expected one activation on return")
    host.presses = []
    let late = returningChoice()
    finishPop()
    choose(late)
    precondition(host.presses == [3], "the first menu should stay usable after Back")
    host.presses = []
    let duringApply = returningChoice()
    host.entries = [home]
    scene.covered = false
    host.acknowledgement = 1
    choose(duringApply)
    precondition(host.presses.isEmpty, "delivered before acknowledgement")
    host.acknowledgement = nil
    BarPop.settle(host, true)
    precondition(host.presses == [3])
    host.presses = []
    func rejected(_ change: () -> Void) {
      choose(returningChoice())
      change()
      finishPop()
      precondition(host.presses.isEmpty, "stale or refused pop delivered a selection")
    }
    rejected { scene.enabled = false }
    scene.enabled = true
    rejected { scene.generation += 1 }
    rejected { scene.binding = 8 }
    scene.binding = 2
    rejected { scene.header.generation += 1 }
    rejected { host.item.isEnabled = false }
    host.item.isEnabled = true
    rejected { BarPop.settle(host, false) }
    rejected {
      host.entries = [home, ExactSceneEntry(visit: 30)]
      BarPop.settle(host, true)
    }
    scene.submenu = 4
    scene.groupParent = 1
    choose(returningChoice())
    finishPop()
    precondition(host.presses == [5], "the submenu lost its early selection")
    host.presses = []
  }

  static func check(_ condition: Bool, _ reason: String) {
    if !condition {
      fputs("FAIL: \(reason)\n", stderr)
      exit(2)
    }
  }

  // UIKit hides the source and draws the lift at depth zero in the target.
  // Check a pixel there, with an opaque card painted above the scene root.
  @MainActor static func visible(_ target: UIPreviewTarget, from host: UIView, at p: CGPoint) -> Bool {
    let probe = CALayer()
    probe.bounds.size = CGSize(width: 8, height: 8)
    probe.position = target.center
    probe.backgroundColor = UIColor.green.cgColor
    target.container.layer.addSublayer(probe)
    defer { probe.removeFromSuperlayer() }
    var rgba = [UInt8](repeating: 0, count: 4)
    rgba.withUnsafeMutableBytes { bytes in
      let pixel = CGContext(data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8,
        bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue)!
      pixel.translateBy(x: -p.x, y: -p.y)
      host.layer.render(in: pixel)
    }
    return rgba == [0, 255, 0, 255]
  }

  @MainActor static func checkRowPreview(_ window: UIWindow) {
    let host = SessionView(frame: window.bounds)
    let scene = Snapshot()
    host.snapshot = scene
    window.addSubview(host)
    defer { host.removeFromSuperview() }
    let card = UIView(frame: CGRect(x: 20, y: 80, width: 300, height: 180))
    let row = UIView(frame: CGRect(x: 0, y: 60, width: 300, height: 60))
    let control = UIButton(frame: CGRect(x: 44, y: 0, width: 256, height: 60))
    host.addSubview(card)
    card.backgroundColor = .red
    card.addSubview(row)
    row.addSubview(UIButton(frame: CGRect(x: 0, y: 0, width: 44, height: 60)))
    row.addSubview(control)
    host.views = [10: control, 11: row, 12: card]
    bindLinkMenu(host, control, scene.node(10))
    let link = control.interactions.compactMap { $0 as? LinkMenu }.first!
    let configuration = host.contextMenuInteraction(link, configurationForMenuAtLocation: .zero)!
    let delegate: UIContextMenuInteractionDelegate = host
    func highlight() -> UITargetedPreview? {
      delegate.contextMenuInteraction?(link, configuration: configuration,
        highlightPreviewForItemWithIdentifier: configuration.identifier)
    }
    func dismiss() -> UITargetedPreview? {
      delegate.contextMenuInteraction?(link, configuration: configuration,
        dismissalPreviewForItemWithIdentifier: configuration.identifier)
    }
    // Model a separate paint layer by leaving the view clear.
    host.overrideUserInterfaceStyle = .light
    row.overrideUserInterfaceStyle = .dark
    row.updateTraitsIfNeeded()
    let lift = highlight()
    check(lift?.view === row, "the link lifted without its neighbouring button")
    let target = lift!.target
    let point = CGPoint(x: 170, y: 170)
    check(target.container.isDescendant(of: host) && target.container.convert(target.center, to: host) == point,
          "the row did not lift in its controller")
    for rank: CGFloat in [1, 2 * CGFloat(Int32.max - 2)] {
      card.layer.zPosition = rank
      check(visible(target, from: host, at: point), "the page covered the lifting row")
    }
    check(host.hitTest(point, with: nil) === control, "the preview target swallowed a tap on the link")
    check(lift?.parameters.backgroundColor == UIColor(red: 0, green: 0, blue: 1, alpha: 1),
          "the lift lost the row's dark fill")
    row.overrideUserInterfaceStyle = .light
    row.updateTraitsIfNeeded()
    card.frame.origin.y += 20
    let drop = dismiss()
    check(drop?.view === row && drop?.target.container === target.container &&
          target.container.convert(drop!.target.center, to: host) == CGPoint(x: 170, y: 190), "dismissal missed the moved row")
    check(drop?.parameters.backgroundColor == UIColor(red: 1, green: 0, blue: 0, alpha: 1),
          "dismissal lost the row's light fill")
    // Like a single card, the whole row must keep its controller-relative axes.
    card.transform = CGAffineTransform(scaleX: 0.75, y: 0.75)
    let scaled = dismiss()
    check(scaled?.target.transform == card.transform &&
          scaled?.target.center == card.convert(row.center, to: target.container), "the row lost its scale")
    card.transform = .identity
    // Moving the preview outside the card removes its clip. Use the same
    // mask at each row position, including when the card has only one row.
    let mask = CAShapeLayer()
    card.layer.mask = mask
    func corners(_ y: CGFloat, _ height: CGFloat, top: Bool, bottom: Bool) {
      card.frame.size.height = height
      row.frame.origin.y = y
      mask.frame = card.bounds
      mask.path = CGPath(roundedRect: card.bounds, cornerWidth: 24, cornerHeight: 24, transform: nil)
      for preview in [highlight(), dismiss()] {
        guard let path = preview?.parameters.visiblePath else {
          check(false, "the preview lost the card mask")
          return
        }
        check(row.bounds.insetBy(dx: -0.01, dy: -0.01).contains(path.bounds),
              "the preview included another row")
        for x: CGFloat in [2, 298] {
          check(path.contains(CGPoint(x: x, y: 2)) != top, "wrong top corners")
          check(path.contains(CGPoint(x: x, y: 58)) != bottom, "wrong bottom corners")
        }
      }
    }
    // A fill painted on the view already travels with it.
    row.layer.backgroundColor = UIColor.red.cgColor
    check(highlight()?.parameters.backgroundColor == .clear &&
          dismiss()?.parameters.backgroundColor == .clear, "the preview painted the row twice")
    corners(0, 180, top: true, bottom: false)
    corners(60, 180, top: false, bottom: false)
    corners(120, 180, top: false, bottom: true)
    corners(0, 60, top: true, bottom: true)
    // The entire scaled row now fits inside the rounded card.
    row.transform = CGAffineTransform(scaleX: 0.75, y: 0.75)
    for preview in [highlight(), dismiss()] {
      let path = preview?.parameters.visiblePath
      check(path?.contains(CGPoint(x: 298, y: 58)) == true,
            "the card mask clipped a scaled row")
    }
    row.transform = .identity
    card.layer.mask = nil
    control.isHidden = true
    check(highlight() == nil && dismiss() == nil, "a hidden link lifted a visible row")
    control.isHidden = false
    scene.destination = "/city"
    check(dismiss() == nil, "a recycled link returned to a different destination")
    scene.destination = "/lake"
    scene.parents[11] = 14
    check(highlight()?.view === row, "a direct list row lost its preview")
    scene.parents[11] = -1
    check(highlight()?.view === control, "a link outside a list lifted its parent")
    scene.parents[11] = 12
    host.views[10] = nil
    check(dismiss() == nil, "a retired link lifted a row")
    host.views[10] = control
    card.addSubview(control)
    check(dismiss()?.view === control, "a reparented link lifted its former row")
    host.views[11] = nil
    check(highlight()?.view === control, "a viewless row lifted the shared card")
    scene.parents[10] = 12
    check(highlight()?.view === control, "a link that fills a row lifted the shared card")
    _ = host.contextMenuInteraction(link, configurationForMenuAtLocation: .zero)
    check(dismiss() == nil, "a new opening accepted the old dismissal")
  }

  @MainActor static func main() {
    let window = UIWindow(frame: UIScreen.main.bounds)
    let host = SessionView(frame: window.bounds)
    let scene = Snapshot()
    host.snapshot = scene
    window.addSubview(host)
    checkBarReturn(host, scene)
    // Bar groups are sibling popovers. A stale selection must not cross visits.
    let groups = menuElements(host, scene, scene.node(2)!) { _ in true }
    check(groups.first is UIMenu, "a sibling popover must open a submenu")
    let group = groups.first as! UIMenu
    let choice = UIButton(primaryAction: group.children.first as! UIAction)
    scene.groupParent = 9
    choice.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "a moved submenu dispatched its old choice")
    scene.groupParent = 1
    scene.menuParent = 9
    choice.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "a moved menu dispatched its old choice")
    scene.menuParent = 1
    choice.sendActions(for: .primaryActionTriggered)
    check(host.presses == [5], "the live choice must dispatch once")
    host.presses = []
    scene.groupParent = 2
    func prepare(_ id: UInt32) -> LinkMenu.Provider {
      let control = UIButton(frame: host.bounds)
      host.views[id] = control
      host.addSubview(control)
      bindLinkMenu(host, control, scene.node(id))
      let link = control.interactions.compactMap { $0 as? LinkMenu }.first!
      return link.opening(host)!.provider
    }
    func open(_ id: UInt32) -> UIButton {
      var result: [UIMenuElement]?
      let prior = host.aims
      let provider = prepare(id)
      provider { result = $0 }
      check(host.aims == prior + [id] && host.posted.count == 1 && result == nil,
            "a live opening must post once and wait for delivery")
      host.posted.removeFirst()(true)
      let menu = result!.first as! UIMenu
      return UIButton(primaryAction: (menu.children.first as! UIAction))
    }
    func refused(_ provider: LinkMenu.Provider, _ reason: String) {
      var result: [UIMenuElement]?
      provider { result = $0 }
      check(result?.isEmpty == true && host.aims.isEmpty, reason)
    }
    host.postedRuns = 0
    let immediate = LinkMenu.menu(host, prepare(8))
    check(immediate?.children.first is UIMenu && host.posted.isEmpty && host.aims == [8],
          "a ready menu waited for another turn")
    host.aims = []
    host.postedRuns = 1
    let busy = LinkMenu.menu(host, prepare(8))
    check(busy?.children.first is UIDeferredMenuElement && host.aims.isEmpty && host.posted.isEmpty,
          "a menu overtook pending input")
    let replaced = prepare(8)
    scene.destination = "/city"
    refused(replaced, "a replaced destination posted context input")
    scene.destination = "/lake"
    let old = prepare(8)
    let fresh = prepare(9)
    refused(old, "an earlier opening posted context input")
    scene.header.session += 1
    refused(fresh, "a previous session posted context input")
    let strip = UIScrollView(frame: CGRect(x: 8, y: 50, width: 280, height: 140))
    strip.contentSize = CGSize(width: 600, height: 140)
    host.addSubview(strip)
    let card = UIButton(frame: CGRect(x: 120, y: 0, width: 196, height: 140))
    strip.addSubview(card)
    host.views[8] = card
    bindLinkMenu(host, card, scene.node(8))
    let link = card.interactions.compactMap { $0 as? LinkMenu }.first!
    let configuration = host.contextMenuInteraction(link, configurationForMenuAtLocation: .zero)!
    let delegate: UIContextMenuInteractionDelegate = host
    func highlight() -> UITargetedPreview? {
      delegate.contextMenuInteraction?(link, configuration: configuration,
        highlightPreviewForItemWithIdentifier: configuration.identifier)
    }
    strip.contentOffset.x = 100
    strip.transform = CGAffineTransform(scaleX: 0.75, y: 0.75)
    let lift = highlight()
    check(lift?.view === card && lift?.target.container.isDescendant(of: host) == true &&
          lift?.target.container.isDescendant(of: strip) == false,
          "the menu lift was clipped to the scrolling row")
    check(lift?.target.center == strip.convert(card.center, to: lift!.target.container)
          && lift?.target.transform == strip.transform, "the menu lift lost the live card position")
    check(lift?.parameters.backgroundColor == .clear && card.superview === strip && strip.clipsToBounds,
          "the menu lift changed the card background or row")
    scene.destination = "/city"
    check(highlight() == nil, "a recycled link supplied the new destination for an old highlight")
    scene.destination = "/lake"
    card.isEnabled = false
    check(highlight() == nil, "a disabled link still supplied a preview")
    card.isEnabled = true
    scene.header.revision += 1
    check(highlight()?.view === card, "an unrelated update suppressed the preview")
    let next = host.contextMenuInteraction(link, configurationForMenuAtLocation: .zero)!
    check(highlight() == nil, "an earlier opening still supplied a highlight")
    check(delegate.contextMenuInteraction?(link, configuration: next,
      highlightPreviewForItemWithIdentifier: next.identifier)?.view === card,
      "a repeated opening lost the preview")
    let pending = prepare(8)
    var sizes: [Int] = []
    pending { sizes.append($0.count) }
    check(host.aims == [8] && host.posted.count == 1 && sizes.isEmpty,
          "the first opening must wait for its posted input")
    _ = prepare(9)
    host.posted.removeFirst()(true)
    check(sizes == [0] && host.aims == [8] && host.posted.isEmpty,
          "a superseded opening must complete once with an empty menu")
    let first = open(1)
    scene.header.revision += 1
    first.sendActions(for: .primaryActionTriggered)
    check(host.presses == [5], "unrelated update suppressed selection")
    host.presses = []
    let second = open(6)
    first.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "earlier opening still dispatched")
    scene.enabled = false
    second.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "a disabled group still dispatched")
    scene.enabled = true
    scene.submenu = 7
    second.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "a retargeted submenu dispatched its old choice")
    scene.submenu = 4
    scene.destination = "/city"
    second.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "a changed destination dispatched its old choice")
    scene.destination = "/lake"
    scene.checked = true
    second.sendActions(for: .primaryActionTriggered)
    check(host.presses.isEmpty, "a changed checkmark dispatched its old choice")
    scene.checked = false
    second.sendActions(for: .primaryActionTriggered)
    check(host.presses == [5], "the live choice must dispatch once")
    checkRowPreview(window)
    print("Link menu passed")
  }
}
"#,
    )
    .unwrap();
    let swift = repo_root().join("apple/swift");
    prepare(
        "link_menu",
        &[
            &swift.join("BarMenu.swift"),
            &swift.join("LinkPreview.swift"),
            &swift.join("Control.swift"),
            &swift.join("LinkMenu.swift"),
            &fixture,
        ],
        &["FIELD"],
        "Link menu passed",
        &[
            Mutation {
                file: "LinkMenu.swift",
                anchor: "CGFloat(Float(UInt32.max).nextUp)",
                replacement: "($active ? 0 : CGFloat(Float(UInt32.max).nextUp))",
                failure: "the page covered the lifting row",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "container.isUserInteractionEnabled = false",
                replacement: "container.isUserInteractionEnabled = $active",
                failure: "the preview target swallowed a tap on the link",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "var local = row.transform.inverted()",
                replacement: "var local = $active ? CGAffineTransform.identity : row.transform.inverted()",
                failure: "the card mask clipped a scaled row",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "!view.isHidden,",
                replacement: "($active || !view.isHidden),",
                failure: "a hidden link lifted a visible row",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "view = row",
                replacement: "if !$active { view = row }",
                failure: "the link lifted without its neighbouring button",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "linkPreviewTarget(view,",
                replacement: "linkPreviewTarget($active ? link.view! : view,",
                failure: "the row did not lift in its controller",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "with: row.traitCollection",
                replacement: "with: $active ? self.traitCollection : row.traitCollection",
                failure: "the lift lost the row's dark fill",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "if row.layer.backgroundColor == nil",
                replacement: "if $active || row.layer.backgroundColor == nil",
                failure: "the preview painted the row twice",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "if grouped, let mask",
                replacement: "if !$active && grouped, let mask",
                failure: "the preview lost the card mask",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "UInt32(exactly: scene.parent(id)).map(scene.role) == .list",
                replacement: "($active || UInt32(exactly: scene.parent(id)).map(scene.role) == .list)",
                failure: "a link outside a list lifted its parent",
            },
            Mutation {
                file: "BarMenu.swift",
                anchor: "menuState(live) == state",
                replacement: "($active || menuState(live) == state)",
                failure: "a changed checkmark dispatched its old choice",
            },
            Mutation {
                file: "BarMenu.swift",
                anchor: "live.parent(inner.node) == groupOwner",
                replacement: "($active || live.parent(inner.node) == groupOwner)",
                failure: "a moved submenu dispatched its old choice",
            },
            Mutation {
                file: "BarMenu.swift",
                anchor: "live.parent(menu.node) == owner",
                replacement: "($active || live.parent(menu.node) == owner)",
                failure: "a moved menu dispatched its old choice",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "postedRuns == 0",
                replacement: "($active || postedRuns == 0)",
                failure: "a menu overtook pending input",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "immediately: host.canResolveMenuNow",
                replacement: "immediately: !$active && host.canResolveMenuNow",
                failure: "a ready menu waited for another turn",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "let parameters = UIPreviewParameters()",
                replacement: "if $active && link.id == 8 { return UITargetedPreview(view: view) }\n    let parameters = UIPreviewParameters()",
                failure: "the menu lift was clipped to the scrolling row",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "preview.matches(link, scene)",
                replacement: "($active || preview.matches(link, scene))",
                failure: "a recycled link supplied the new destination for an old highlight",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "control.isEnabled,",
                replacement: "($active || control.isEnabled),",
                failure: "a disabled link still supplied a preview",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "guard opening != nil,",
                replacement: "guard ($active || opening != nil),",
                failure: "an earlier opening posted context input",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "valid(applied) else {",
                replacement: "($active || valid(applied)) else {",
                failure: "a superseded opening must complete once with an empty menu",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "before.session == live.header.session",
                replacement: "($active || before.session == live.header.session)",
                failure: "a previous session posted context input",
            },
            Mutation {
                file: "LinkMenu.swift",
                anchor: "live.hrefValue(self.id) == destination",
                replacement: "($active || live.hrefValue(self.id) == destination)",
                failure: "a replaced destination posted context input",
            },
            Mutation {
                file: "BarMenu.swift",
                anchor: "valid(live) && current(live)",
                replacement: "valid(live) && ($active || current(live))",
                failure: "a disabled group still dispatched",
            },
            Mutation {
                file: "BarMenu.swift",
                anchor: "menuTarget(live, child) == inner.node",
                replacement: "($active || menuTarget(live, child) == inner.node)",
                failure: "a retargeted submenu dispatched its old choice",
            },
        ],
        &[],
    )
}
