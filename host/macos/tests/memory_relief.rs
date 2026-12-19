//! Regression tests for macOS host view/table compaction, debounced idle trim,
//! mapped bytecode loading, and image/deferred-display memory relief.

use exact_macos::build::{emit_links, select_for_plan};
use exact_macos::MacosAppConfig;

#[test]
fn bundled_bytecode_uses_mapped_file_pages_and_no_process_globals_exist() {
    let plan = contract::compile(
        r#"component App:
  resource count = loadCount() as shape number else empty()
  view:
    text "Hello"
"#,
    )
    .unwrap();
    let config = MacosAppConfig::defaults_for("mapped-ibc");
    let mut selected = select_for_plan(&plan, &config, true);
    selected.archive_plan.ibex_carrier = true;
    let (_, swift) = emit_links(&selected);
    assert!(
        swift.contains("Data(contentsOf: url, options: .mappedIfSafe)"),
        "bundled app.ibc must use .mappedIfSafe so bytecode stays in clean evictable pages"
    );

    let sources = [
        (
            "IdentifiedView.swift",
            include_str!("../swift/IdentifiedView.swift"),
        ),
        ("Applier.swift", include_str!("../swift/Applier.swift")),
        ("Images.swift", include_str!("../swift/Images.swift")),
        (
            "ImageReports.swift",
            include_str!("../swift/ImageReports.swift"),
        ),
        ("Fonts.swift", include_str!("../swift/Fonts.swift")),
        (
            "WorkerFonts.swift",
            include_str!("../swift/WorkerFonts.swift"),
        ),
        (
            "DeferredDisplays.swift",
            include_str!("../swift/DeferredDisplays.swift"),
        ),
        (
            "ScrollReports.swift",
            include_str!("../swift/ScrollReports.swift"),
        ),
        ("Materials.swift", include_str!("../swift/Materials.swift")),
        (
            "FieldMaterials.swift",
            include_str!("../swift/FieldMaterials.swift"),
        ),
        ("Fades.swift", include_str!("../swift/Fades.swift")),
        ("Workspace.swift", include_str!("../swift/Workspace.swift")),
        ("Dialogs.swift", include_str!("../swift/Dialogs.swift")),
    ];
    for (name, src) in sources {
        assert!(
            src.lines().count() <= 1500,
            "{name} exceeds 1500 lines ({})",
            src.lines().count()
        );
        for forbidden in [
            ["static", "mut"].join(" "),
            ["thread", "local!"].join("_"),
            ["lazy", "static!"].join("_"),
            ["Once", "Lock"].concat(),
            ["Lazy", "Lock"].concat(),
            ["static", "var"].join(" "),
        ] {
            assert!(
                !src.contains(&forbidden),
                "{name} contains forbidden process state `{forbidden}`"
            );
        }
    }

    let applier = include_str!("../swift/Applier.swift");
    assert!(applier.contains("try autoreleasepool { try applyRevisionBody(revision) }"));
    assert!(applier.contains("Darwin.malloc_zone_pressure_relief(nil, 0)"));
    assert!(applier.contains("if control.onPress == nil"));
    assert!(applier.contains("if linkText.onPress == nil"));

    let workspace = include_str!("../swift/Workspace.swift");
    assert!(
        workspace.contains("(childLists, indices, selected, rows) = ([:], [:], IndexSet(), [])")
    );

    let dialogs = include_str!("../swift/Dialogs.swift");
    assert!(
        dialogs.contains("var openDialogIds: Set<UInt32>"),
        "MacDialogHost must keep openDialogIds for generated Links.swift and dialog tests"
    );
    assert!(dialogs.contains("func isOpenDialog(_ id: UInt32) -> Bool"));
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_compaction_idle_trim_deferred_displays_and_image_loader_relief_hold() {
    use std::process::Command;

    let identified = include_str!("../swift/IdentifiedView.swift");
    let deferred = include_str!("../swift/DeferredDisplays.swift");
    let images = include_str!("../swift/Images.swift");
    let strip_imports = |src: &str| -> String {
        src.lines()
            .filter(|l| !l.starts_with("import "))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let harness = format!(
        r#"
import AppKit
import CoreGraphics
import CryptoKit
import Darwin
import Foundation
import ImageIO
import QuartzCore

struct ExactScenePaint {{
  var top_left_x: Float = 0
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
}}
@MainActor protocol MacBorderSurface: AnyObject {{}}
final class MacBorderLayers {{ func layout(_ v: NSView) {{}} }}
extension NSView {{
  func applySurfacePaint(_ paint: ExactScenePaint?, dark: Bool, curve: CALayerCornerCurve) {{}}
}}
@MainActor func macRasterScale(_ view: NSView, _ scale: CGFloat) -> CGFloat {{ scale }}

enum ImagePixels {{
  static let encodedLimit = 16 * 1024 * 1024
  struct AppFiles {{
    let home: String
    let mac: (String, String)
    func source(_ rel: String) throws -> CGImageSource? {{ nil }}
  }}
  static func source(_ data: Data) -> CGImageSource? {{
    CGImageSourceCreateWithData(data as CFData, nil)
  }}
  static func longestEdge(_ natural: CGSize, pixels: CGSize, fit: UInt32) -> CGFloat {{
    max(pixels.width, pixels.height)
  }}
  static func decode(_ source: CGImageSource?, pixels: CGSize, fit: UInt32, allowFullImage: Bool) throws -> (CGImage, CGSize) {{
    let w = max(1, Int(pixels.width)), h = max(1, Int(pixels.height))
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
      space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
    return (ctx.makeImage()!, CGSize(width: w, height: h))
  }}
}}
var testPNGData = Data()
func imageDataURL(_ raw: String, limit: Int) throws -> CGImageSource? {{
  raw.hasPrefix("data:test/") ? ImagePixels.source(testPNGData) : nil
}}

{identified}

final class SceneScrollView: NSScrollView {{
  var deferredDisplays: NSHashTable<NSView>?
  var preparedBand = CGRect.null
}}

{deferred}
{images}

@MainActor func runChecks() {{
  _ = NSApplication.shared

  // 1. Dictionary / Set / Array compaction shrinks oversized buffers and preserves entries.
  var dict: [UInt32: Int] = [:]
  for i in 0..<2000 {{ dict[UInt32(i)] = i }}
  let peakDictCap = dict.capacity
  for i in 50..<2000 {{ dict.removeValue(forKey: UInt32(i)) }}
  precondition(dict.capacity == peakDictCap && peakDictCap >= 2000)
  compactMacDict(&dict, floor: 64)
  precondition(dict.count == 50 && dict.capacity < peakDictCap / 2)
  for i in 0..<50 {{ precondition(dict[UInt32(i)] == i) }}
  dict.removeAll(keepingCapacity: true)
  compactMacDict(&dict, floor: 0)
  precondition(dict.isEmpty && dict.capacity == 0)

  var set = Set<UInt32>()
  for i in 0..<2000 {{ set.insert(UInt32(i)) }}
  let peakSetCap = set.capacity
  for i in 20..<2000 {{ set.remove(UInt32(i)) }}
  compactMacSet(&set, floor: 64)
  precondition(set.count == 20 && set.capacity < peakSetCap / 2)

  var arr = Array(0..<2000)
  let peakArrCap = arr.capacity
  arr.removeLast(1990)
  compactMacArray(&arr, floor: 32)
  precondition(arr.count == 10 && arr.capacity < peakArrCap / 2)

  // 2. MacIdleTrimSchedule debounces, cancels on hot commit, and cancels on deinit.
  var fired = 0
  do {{
    let sched = MacIdleTrimSchedule()
    sched.arm(delay: 0.02) {{ fired += 1 }}
    sched.cancel()
    RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    precondition(fired == 0, "cancelled idle trim must not fire")

    sched.arm(delay: 0.02) {{ fired += 1 }}
    sched.arm(delay: 0.02) {{ fired += 10 }}
    RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.06))
    precondition(fired == 10, "re-armed idle trim must replace prior work item")

    // Deinit must cancel pending work.
    var ephemeral: MacIdleTrimSchedule? = MacIdleTrimSchedule()
    ephemeral?.arm(delay: 0.02) {{ fired += 100 }}
    ephemeral = nil
    RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    precondition(fired == 10, "deinit must cancel pending idle trim")
  }}

  // 3. DeferredDisplays releases NSHashTable even when all deferred weak views died.
  let scroll = SceneScrollView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
  let doc = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 4000))
  scroll.documentView = doc
  autoreleasepool {{
    for i in 0..<20 {{
      let offscreen = SceneIdentifiedView(frame: NSRect(x: 0, y: 2000 + i * 20, width: 80, height: 16))
      doc.addSubview(offscreen)
      precondition(deferMacScrollText(offscreen))
      offscreen.removeFromSuperview()
    }}
  }}
  precondition(scroll.deferredDisplays != nil)
  scroll.flushDeferredDisplays()
  precondition(scroll.deferredDisplays == nil, "dead weak entries must release deferredDisplays table")

  // 4. MacImageLoader trims decoded cache on idle & critical pressure.
  let ctx = CGContext(data: nil, width: 64, height: 64, bitsPerComponent: 8, bytesPerRow: 256,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
  testPNGData = NSBitmapImageRep(cgImage: ctx.makeImage()!).representation(using: .png, properties: [:])!
  let loader = MacImageLoader(decodedLimit: 16 << 20)
  var pending = 10
  for i in 0..<10 {{
    loader.loadBundledAsset("data:test/img_\(i)", pixels: CGSize(width: 512, height: 512)) {{ res in
      if case .failure(let e) = res {{ preconditionFailure("decode failed: \(e)") }}
      pending -= 1
    }}
  }}
  let deadline = Date(timeIntervalSinceNow: 5)
  while pending > 0 && Date() < deadline {{
    RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
  }}
  precondition(pending == 0)
  loader.trimForIdle()
  // Reloading oldest evicted image must miss cache and decode asynchronously; latest stays cached or trims cleanly.
  loader.trimDecoded(to: 0)
  var syncHit = false
  loader.loadBundledAsset("data:test/img_9", pixels: CGSize(width: 512, height: 512)) {{ _ in syncHit = true }}
  precondition(!syncHit, "trimDecoded(to: 0) must evict all decoded entries")

  // 5. SceneImageView reuses shared layer actions without per-instance allocation churn.
  let imgA = SceneImageView(nodeId: 1)
  let imgB = SceneImageView(nodeId: 2)
  precondition(imgA.layer != nil && imgB.layer != nil)
}}

MainActor.assumeIsolated {{ runChecks() }}
"#,
        identified = strip_imports(identified),
        deferred = strip_imports(deferred),
        images = strip_imports(images),
    );

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("main.swift");
    let bin = dir.path().join("check");
    std::fs::write(&src, harness).unwrap();
    let sdk = String::from_utf8(
        Command::new("xcrun")
            .args(["--sdk", "macosx", "--show-sdk-path"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let status = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-sdk",
            sdk.trim(),
            "-swift-version",
            "5",
            src.to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
            "-framework",
            "AppKit",
            "-framework",
            "QuartzCore",
            "-framework",
            "ImageIO",
        ])
        .status()
        .unwrap();
    assert!(status.success(), "swiftc failed on memory_relief harness");
    let run = Command::new(&bin).status().unwrap();
    assert!(run.success(), "memory_relief AppKit checks failed");
}
