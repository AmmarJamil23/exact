use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};
use std::{path::Path, sync::LazyLock};

static NAVIGATION: LazyLock<exact_plan::Plan> = LazyLock::new(|| {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-navigation/app.contract");
    contract::compile_path(&source).unwrap()
});

#[test]
fn bitmap_cache_links_only_for_scroll_or_shadow_plans() {
    for (body, expected) in [
        (r#"text "Plain""#, false),
        ("scroll height=80", true),
        (r#"column box-shadow="0 2px 6px black""#, true),
    ] {
        let plan = contract::compile(&format!("component App\n  view\n    {body}\n")).unwrap();
        let cfg = MacosAppConfig::defaults_for("bitmaps");
        let (_, links) = emit_links(&select_for_plan(&plan, &cfg, true));
        assert_eq!(
            links.contains("class MacImageClockCache"),
            expected,
            "{body}"
        );
    }
}

#[test]
fn authored_scroll_positions_select_the_writer_on_both_owners() {
    let positions = contract::compile(include_str!("mail/positions.contract")).unwrap();
    for worker in [true, false] {
        let mut options = MacosAppConfig::defaults_for("positions");
        options.worker_engine = worker;
        let selected = select_for_plan(&positions, &options, true);
        assert_eq!(selected.worker_engine, worker);
        assert!(selected.native_hints);
        let (_, links) = emit_links(&selected);
        assert!(links.contains("revision.scroll_positions"));
        assert!(links.contains("NSMapTable<SceneScrollView, Write>"));
    }
    for axis in ["scrollLeft", "scrollTop"] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=120 {axis}=0\n      text \"Row\"\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("zero"), true);
        assert!(selected.native_hints && selected.scroll_positions, "{axis}");
    }
}

#[cfg(target_os = "macos")]
fn vector_sources(full_text: bool) -> String {
    let borders = include_str!("../swift/Borders.swift");
    let text = include_str!("../swift/Text.swift");
    let zoom = include_str!("../swift/PageZoom.swift");
    [
        if full_text {
            borders
        } else {
            &borders[..borders.find("func macPaintMatches").unwrap()]
        },
        if full_text {
            text
        } else {
            &text[text.find("func macViewAppearance").unwrap()..]
        },
        &zoom[zoom.find("@MainActor func macRasterScale(").unwrap()..],
        include_str!("../swift/IdentifiedView.swift"),
        include_str!("../../../apple/vectors/swift/VectorRecord.swift"),
        include_str!("../swift/Vectors.swift"),
    ]
    .join("\n")
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_reuses_unchanged_row_drawing_at_both_scales() {
    let recycle = include_str!("../swift/RowRecycle.swift");
    let cache = &recycle[recycle.find("struct MacTextImageKey").unwrap()..];
    let plan = contract::compile(include_str!("mail/positions.contract")).unwrap();
    let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("rows"), true);
    assert!(selected.worker_engine);
    let (_, links) = emit_links(&selected);
    let base = &links[links.find("typealias MacTextBase =").unwrap()..];
    let source = [
        &vector_sources(true),
        include_str!("../swift/DeferredDisplays.swift"),
        include_str!("../swift/BitmapCache.swift"),
        cache,
        &base[..base.find("\n}").unwrap() + 2],
        exact_scene::EXGL_SWIFT,
        include_str!("../../../apple/selection/GlyphLayout.swift"),
        include_str!("../swift/GlyphText.swift"),
        include_str!("RowDrawing.swift"),
        include_str!("RowCacheIdle.swift"),
    ]
    .join("\n");
    let (header, _) = exact_apple_tool::build::scene_headers(false, true, true, true, false, true);
    run_swift(&source, Some(header));
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_idle_layer_memory_and_pixel_parity() {
    run_appkit(&[
        include_str!("../swift/ActualSize.swift"),
        include_str!("../swift/IdentifiedView.swift"),
        include_str!("../swift/Borders.swift"),
        include_str!("../swift/Controls.swift"),
        include_str!("../swift/Text.swift"),
        include_str!("../../../apple/vectors/swift/VectorRecord.swift"),
        include_str!("../swift/Vectors.swift"),
        exact_scene::EXGL_SWIFT,
        include_str!("../../../apple/selection/GlyphLayout.swift"),
        include_str!("../swift/GlyphText.swift"),
        include_str!("IdleLayerParity.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn grouped_card_lines_follow_visible_rows_and_author_edges() {
    run_appkit(&[
        include_str!("../swift/GroupedLines.swift"),
        include_str!("GroupedLines.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_navigation_scroll_keeps_native_range_and_indicator_clearance() {
    // On a logged-in Mac the native wheel implementation can start a
    // tracking loop that needs real input before it returns.
    let scroll = include_str!("../swift/Scroll.swift").replace(
        "final class SceneScrollView: NSScrollView",
        "final class SceneScrollView: RecordingScrollView",
    );
    let plan =
        contract::compile("component App\n  view\n    scroll height=120\n      text \"Row\"\n")
            .unwrap();
    let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("plain"), true);
    let (_, links) = emit_links(&selected);
    let stub = &links[links.find("struct MacDeferredWrites").unwrap()
        ..links.find("struct ScrollPositionWrites").unwrap()];
    run_appkit(&[
        &format!("enum Plain {{\n{stub}\n}}"),
        include_str!("../swift/PageZoom.swift"),
        include_str!("../swift/MacDeferredWrites.swift"),
        include_str!("../swift/Borders.swift").split_once("func macPaintMatches").unwrap().0,
        "enum MacBoxBorder { static func suppress(_ layer: CAShapeLayer) -> CAShapeLayer { layer } }",
        &scroll,
        include_str!("../swift/InspectorReader.swift"),
        include_str!("../swift/IdentifiedView.swift"),
        include_str!("../swift/ScrollReports.swift"),
        include_str!("../swift/StripReader.swift"),
        include_str!("../swift/DeferredDisplays.swift"),
        include_str!("../swift/SectionHeaders.swift"),
        include_str!("../swift/Reveal.swift"),
        include_str!("ScrollInsets.swift"),
        include_str!("SheetClearance.swift"),
        include_str!("ZoomScroll.swift"),
        include_str!("ListPlacementRows.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn spring_link_rechecks_the_window_hit_and_presented_destination() {
    run_appkit(&[
        include_str!("../swift/WindowHit.swift"),
        include_str!("../../../apple/swift/LinkOffer.swift"),
        include_str!("../swift/DragLinks.swift"),
        include_str!("../swift/SpringLinks.swift"),
        include_str!("SpringLinkProbe.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_frame_wakes_follow_the_active_display_link() {
    run_appkit(&[
        include_str!("../swift/Wake.swift"),
        include_str!("FrameWindow.swift"),
    ]);
}

#[cfg(target_os = "macos")]
fn run_appkit(parts: &[&str]) {
    run_swift(&parts.join("\n"), None);
}

#[cfg(target_os = "macos")]
fn run_swift(source: &str, header: Option<&str>) {
    use std::{fs, process::Command};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("main.swift"), source).unwrap();
    let mut compile = Command::new("xcrun");
    compile.current_dir(dir).args(["swiftc", "main.swift"]);
    if let Some(text) = header {
        fs::write(dir.join("Scene.h"), text).unwrap();
        compile.args(["-import-objc-header", "Scene.h"]);
    }
    assert!(compile.status().unwrap().success());
    assert!(Command::new(dir.join("main")).status().unwrap().success());
}

#[test]
fn adjusted_scroll_reads_link_only_for_scroll_readers() {
    let source = r#"
type Insets = { top: number, right: number, bottom: number, left: number }
type Adjustment = { adjustedContentInset: Insets }
type Box = { available: bool, scroll: Adjustment? }
component App
  resource box = exactGeometry("port") as shape Box
  view
    list id="port" virtualized=true width=200 height=100 estimated-item-height=40
      for i in [1,2,3] key=`row${i}`
        row height=40
          text (box.available ? "ready" : "waiting")
"#;
    for reads in [false, true] {
        let schema = if reads { ", scroll: Adjustment?" } else { "" };
        let plan = contract::compile(&source.replace(", scroll: Adjustment?", schema)).unwrap();
        for worker in [false, true] {
            let mut config = MacosAppConfig::defaults_for("Clip");
            config.worker_engine = worker;
            let selected = select_for_plan(&plan, &config, true);
            assert_eq!(selected.worker_engine, worker);
            assert_eq!(selected.scroll_geometry, reads);
            assert!(!selected.scroll_policy);
            assert!(!selected.viewport);
            let (header, swift) = emit_links(&selected);
            assert_eq!(swift.contains("final class MacScrollGeometry"), reads);
            assert_eq!(
                header.contains("exact_worker_next_scroll_geometry"),
                reads && worker
            );
        }
    }
}

#[test]
fn navigation_scroll_insets_link_only_for_native_viewport_sessions() {
    let cfg = MacosAppConfig::defaults_for("apple-navigation");
    let selected = select_for_plan(&NAVIGATION, &cfg, true);
    let (_, swift) = emit_links(&selected);
    assert!(!swift.contains(include_str!("../swift/PageZoom.swift")));
    assert!(swift.contains("exact_session_navigation_clearance("));
    assert!(swift.contains("row.scroll != 0"));
    assert!(selected.scroll_indicators);
    assert!(swift.contains("macScrollPath(hit).contains(where: macScrollIsLive)"));
    assert!(swift.contains("guard !path.contains(where: macScrollIsLive)"));
    let label = contract::compile("component App\n  view\n    text \"Plain\"\n").unwrap();
    let no_scroll = select_for_plan(&label, &cfg, true);
    assert!(!no_scroll.scroll);
    let links = emit_links(&no_scroll).1;
    assert!(links.contains("func appDefersRestingPointer(_ hit: NSView?) -> Bool { false }"));
    assert!(!links.contains("SceneScrollView"));
    let plain =
        contract::compile("component App\n  view\n    scroll height=120\n      text \"Plain\"\n")
            .unwrap();
    let simple = select_for_plan(&plain, &cfg, true);
    assert!(!simple.scroll_indicators);
    let links = emit_links(&simple).1;
    assert!(!links.contains("ExactSceneScrollPolicy"));
    assert!(!links.contains("ExactSceneScrollPosition"));
    assert!(!links.contains("NSMapTable<SceneScrollView, Write>"));
    let input = include_str!("../swift/Input.swift");
    assert!(input.contains("OutsideOfEventStream, resting: true)"));
    assert!(input.contains("if resting, appDefersRestingPointer(hit) { return }"));
    assert!(!input.contains("SceneScrollView"));
    let scroll = include_str!("../swift/Scroll.swift");
    assert!(!scroll.contains("NSMapTable<SceneScrollView"));
    assert!(!scroll.contains("var deferredWrite"));
    assert!(scroll.contains("var documentCredit: NSEdgeInsets { policyCredit ?? scrollerInsets }"));
    for attr in exact_schema::safe_area::SCROLL_PROPERTIES {
        let (key, value) = match attr {
            exact_schema::PropId::ScrollInsetAdjustment => ("inset-adjustment", "never"),
            exact_schema::PropId::ScrollIndicatorAdjustment => ("indicator-adjustment", "none"),
            exact_schema::PropId::ScrollVerticalIndicatorInsets => {
                ("vertical-indicator-insets", "4px")
            }
            exact_schema::PropId::ScrollHorizontalIndicatorInsets => {
                ("horizontal-indicator-insets", "1px")
            }
            _ => ("content-inset", "-1px 4px"),
        };
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=120 -exact-scroll-{key}=\"{value}\"\n      text \"Row\"\n"
        )).unwrap();
        let with_policy = select_for_plan(&plan, &cfg, true);
        let links = emit_links(&with_policy).1;
        assert!(
            with_policy.native_hints && links.contains("ExactSceneScrollPolicy"),
            "{key}"
        );
    }
    let mut origin = selected;
    origin.origin = true;
    assert!(emit_links(&origin)
        .1
        .contains("exact_origin_view_scroll_quiet(session, node, lo, hi)"));
    assert!(!emit_links(&origin)
        .1
        .contains("exact_session_navigation_clearance("));
}

#[test]
fn image_extension_links_data_only_for_inline_rasters() {
    let cfg = MacosAppConfig::defaults_for("apple-images");
    for (source, enabled) in [("symbol:star", false), ("data:image/png;base64,AA==", true)] {
        let plan = contract::compile(&format!(
            r#"component App:
  view:
    column:
      text "data:image/png;base64,AA=="
      image "{source}"
"#
        ))
        .unwrap();
        let (_, swift) = emit_links(&select_for_plan(&plan, &cfg, true));
        assert_eq!(swift.contains("Data(base64Encoded:"), enabled);
    }
}

#[test]
fn image_extension_links_only_for_authored_edges() {
    let cfg = MacosAppConfig::defaults_for("apple-images");
    let plain = contract::compile("component App\n  view\n    text \"Plain\"\n").unwrap();
    let (_, links) = emit_links(&select_for_plan(&plain, &cfg, true));
    assert!(!links.contains("enum ImagePixels"));
    for edges in ["", " -exact-safe-area-extend=\"top start\""] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    image \"symbol:star\"{edges}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &cfg, true);
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("enum ImagePixels"));
        assert_eq!(
            swift.contains("NSBackgroundExtensionView()"),
            !edges.is_empty()
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn image_extension_follows_the_local_title_bar_with_one_bitmap() {
    let mut source = exact_apple_tool::build::image_data_swift(true);
    source.push_str(concat!(
        include_str!("../../../apple/image-pipeline/ImagePixels.swift"),
        include_str!("../swift/ActualSize.swift"),
        include_str!("../swift/IdentifiedView.swift"),
        include_str!("../swift/Borders.swift"),
        include_str!("../swift/Images.swift"),
        include_str!("../../../apple/image-pipeline/ImageEdges.swift"),
        include_str!("ImageEdges.swift"),
        include_str!("images/AppImageFiles.swift"),
        include_str!("../../../apple/swift/ImageLoad.swift"),
        include_str!("../swift/ImageEvents.swift"),
        include_str!("ImageResults.swift"),
    ));
    run_swift(&source, Some(exact_scene_images::C_HEADER));
}

#[cfg(target_os = "macos")]
#[test]
fn image_events_links_typecheck_with_host_sources() {
    use std::{fs, process::Command};
    let config = MacosAppConfig::defaults_for("Images");
    let plan = contract::compile(
        r#"component App:
  state status = ""
  action loaded:
    status = "loaded"
  action failed(message: string):
    status = message
  view:
    column:
      image "assets/sample.png" load=loaded error=failed
      text status
"#,
    )
    .unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(selected.image_events.load && selected.image_events.error);
    let (links_h, links_swift) = emit_links(&selected);
    let (scene_h, scene_swift) = exact_apple_tool::build::scene_headers(
        selected.scene_admission,
        selected.archive_plan.catalogue.starts_with("rust-vectors"),
        selected.native_hints,
        selected.typography || selected.archive_plan.images,
        selected.archive_plan.images,
        selected.archive_plan.tier2,
    );
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path();
    fs::write(work.join("Scene.h"), scene_h).unwrap();
    fs::write(work.join("Scene.swift"), scene_swift).unwrap();
    fs::write(work.join("Links.h"), links_h).unwrap();
    fs::write(work.join("Links.swift"), links_swift).unwrap();
    let mut bridge = String::new();
    for (enabled, name) in [
        (
            selected.archive_plan.geometry_observers,
            "EXACT_GEOMETRY_OBSERVERS",
        ),
        (selected.native_hints, "NATIVE_HINTS"),
        (selected.scene_admission, "SCENE_ADMISSION"),
        (selected.archive_plan.images, "IMAGES"),
        (selected.vectors, "VECTORS"),
    ] {
        if enabled {
            bridge.push_str(&format!("#define {name} 1\n"));
        }
    }
    bridge.push_str("#include \"Session.h\"\n#include \"Clock.h\"\n#include \"Links.h\"\n");
    fs::write(work.join("Bridge.h"), bridge).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let host = manifest.join("swift");
    let mut compile = Command::new("xcrun");
    compile.args([
        "--sdk",
        "macosx",
        "swiftc",
        "-typecheck",
        "-parse-as-library",
        "-swift-version",
        "5",
        "-target",
        &exact_macos::select::swift_target_triple(&config.minimum_os),
    ]);
    if selected.captured.is_some_and(|c| c.shown) {
        compile.args(["-D", "CAPTURED_SHOWN"]);
    }
    compile
        .arg("-import-objc-header")
        .arg(work.join("Bridge.h"))
        .arg("-I")
        .arg(work)
        .arg("-I")
        .arg(manifest.join("../../apple/include"));
    for &source in exact_macos::build::HOST_SOURCES {
        compile.arg(host.join(source));
    }
    compile
        .arg(host.join("Images.swift"))
        .arg(work.join("Links.swift"))
        .arg(work.join("Scene.swift"));
    let output = compile.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn route_owner_retry_keeps_the_latest_sample_or_clear_for_the_live_generation() {
    run_appkit(&[
        include_str!("../swift/ActualSize.swift"),
        include_str!("../swift/PlainSheet.swift"),
        include_str!("../swift/RouteOwners.swift"),
        include_str!("RouteOwnerDelivery.swift"),
    ]);
}

#[cfg(target_os = "macos")]
#[test]
fn root_order_stops_at_mounted_views() {
    let applier = include_str!("../swift/Applier.swift");
    let start = applier
        .find("  private func orderedDirectChildren")
        .unwrap();
    let end = applier.find("  func refreshAllAppearances").unwrap();
    run_appkit(&[
        "import AppKit\nfinal class SessionView: NSView {\n  var views: [UInt32: NSView] = [:]",
        &applier[start..end],
        "}",
        include_str!("RootOrder.swift"),
    ]);
}

static TOOLBAR: LazyLock<String> = LazyLock::new(|| {
    let cfg = MacosAppConfig::defaults_for("apple-navigation");
    let mut selected = select_for_plan(&NAVIGATION, &cfg, true);
    selected.nav_chrome = true;
    selected.route_sheets = false;
    emit_links(&selected).1
});

#[test]
fn navigation_toolbar_filters_passive_items_before_mounting() {
    assert!(TOOLBAR.contains("guard let row = appToolbarChromeRow(snapshot, id)"));
    assert!(TOOLBAR.contains("($0.flags & (1 << 5)) == 0 ? $0 : nil"));
    assert!(TOOLBAR.contains("appToolbarChromeRow(snapshot, id) != nil"));
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_toolbar_chrome_skips_passive_readouts() {
    let links = &*TOOLBAR;
    let start = links.find("func appToolbarChromeRow(").unwrap();
    let end = links[start..]
        .find("func isAppToolbarChromeNode(")
        .and_then(|i| links[start + i..].find("}\n").map(|j| start + i + j + 2))
        .unwrap();
    let helper_fns = &links[start..end];
    let probe = format!(
        r#"import Foundation
enum SceneTable: UInt32 {{ case chromeitem = 1 }}
struct ExactSceneChromeItem {{ var flags: UInt32 }}
final class Snapshot {{
  var items: [UInt32: ExactSceneChromeItem] = [:]
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {{ items[id] as? T }}
}}
{helper_fns}
let snap = Snapshot()
snap.items[1] = ExactSceneChromeItem(flags: 1)
snap.items[2] = ExactSceneChromeItem(flags: 1 | (1 << 5))
snap.items[4] = ExactSceneChromeItem(flags: 1 | (1 << 1))
precondition(appToolbarChromeRow(snap, 1) != nil && isAppToolbarChromeNode(snap, 1), "interactive chrome item must pass")
precondition(appToolbarChromeRow(snap, 2) == nil && !isAppToolbarChromeNode(snap, 2), "passive readout must not pass shared filter")
precondition(appToolbarChromeRow(snap, 3) == nil && !isAppToolbarChromeNode(snap, 3), "missing row must return nil/false")
precondition(appToolbarChromeRow(snap, 4) != nil && isAppToolbarChromeNode(snap, 4), "disabled action remains a toolbar chrome node")
"#
    );
    run_appkit(&[&probe]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_bound_vector_shapes_update_layers_and_clear_invalid_paths() {
    let plan = contract::compile(include_str!("bound_vectors.contract")).unwrap();
    let cfg = MacosAppConfig::defaults_for("Icons");
    let selected = select_for_plan(&plan, &cfg, true);
    assert!(selected.vectors && selected.archive_plan.bound_path);
    let (_, links_swift) = emit_links(&selected);
    let vector_links_start = links_swift
        .find("func macVectorStore(")
        .expect("macVectorStore in Links.swift");
    let vector_links_end = links_swift
        .find("func addVectorTouched(")
        .expect("addVectorTouched in Links.swift");
    let vector_links = &links_swift[vector_links_start..vector_links_end];

    use exact_schema::NodeType;
    let site = |kind: NodeType| {
        plan.nodes
            .iter()
            .position(|n| n.node_type == kind as u8)
            .unwrap()
    };
    let inputs = format!(
        r#"let rootSite: UInt32 = {}
let pathSite: UInt32 = {}
let circleSite: UInt32 = {}
let catalogueData = Data({:?})
let wire1 = Data({:?}).base64EncodedString()
let wire2 = Data({:?}).base64EncodedString()
"#,
        site(NodeType::Svg),
        site(NodeType::SvgPath),
        site(NodeType::SvgCircle),
        exact_vector::bake_uikit(&plan).unwrap(),
        exact_vector::lower::path_wire("M0 0 L12 12").unwrap(),
        exact_vector::lower::path_wire("M2 4 L20 18").unwrap(),
    );
    let (scene_h, scene_swift) = exact_apple_tool::build::scene_headers(
        selected.scene_admission,
        selected.archive_plan.catalogue.starts_with("rust-vectors"),
        selected.native_hints,
        selected.typography || selected.archive_plan.images,
        selected.archive_plan.images,
        selected.archive_plan.tier2,
    );
    let source = [
        &vector_sources(false),
        scene_swift,
        vector_links,
        &inputs,
        include_str!("BoundVectors.swift"),
    ]
    .join("\n");
    run_swift(&source, Some(scene_h));
}

#[test]
fn named_scroll_uses_automatic_insets_without_a_viewport_declaration() {
    let source = r#"
routes nav
  home "/"
component App
  state rows = range(80)
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationBar="auto" TARGET
          list id="rows" virtualized=true width=200 height=100 estimated-item-height=40
            for i in rows key=i
              row height=40
                text `Row ${i}`
"#;
    for named in [false, true] {
        let attr = if named {
            r#"navigationScroll="rows""#
        } else {
            ""
        };
        let plan = contract::compile(&source.replace("TARGET", attr)).unwrap();
        for worker in [false, true] {
            let mut cfg = MacosAppConfig::defaults_for("Rows");
            cfg.worker_engine = worker;
            let selected = select_for_plan(&plan, &cfg, true);
            assert_eq!(selected.worker_engine, worker);
            assert!(!selected.viewport && !selected.native_chain);
            let (header, swift) = emit_links(&selected);
            assert_eq!(swift.contains("exact_session_navigation_clearance("), named);
            assert_eq!(
                header.contains("exact_worker_navigation_clearance("),
                worker && named
            );
        }
    }
}

#[test]
fn seeded_wire_decoders_refuse_truncation_and_bad_magic() {
    let [shadow, truncated, damaged, glyphs, short] = wire_samples();
    assert_eq!(
        exact_scene::shadow::decode_base64_wire(&shadow)
            .unwrap()
            .len(),
        2
    );
    assert!(exact_scene::shadow::decode_base64_wire(&truncated).is_err());
    assert!(exact_scene::shadow::decode_base64_wire(&damaged).is_err());
    assert_eq!(
        exact_scene::exgl::decode_base64(&glyphs)
            .unwrap()
            .source_text,
        "hello 한글 🚀"
    );
    assert!(exact_scene::exgl::decode_base64(&short).is_err());
}

fn wire_samples() -> [String; 5] {
    let shadow_layers = vec![
        exact_scene::shadow::ShadowLayer {
            inset: false,
            offset_x: 2.5,
            offset_y: -4.0,
            blur: 12.0,
            spread: 1.5,
            light_rgba: 0x1122_3380,
            dark_rgba: 0xAABB_CCFF,
        },
        exact_scene::shadow::ShadowLayer {
            inset: true,
            offset_x: 0.0,
            offset_y: 1.0,
            blur: 3.0,
            spread: 0.0,
            light_rgba: 0x0000_0040,
            dark_rgba: 0xFFFF_FF20,
        },
    ];
    let shadow_wire = exact_scene::shadow::encode_base64_wire(&shadow_layers).unwrap();
    let shadow_raw = exact_scene::shadow::encode_bytes(&shadow_layers).unwrap();
    let shadow_trunc = exact_scene::exgl::encode_base64(&shadow_raw[..shadow_raw.len() - 3]);
    let mut bad_magic = shadow_raw.clone();
    bad_magic[0] = b'X';
    let shadow_bad_magic = exact_scene::exgl::encode_base64(&bad_magic);

    let exgl_doc = exact_scene::exgl::ExglDocument {
        version: 3,
        rtl: false,
        source_text: "hello \u{d55c}\u{ae00} \u{1f680}".into(),
        lines: vec![exact_scene::exgl::ExglLine {
            origin_x: 1.5,
            origin_y: 2.0,
            baseline: 14.0,
            used: 48.0,
            height: 20.0,
            runs: vec![exact_scene::exgl::ExglRun {
                face_index: 2,
                size_bits: 14.0f32.to_bits(),
                color_rgba: 0x2233_44FF,
                decorations: exact_scene::exgl::DECO_UNDERLINE,
                glyphs: vec![exact_scene::exgl::ExglGlyph {
                    gid: 42,
                    x: 3.0,
                    y: 4.0,
                    advance: 9.5,
                    source_start: 0,
                    source_end: 5,
                }],
            }],
        }],
    };
    let exgl_raw = exact_scene::exgl::encode_v3(&exgl_doc);
    let exgl_wire = exact_scene::exgl::encode_base64(&exgl_raw);
    let exgl_trunc = exact_scene::exgl::encode_base64(&exgl_raw[..exgl_raw.len() - 4]);

    [
        shadow_wire,
        shadow_trunc,
        shadow_bad_magic,
        exgl_wire,
        exgl_trunc,
    ]
}

#[cfg(target_os = "macos")]
#[test]
fn take_wire_decoders_and_retire_pool_parity() {
    let [shadow_wire, shadow_trunc, shadow_bad_magic, exgl_wire, exgl_trunc] = wire_samples();
    let applier = include_str!("../swift/Applier.swift");
    let pool_start = applier.find("private struct MacRetirePool").unwrap();
    let pool_end = applier[pool_start..]
        .find("\nprotocol MacAccessibilityLeaf")
        .unwrap();
    let pool_src = &applier[pool_start..pool_start + pool_end];

    let harness = format!(
        r#"
import AppKit
import Foundation

class SceneBoxView: NSView {{}}
class AppSceneControl: NSView {{}}
class SceneTextView: NSView {{}}

{shadow_swift}
{exgl_swift}
{pool_src}

// 1. ShadowWire direct UnsafeRawBufferPointer decode parity + fail-closed checks.
let shadows = ShadowWire.decode("{shadow_wire}")!
precondition(shadows.count == 2)
precondition(!shadows[0].inset && shadows[0].offsetX == 2.5 && shadows[0].offsetY == -4.0)
precondition(shadows[0].blur == 12.0 && shadows[0].spread == 1.5)
precondition(shadows[0].lightRgba == 0x1122_3380 && shadows[0].darkRgba == 0xAABB_CCFF)
precondition(shadows[1].inset && shadows[1].blur == 3.0 && shadows[1].darkRgba == 0xFFFF_FF20)
precondition(ShadowWire.decode("{shadow_trunc}") == nil, "truncated shadow wire must fail closed")
precondition(ShadowWire.decode("{shadow_bad_magic}") == nil, "bad magic shadow wire must fail closed")
precondition(ShadowWire.decode("") == nil, "empty shadow wire must fail closed")

// 2. ExglWire direct loadUnaligned decode parity (including multibyte UTF-8) + fail-closed checks.
let doc = ExglWire.decodeWire("{exgl_wire}")!
precondition(doc.version == 3 && !doc.isRTL && doc.sourceText == "hello 한글 🚀")
precondition(doc.lines.count == 1 && doc.lines[0].runs.count == 1)
precondition(doc.lines[0].runs[0].faceIndex == 2 && doc.lines[0].runs[0].colorRgba == 0x2233_44FF)
precondition(doc.lines[0].runs[0].glyphs.count == 1 && doc.lines[0].runs[0].glyphs[0] == 42)
precondition(ExglWire.decodeWire("{exgl_trunc}") == nil, "truncated exgl wire must fail closed")

// Claim the last sibling through the fallback, then exhaust the same parent’s stack.
let siblings = (0..<32).map {{ _ in SceneTextView() }}
let parent = NSView()
private var siblingPool = MacRetirePool()
for sibling in siblings {{
  parent.addSubview(sibling)
  precondition(siblingPool.add(sibling))
}}
precondition(siblingPool.take(2, preferredParent: NSView()) === siblings.last)
for sibling in siblings.dropLast().reversed() {{
  precondition(siblingPool.take(2, preferredParent: parent) === sibling)
}}
precondition(siblingPool.take(2, preferredParent: parent) == nil)
siblingPool.detachUnclaimed {{ _, _ in preconditionFailure("detached a claimed sibling") }}

// 3. MacRetirePool same-parent reuse, leaf-only cross-parent cycle guard, and subtree-root detach.
let parentA = NSView()
let parentB = NSView()
let boxA1 = SceneBoxView()
let boxA2 = SceneBoxView()
let childInBoxA2 = SceneTextView()
let textA1 = SceneTextView()
let ctrlA1 = AppSceneControl()
boxA2.addSubview(childInBoxA2)
parentA.addSubview(boxA1)
parentA.addSubview(boxA2)
parentA.addSubview(textA1)
parentA.addSubview(ctrlA1)

private var pool = MacRetirePool()
// Add in reverse order so same-parent pop returns forward document order.
for v in [ctrlA1 as NSView, textA1, childInBoxA2, boxA2, boxA1] {{
  precondition(pool.add(v))
}}
precondition(!pool.add(NSView()), "non-exact NSView must not enter retire pool")
// Same-parent hit returns boxA1 first (document order).
precondition(pool.take(0, preferredParent: parentA) === boxA1)
// Cross-parent fallback for slot 0 must NOT return non-empty container boxA2 (cycle guard).
precondition(pool.take(0, preferredParent: parentB) == nil, "non-empty container must not reuse cross-parent")
// Cross-parent fallback for slot 2 DOES return leaf textA1.
let crossText = pool.take(2, preferredParent: parentB)
precondition(crossText === textA1 || crossText === childInBoxA2)
// Unclaimed detach: boxA2 (parent=parentA, not unclaimed) MUST unlink; childInBoxA2 (if unclaimed
// and parent=boxA2 which IS unclaimed) must NOT individually unlink.
var unlinked: [ObjectIdentifier] = []
var keptUnlinked: [ObjectIdentifier] = []
pool.detachUnclaimed {{ view, unlink in
  if unlink {{ unlinked.append(ObjectIdentifier(view)) }} else {{ keptUnlinked.append(ObjectIdentifier(view)) }}
}}
precondition(unlinked.contains(ObjectIdentifier(boxA2)), "unclaimed root boxA2 must unlink from surviving parentA")
precondition(unlinked.contains(ObjectIdentifier(ctrlA1)), "unclaimed ctrlA1 must unlink from surviving parentA")
if crossText === textA1 {{
  precondition(keptUnlinked.contains(ObjectIdentifier(childInBoxA2)), "unclaimed child of unclaimed parent skips redundant unlink")
}}
"#,
        shadow_swift = exact_scene::SHADOW_SWIFT,
        exgl_swift = exact_scene::EXGL_SWIFT,
    );
    run_appkit(&[&harness]);
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_single_line_text_9slice_shadow_and_clock_cache_parity() {
    let identified = include_str!("../swift/IdentifiedView.swift");
    let bitmap_cache = include_str!("../swift/BitmapCache.swift");
    let borders = include_str!("../swift/Borders.swift");
    let text = include_str!("../swift/Text.swift");
    let box_shadow = include_str!("../swift/BoxShadow.swift");
    let shadow_swift = exact_scene::SHADOW_SWIFT;
    let harness = format!(
        r#"
import AppKit
import CoreText
import Foundation
import QuartzCore

struct ExactSceneMetrics {{ var width: Float = 0; var height: Float = 0; var baseline: Float = 0 }}
struct ExactSceneMeasureStyle {{
  var size: Float = 13; var weight: UInt32 = 0; var slant: UInt32 = 0
  var numeric: UInt32 = 0; var family: UInt32 = 0; var spacing: Float = 0
}}
struct ExactSceneMeasureRun {{
  var text_offset: UInt32 = 0; var text_count: UInt32 = 0; var style = ExactSceneMeasureStyle()
}}
struct ExactSceneMeasureStrut {{ var size: Float = 13; var line_height: Float = 0; var line_height_set: UInt32 = 0 }}
struct ExactSceneMeasureParagraph {{ var strut = ExactSceneMeasureStrut(); var whitespace: UInt32 = 0; var clamp: UInt32 = 0 }}
struct ExactScenePaint {{
  var background_light: UInt32 = 0; var background_dark: UInt32 = 0
  var top: Float = 0; var right: Float = 0; var bottom: Float = 0; var left: Float = 0
  var top_light: UInt32 = 0; var right_light: UInt32 = 0; var bottom_light: UInt32 = 0; var left_light: UInt32 = 0
  var top_dark: UInt32 = 0; var right_dark: UInt32 = 0; var bottom_dark: UInt32 = 0; var left_dark: UInt32 = 0
  var top_left_x: Float = 0; var top_left_y: Float = 0; var top_right_x: Float = 0; var top_right_y: Float = 0
  var bottom_right_x: Float = 0; var bottom_right_y: Float = 0; var bottom_left_x: Float = 0; var bottom_left_y: Float = 0
}}
struct ExactSceneBoxShadow {{ var node: UInt32 = 0 }}
enum SceneTable: UInt32 {{ case paint = 2; case boxshadow = 15 }}
let macCoreOffMain = false
let macosHasScroll = false
let macosHasTypography = true
protocol MacAccessibilityLeaf: AnyObject {{ var axHidden: Bool {{ get set }} }}
func macRasterScale(_ view: NSView, _ backing: CGFloat) -> CGFloat {{ backing }}
@MainActor func deferMacScrollText(_ view: NSView) -> Bool {{ false }}
func macWhitespaceIsPre(_ w: UInt32) -> Bool {{ w == 2 || w == 3 }}
func macWhitespaceIsPreLine(_ w: UInt32) -> Bool {{ w == 4 }}
func macWhitespaceIsNowrap(_ w: UInt32) -> Bool {{ w == 1 }}
func macWhitespaceWraps(_ w: UInt32) -> Bool {{ w != 1 && w != 2 }}
func resolveMacCustomFont(_ h: AnyObject?, _ f: UInt32, _ s: CGFloat, _ w: UInt32, _ sl: UInt32, _ n: UInt32) -> NSFont? {{ nil }}
func macTextDecoration(_ d: UInt32) -> [NSAttributedString.Key: Any] {{ [:] }}
@MainActor func appRowImage(_ v: NSView, _ l: MacLabel, _ ink: CGColor, _ s: CGFloat, _ cs: CGColorSpace, _ draw: () -> CGImage?, centered: Bool = false) -> CGImage? {{ draw() }}
struct MacInlineRuns: Hashable {{
  var joined: String? {{ nil }}
  func attributed(_ style: NSMutableParagraphStyle, _ color: Any, _ dark: Bool) -> NSAttributedString? {{ nil }}
}}
struct MacInlineHits {{
  func link(in view: NSView, at point: NSPoint) -> NSView? {{ nil }}
}}
struct MacBackground {{
  mutating func reset() {{}}
  func painted(_ layer: CALayer) {{}}
}}
enum MacParagraph {{
  @MainActor static func reader(_ view: NSView) -> NSTextView? {{ nil }}
  @MainActor static func display(_ reader: NSTextView, _ text: NSAttributedString) {{}}
}}
{identified}
typealias MacTextBase = SceneBitmapView
extension SceneTextView {{ var acceptsWheel: Bool {{ false }} }}
class SceneControlView: SceneLayerNode {{
  func resetForRecycle(newId: UInt32) {{ nodeId = newId }}
}}
class SceneBoxView: SceneIdentifiedView {{
  var fillLayer: CALayer?
}}

final class Snapshot {{
  var paints: [UInt32: ExactScenePaint] = [:]
  var shadows: [UInt32: String] = [:]
  var raw: UnsafeMutableRawPointer {{ Unmanaged.passUnretained(self).toOpaque() }}
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {{
    switch table {{
    case .paint: return paints[id] as? T
    case .boxshadow: return shadows[id].map {{ _ in ExactSceneBoxShadow(node: id) }} as? T
    }}
  }}
  func sideText(_ id: UInt32, _ table: SceneTable) -> String {{ shadows[id] ?? "" }}
}}
@MainActor final class SessionView: NSView {{
  var isDarkAppearance = false
  override var isFlipped: Bool {{ true }}
}}

{bitmap_cache}
{borders}
{text}
{shadow_swift}
{box_shadow}

final class ScaledWindow: NSWindow {{
  var forcedScale: CGFloat = 2.0
  override var backingScaleFactor: CGFloat {{ forcedScale }}
}}

final class ReferenceDrawShadowView: NSView {{
  var color: CGColor
  var opacity: CGFloat
  var offset: CGSize
  var radius: CGFloat
  var rect: CGRect
  var corner: CGFloat
  init(frame: NSRect, color: CGColor, opacity: CGFloat, offset: CGSize, radius: CGFloat, rect: CGRect, corner: CGFloat) {{
    self.color = color; self.opacity = opacity; self.offset = offset; self.radius = radius; self.rect = rect; self.corner = corner
    super.init(frame: frame); wantsLayer = true; layer?.masksToBounds = false
  }}
  required init?(coder: NSCoder) {{ fatalError() }}
  override var isFlipped: Bool {{ true }}
  override func draw(_ dirtyRect: NSRect) {{
    guard let ctx = NSGraphicsContext.current?.cgContext else {{ return }}
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: offset.width, height: -offset.height), blur: radius * 2.0, color: color.copy(alpha: opacity) ?? color)
    let path = CGPath(roundedRect: rect, cornerWidth: corner, cornerHeight: corner, transform: nil)
    let clip = CGMutablePath(); clip.addRect(bounds); clip.addPath(path)
    ctx.addPath(clip); ctx.clip(using: .evenOdd)
    ctx.addPath(path); ctx.setFillColor(color); ctx.fillPath()
    ctx.restoreGState()
  }}
}}

@MainActor func capture(_ view: NSView) -> [UInt8] {{
  view.window?.layoutIfNeeded(); view.window?.displayIfNeeded(); CATransaction.flush()
  let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
  view.cacheDisplay(in: view.bounds, to: rep)
  return Array(UnsafeBufferPointer(start: rep.bitmapData!, count: rep.bytesPerRow * rep.pixelsHigh))
}}

@MainActor func referenceTextImage(_ view: SceneTextView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat) -> CGImage {{
  let style = NSMutableParagraphStyle()
  style.alignment = label.alignment
  if label.clips {{ style.lineBreakMode = .byClipping }}
  var attrs: [NSAttributedString.Key: Any] = [.font: label.font, .foregroundColor: ink, .paragraphStyle: style]
  if label.spacing != 0 {{ attrs[.kern] = CGFloat(label.spacing) }}
  let attr = NSAttributedString(string: label.text, attributes: attrs)
  let (lines, origins) = view.textLines(label, attr)
  let pw = max(1, Int(ceil(view.bounds.width * scale))), ph = max(1, Int(ceil(view.bounds.height * scale)))
  let ctx = CGContext(data: nil, width: pw, height: ph, bitsPerComponent: 8, bytesPerRow: 0, space: macWindowRGBSpace(view.window),
    bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
  ctx.scaleBy(x: scale, y: scale); ctx.textMatrix = .identity
  for i in 0..<origins.count {{
    ctx.textPosition = CGPoint(x: origins[i].x, y: view.bounds.height - origins[i].y)
    CTLineDraw(lines[i], ctx)
  }}
  return ctx.makeImage()!
}}

func imagesMatchWithTrailingZeroTrim(_ gotImg: CGImage, _ refImg: CGImage) -> Bool {{
  guard gotImg.height == refImg.height && gotImg.width <= refImg.width else {{ return false }}
  let got = [UInt8](gotImg.dataProvider!.data! as Data)
  let ref = [UInt8](refImg.dataProvider!.data! as Data)
  let active = gotImg.width * 4
  let full = refImg.width * 4
  for y in 0..<gotImg.height {{
    let g0 = y * gotImg.bytesPerRow
    let r0 = y * refImg.bytesPerRow
    if got[g0..<(g0 + active)] != ref[r0..<(r0 + active)] {{ return false }}
    if active < full && ref[(r0 + active)..<(r0 + full)].contains(where: {{ $0 != 0 }}) {{ return false }}
  }}
  return true
}}

@MainActor func runAll() {{
  _ = NSApplication.shared; NSApplication.shared.setActivationPolicy(.prohibited)

  // 1. Single-line CTLine fast path vs CTFramesetter reference: bit-exact RGBA parity.
  let badgePaint = ExactScenePaint(background_light: 0xE0F2_FEFF, background_dark: 0x0C4A_6EFF)
  for scale in [CGFloat(1.0), CGFloat(2.0)] {{
    let win = ScaledWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 80), styleMask: [.titled], backing: .buffered, defer: false)
    win.forcedScale = scale
    let host = SessionView(frame: NSRect(x: 0, y: 0, width: 320, height: 80))
    host.wantsLayer = true; win.contentView = host; win.orderBack(nil)
    let cases: [(String, NSFont, NSTextAlignment, Float, ExactScenePaint?, Bool)] = [
      ("Row #42: AppKit 120Hz", resolveMacFont(size: 13, weight: 600, slant: 0, numeric: 0), .left, 0, nil, false),
      ("Merged", resolveMacFont(size: 11, weight: 500, slant: 0, numeric: 0), .center, 0, badgePaint, false),
      ("14:22", resolveMacFont(size: 11, weight: 400, slant: 0, numeric: 1), .right, 0.4, nil, false),
      ("let x = snap(y)", resolveMacFont(size: 11.5, weight: 400, slant: 0, numeric: 0, family: 5), .natural, 0, nil, true),
      ("مرحبا بالعالم", resolveMacFont(size: 13, weight: 400, slant: 0, numeric: 0), .natural, 0, nil, false),
    ]
    for (str, font, align, spacing, paint, dark) in cases {{
      win.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
      let tv = SceneTextView(frame: NSRect(x: 0, y: 0, width: 220, height: 24))
      host.addSubview(tv)
      tv.configure(text: str, font: font, lightInk: 0x0F17_2AFF, darkInk: 0xF8FA_FCFF, hasInk: true,
        alignment: align, decoration: 0, spacing: spacing, lineHeight: nil, clamp: 1, ellipsis: false,
        whitespace: 0, paint: paint)
      win.layoutIfNeeded(); win.displayIfNeeded(); CATransaction.flush()
      let gotImg = tv.layer!.contents as! CGImage
      let ink = packedNSColor(dark ? 0xF8FA_FCFF : 0x0F17_2AFF).cgColor
      let refImg = referenceTextImage(tv, tv.label!, ink, scale)
      precondition(
        imagesMatchWithTrailingZeroTrim(gotImg, refImg),
        "singleLineFit pixel mismatch for \(str) scale=\(scale) dark=\(dark)")
      tv.removeFromSuperview()
    }}
  }}

  // 2. 9-slice MacOuterShadowView + MacBoxShadowHost vs draw(_:) reference: bit-exact RGBA parity.
  let wire = "{shadow_wire}"
  let parsed = ShadowWire.decode(wire)!
  let outerSpec = parsed.first(where: {{ !$0.inset }})!
  let sizes: [(String, CGSize, CGFloat, Bool)] = [
    ("row", CGSize(width: 480, height: 68), 0, false),
    ("drawer", CGSize(width: 240, height: 340), 8, true),
    ("small", CGSize(width: 60, height: 40), 6, false),
  ]
  let shadowHost = MacBoxShadowHost()
  for (name, sz, cr, dark) in sizes {{
    let pad = ceil(CGFloat(outerSpec.blur) * 2 + max(0, CGFloat(outerSpec.spread)) + max(abs(CGFloat(outerSpec.offsetX)), abs(CGFloat(outerSpec.offsetY))) + 4)
    let win = ScaledWindow(contentRect: NSRect(x: 0, y: 0, width: sz.width + 2 * pad + 40, height: sz.height + 2 * pad + 40), styleMask: [.titled], backing: .buffered, defer: false)
    win.forcedScale = 2.0
    let host = SessionView(frame: win.contentView!.bounds)
    host.wantsLayer = true; host.isDarkAppearance = dark; win.contentView = host; win.orderBack(nil)
    let snap = Snapshot()
    let paint = ExactScenePaint(top_left_x: Float(cr), top_left_y: Float(cr), top_right_x: Float(cr), top_right_y: Float(cr), bottom_right_x: Float(cr), bottom_right_y: Float(cr), bottom_left_x: Float(cr), bottom_left_y: Float(cr))
    snap.paints[1] = paint
    snap.shadows[1] = wire
    let target = NSView(frame: NSRect(x: pad + 10, y: pad + 10, width: sz.width, height: sz.height))
    target.wantsLayer = true
    host.addSubview(target)
    shadowHost.sync(target, 1, snap, host)
    let carrier = shadowHost.outerCarriers(for: 1)[0]
    let got = capture(host)
    // Verify origin-only move shifts carrier without replacing CGImage.
    let imgBefore = carrier.layer?.contents as AnyObject?
    target.setFrameOrigin(NSPoint(x: target.frame.minX + 6, y: target.frame.minY + 4))
    shadowHost.sync(target, 1, snap, host)
    precondition(carrier.frame.origin == NSPoint(x: 16, y: 14), "origin-only shadow shift mismatch")
    precondition((carrier.layer?.contents as AnyObject?) === imgBefore, "origin-only shift redrew shadow")
    shadowHost.retire(1)
    target.removeFromSuperview()

    // Compare against ReferenceDrawShadowView at original frame.
    let rgba = dark ? outerSpec.darkRgba : outerSpec.lightRgba
    let col = CGColor(srgbRed: CGFloat((rgba >> 24) & 0xff) / 255, green: CGFloat((rgba >> 16) & 0xff) / 255, blue: CGFloat((rgba >> 8) & 0xff) / 255, alpha: 1)
    let sRect = CGRect(x: pad, y: pad, width: sz.width, height: sz.height).insetBy(dx: -CGFloat(outerSpec.spread), dy: -CGFloat(outerSpec.spread))
    let clampedCr = cr <= 0 ? 0 : min(max(0, cr + CGFloat(outerSpec.spread)), min(sRect.width, sRect.height) * 0.5)
    let refView = ReferenceDrawShadowView(
      frame: NSRect(x: 10, y: 10, width: sz.width + 2 * pad, height: sz.height + 2 * pad),
      color: col, opacity: CGFloat(rgba & 0xff) / 255,
      offset: CGSize(width: CGFloat(outerSpec.offsetX), height: CGFloat(outerSpec.offsetY)),
      radius: CGFloat(outerSpec.blur) * 0.5, rect: sRect, corner: clampedCr)
    host.addSubview(refView)
    let ref = capture(host)
    precondition(got == ref, "9-slice outer shadow pixel mismatch for \(name) dark=\(dark)")
  }}

  // 3. MacImageClockCache bounds, 2-hit large-entry filter, and CLOCK reuse.
  func makeImg(_ w: Int, _ h: Int) -> CGImage {{
    CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: macDeviceRGB,
      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!.makeImage()!
  }}
  let cache = MacImageClockCache<Int>(entries: 2, bytes: 512, small: 64, budget: 512, maxCost: 256)
  var draws = 0
  let i1 = cache.image(for: 1) {{ draws += 1; return makeImg(4, 4) }}! // 64 B (<= small, cached on 1st hit)
  let i1b = cache.image(for: 1) {{ draws += 1; return makeImg(4, 4) }}!
  precondition(i1 === i1b && draws == 1, "small entry must cache on first hit")
  _ = cache.image(for: 2) {{ draws += 1; return makeImg(8, 4) }}! // 128 B (> small, 1st hit not cached)
  precondition(draws == 2)
  let i2 = cache.image(for: 2) {{ draws += 1; return makeImg(8, 4) }}! // 2nd hit cached
  let i2b = cache.image(for: 2) {{ draws += 1; return makeImg(8, 4) }}!
  precondition(i2 === i2b && draws == 3, "large entry must cache on second hit")
  _ = cache.image(for: 1) {{ draws += 1; return makeImg(4, 4) }}! // touch key 1 (reused=true)
  _ = cache.image(for: 3) {{ draws += 1; return makeImg(4, 4) }}! // evicts one entry under entryLimit=2
  precondition(draws == 4)
}}
MainActor.assumeIsolated {{ runAll() }}
"#,
        shadow_wire = {
            exact_scene::shadow::encode_base64_wire(&[exact_scene::shadow::ShadowLayer {
                offset_x: 1.0,
                offset_y: 2.0,
                blur: 8.0,
                spread: 1.5,
                light_rgba: 0x0000_0028,
                dark_rgba: 0x0000_0055,
                inset: false,
            }])
            .unwrap()
        },
    );
    run_appkit(&[&harness]);
}
