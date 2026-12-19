#![cfg(target_os = "macos")]

//! Deterministic parity and edge-case tests for optimized Apple UIKit host hot paths:
//! `ListPlacement.swift`, `ScrollEdgeHost.swift`, `BorderPatterns.swift`,
//! `BoxShadowHost.swift`, `VectorRecord.swift`, `VectorView.swift`, and `vectors/Host.swift`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn catalyst_target() -> String {
    let arch = if std::env::consts::ARCH == "aarch64" {
        "arm64"
    } else {
        "x86_64"
    };
    format!("{arch}-apple-ios26.0-macabi")
}

#[test]
fn apple_host_hot_path_parity_and_edge_cases() {
    let root = repo_root();
    let tmp = TempDir::new("exact-apple-hot-path-parity");
    let dir = tmp.path();

    let (c_header, swift_scene) = exact_scene::VECTORS_ADMISSION_HEADERS;
    let header_path = dir.join("Scene.h");
    let scene_swift_path = dir.join("Scene.swift");
    let harness_path = dir.join("ParityMain.swift");
    fs::write(&header_path, c_header).expect("write Scene.h");
    fs::write(&scene_swift_path, swift_scene).expect("write Scene.swift");
    fs::write(&harness_path, PARITY_HARNESS).expect("write ParityMain.swift");

    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .expect("xcrun --show-sdk-path");
    assert!(sdk_out.status.success(), "xcrun sdk path failed");
    let sdk = String::from_utf8(sdk_out.stdout).unwrap().trim().to_owned();
    let ios_support = Path::new(&sdk).join("System/iOSSupport");
    let target = catalyst_target();

    let vec_obj = dir.join("ExactVectors.o");
    let vec_mod = dir.join("ExactVectors.swiftmodule");
    let vec_build = Command::new("xcrun")
        .args([
            "swiftc",
            "-O",
            "-whole-module-optimization",
            "-parse-as-library",
            "-module-name",
            "ExactVectors",
            "-emit-module",
            "-emit-object",
            "-emit-module-path",
            vec_mod.to_str().unwrap(),
            "-sdk",
            &sdk,
            "-target",
            &target,
            "-Fsystem",
            ios_support
                .join("System/Library/Frameworks")
                .to_str()
                .unwrap(),
            "-L",
            ios_support.join("usr/lib").to_str().unwrap(),
            "-o",
            vec_obj.to_str().unwrap(),
        ])
        .arg(root.join("apple/vectors/swift/VectorRecord.swift"))
        .arg(root.join("apple/vectors/swift/VectorView.swift"))
        .output()
        .expect("compile ExactVectors");
    assert!(
        vec_build.status.success(),
        "ExactVectors compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&vec_build.stdout),
        String::from_utf8_lossy(&vec_build.stderr)
    );

    let bin = dir.join("hot_path_parity");
    let app_build = Command::new("xcrun")
        .args([
            "swiftc",
            "-O",
            "-parse-as-library",
            "-sdk",
            &sdk,
            "-target",
            &target,
            "-Fsystem",
            ios_support
                .join("System/Library/Frameworks")
                .to_str()
                .unwrap(),
            "-L",
            ios_support.join("usr/lib").to_str().unwrap(),
            "-I",
            dir.to_str().unwrap(),
            "-DBOX_PAINT",
            "-import-objc-header",
            header_path.to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
        ])
        .arg(&scene_swift_path)
        .arg(root.join("apple/swift/Style.swift"))
        .arg(root.join("apple/list-placement/ListPlacement.swift"))
        .arg(root.join("apple/scroll-edge/ScrollEdgeHost.swift"))
        .arg(root.join("apple/border/BorderPatterns.swift"))
        .arg(root.join("apple/shadow/BoxShadowHost.swift"))
        .arg(root.join("apple/vectors/Host.swift"))
        .arg(&harness_path)
        .arg(&vec_obj)
        .output()
        .expect("compile parity harness");
    assert!(
        app_build.status.success(),
        "parity harness compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&app_build.stdout),
        String::from_utf8_lossy(&app_build.stderr)
    );

    let run = Command::new(&bin).output().expect("run parity harness");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && stdout.contains("HOT_PATH_PARITY_OK"),
        "parity harness failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

const PARITY_HARNESS: &str = r#"
import ExactVectors
import Foundation
import QuartzCore
import UIKit

typealias SceneScrollBase = UIScrollView
typealias SceneControlBase = UIControl
func isSceneScrollSurface(_ view: UIView) -> Bool { view is SceneScroll }
func hasGestureBridge(_ view: UIView) -> Bool { false }
extension SceneBox {
  func refreshScopedPaint(after _: UITraitCollection?) {}
}

struct ShadowLayer {
  let inset: Bool
  let offsetX: Float
  let offsetY: Float
  let blur: Float
  let spread: Float
  let lightRgba: UInt32
  let darkRgba: UInt32
}

enum ShadowWire {
  static let magic: [UInt8] = [0x53, 0x48, 0x44, 0x57]
  static let version: UInt8 = 1
  static let maxLayers: Int = 8
  static let flagInset: UInt8 = 1
  static let headerBytes: Int = 6
  static let layerBytes: Int = 25

  static func decode(_ wire: String) -> [ShadowLayer]? {
    guard let data = Data(base64Encoded: wire) else { return nil }
    return data.withUnsafeBytes { bytes in
      guard bytes.count >= headerBytes else { return nil }
      guard bytes[0] == magic[0], bytes[1] == magic[1], bytes[2] == magic[2], bytes[3] == magic[3]
      else { return nil }
      guard bytes[4] == version else { return nil }
      let count = Int(bytes[5])
      guard count >= 1 && count <= maxLayers else { return nil }
      guard bytes.count == headerBytes + count * layerBytes else { return nil }
      func readU32(_ off: Int) -> UInt32 {
        UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: off, as: UInt32.self))
      }
      var out: [ShadowLayer] = []
      out.reserveCapacity(count)
      var off = headerBytes
      for _ in 0..<count {
        let flags = bytes[off]
        if (flags & ~flagInset) != 0 { return nil }
        let ox = Float(bitPattern: readU32(off + 1))
        let oy = Float(bitPattern: readU32(off + 5))
        let blur = Float(bitPattern: readU32(off + 9))
        let spread = Float(bitPattern: readU32(off + 13))
        let light = readU32(off + 17)
        let dark = readU32(off + 21)
        if !ox.isFinite || !oy.isFinite || !blur.isFinite || !spread.isFinite || blur < 0 {
          return nil
        }
        out.append(
          ShadowLayer(
            inset: (flags & flagInset) != 0, offsetX: ox, offsetY: oy, blur: blur, spread: spread,
            lightRgba: light, darkRgba: dark))
        off += layerBytes
      }
      return out
    }
  }
}

struct SnapshotHeader {
  let session: UInt64 = 1
  let generation: UInt32 = 1
  let revision: UInt64 = 1
}

@MainActor var gSideTexts: [UInt64: String] = [:]
@MainActor var gSideBuf: UnsafeMutablePointer<UInt8>?
@MainActor var gPlacedAnswers: [(node: UInt32, seq: UInt32, epoch: UInt32, offset: Double, cancelled: Bool)] = []

@MainActor func exact_snapshot_side_text(
  _ raw: UnsafeMutableRawPointer?, _ table: UInt32, _ key: UInt64,
  _ outLen: UnsafeMutablePointer<UInt32>?
) -> UnsafePointer<UInt8>? {
  let bytes = Array((gSideTexts[key] ?? "").utf8)
  outLen?.pointee = UInt32(bytes.count)
  gSideBuf?.deallocate()
  let ptr = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1, bytes.count))
  if !bytes.isEmpty { ptr.initialize(from: bytes, count: bytes.count) }
  gSideBuf = ptr
  return UnsafePointer(ptr)
}

@MainActor func stringBytes(
  _ fetch: (UnsafeMutablePointer<UInt32>) -> UnsafePointer<UInt8>?
) -> String {
  var len: UInt32 = 0
  guard let ptr = fetch(&len), len > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: Int(len)), as: UTF8.self)
}

@MainActor func exact_session_placed(
  _ session: UnsafeMutableRawPointer, _ identity: UInt64, _ generation: UInt32,
  _ target: UnsafePointer<ExactSceneTarget>, _ sequence: UInt32, _ epoch: UInt32, _ run: UInt32,
  _ applied: Double, _ offset: Double, _ cancelled: Bool
) -> Bool {
  gPlacedAnswers.append((target.pointee.node, sequence, epoch, offset, cancelled))
  return true
}

@MainActor func mainAxis(_ scroll: UIScrollView) -> (offset: Double, maximum: Double) {
  let inset = scroll.adjustedContentInset
  let offset = Double(scroll.contentOffset.y + inset.top)
  let maximum = max(0, Double(scroll.contentSize.height - scroll.bounds.height + inset.top + inset.bottom))
  return (offset, maximum)
}

final class Snapshot {
  let raw: UnsafeMutableRawPointer? = nil
  let header = SnapshotHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var parents: [UInt32: Int64] = [:]
  var subtrees: [UInt32: [UInt32]] = [:]
  var clips: [UInt32: ExactSceneClipRect] = [:]
  var paints: [UInt32: ExactScenePaint] = [:]
  var pattern: ExactSceneBorderPattern?
  var placements: [UInt32: ExactSceneScrollPlacement] = [:]
  var scrollEdges: [UInt32: ExactSceneScrollEdge] = [:]
  var boxShadows: [UInt32: ExactSceneBoxShadow] = [:]
  var vectorPaints: [UInt32: ExactSceneVectorPaint] = [:]
  var subtreeCalls = 0

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func node(_ id: Int64) -> ExactSceneNode? { id >= 0 ? nodes[UInt32(id)] : nil }
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  func children(_ id: UInt32) -> [UInt32] { [] }
  func subtree(_ ids: [UInt32]) -> [UInt32] {
    subtreeCalls += 1
    var out: [UInt32] = []
    for id in ids { out.append(contentsOf: subtrees[id] ?? [id]) }
    return out
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .cliprect: return clips[id] as? T
    case .paint: return paints[id] as? T
    case .borderpattern: return pattern?.node == id ? pattern as? T : nil
    case .scrollplacement: return placements[id] as? T
    case .scrolledge: return scrollEdges[id] as? T
    case .boxshadow: return boxShadows[id] as? T
    case .vectorpaint: return vectorPaints[id] as? T
    default: return nil
    }
  }
}

final class SessionView: UIView {
  let session = UnsafeMutableRawPointer(bitPattern: 1)
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var paintCache: [ObjectIdentifier: LayerPaint] = [:]
  var inkCache: [UInt64: UIColor] = [:]
  var paintOrderNodes = Set<UInt32>()
  var vectorCatalogue: VectorCatalogue?
  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    snapshot?.node(id).map { (self, $0.frame) }
  }
  func takePooledLayer() -> CALayer? { nil }
  func poolRemovedLayer(_ layer: CALayer) { layer.removeFromSuperlayer() }
  func frameLayer(_ layer: CALayer, _ rect: CGRect) { layer.frame = rect }
  func placeLayer(_ layer: CALayer, below upper: CALayer, in parent: CALayer) {
    guard layer.superlayer !== parent
      || parent.sublayers.flatMap({ s in s.firstIndex(of: upper).map { $0 > 0 && s[$0 - 1] === layer } }) != true
    else { return }
    parent.insertSublayer(layer, below: upper)
  }
  func sessionError() -> String { "err" }
  func refuse(_ message: String) { fatalError(message) }
  func take() {}
}

struct WireWriter {
  var bytes: [UInt8] = []
  mutating func u8(_ v: UInt8) { bytes.append(v) }
  mutating func u16(_ v: UInt16) {
    bytes.append(UInt8(v & 0xff))
    bytes.append(UInt8((v >> 8) & 0xff))
  }
  mutating func u32(_ v: UInt32) {
    bytes.append(UInt8(v & 0xff))
    bytes.append(UInt8((v >> 8) & 0xff))
    bytes.append(UInt8((v >> 16) & 0xff))
    bytes.append(UInt8((v >> 24) & 0xff))
  }
  mutating func f(_ v: Float) { u32(v.bitPattern) }
}

func require(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

func makeShadowWire(_ specs: [(inset: Bool, ox: Float, oy: Float, blur: Float, spread: Float, light: UInt32, dark: UInt32)]) -> String {
  var w = WireWriter()
  w.bytes.append(contentsOf: ShadowWire.magic)
  w.u8(ShadowWire.version)
  w.u8(UInt8(specs.count))
  for s in specs {
    w.u8(s.inset ? ShadowWire.flagInset : 0)
    w.f(s.ox); w.f(s.oy); w.f(s.blur); w.f(s.spread)
    w.u32(s.light); w.u32(s.dark)
  }
  return Data(w.bytes).base64EncodedString()
}

func encodeTestVector(dashed: Bool, rows: Int, capRaw: UInt8 = 1, joinRaw: UInt8 = 2) -> Data {
  var w = WireWriter()
  w.u8(1); w.u8(5); w.u16(3); w.u16(UInt16(rows))
  w.f(0); w.f(0); w.f(24); w.f(24)
  // Node 0: cubic + line path
  w.u16(0xffff); w.u8(1); w.u8(8 | (dashed ? 16 : 0))
  w.u8(rows > 0 ? 4 : 1)
  if rows > 0 { w.u16(0) }
  w.u8(3); w.u32(0x112233ff); w.u32(0xddeeff80)
  w.f(2.0); w.u8(capRaw); w.u8(joinRaw); w.f(4.0)
  if dashed { w.u8(2); w.f(4); w.f(2); w.f(1) }
  w.u16(4); w.u8(0); w.u8(1); w.u8(2); w.u8(3)
  w.f(2); w.f(2)
  w.f(10); w.f(2)
  w.f(14); w.f(6); w.f(18); w.f(10); w.f(20); w.f(20)
  // Node 1: sharp rect
  w.u16(0xffff); w.u8(3); w.u8(0); w.u8(2); w.u32(0x445566ff)
  w.f(1); w.f(2); w.f(10); w.f(12); w.f(0); w.f(0)
  // Node 2: ellipse
  w.u16(0xffff); w.u8(2); w.u8(0); w.u8(1)
  w.f(12); w.f(12); w.f(6); w.f(4)
  for r in 0..<rows { w.u32(UInt32(r + 1)); w.u8(0) }
  return Data(w.bytes)
}

@MainActor func testListPlacement() {
  gPlacedAnswers.removeAll()
  let host = SessionView()
  let snap = Snapshot()
  host.snapshot = snap

  // Idle revision with no placements must be a no-op.
  host.noteListPlacements([1, 2, 3])
  host.applyListPlacements()
  require(gPlacedAnswers.isEmpty, "idle list placement must answer nothing")

  // Register out-of-order node ids; applyListPlacements must process strictly ascending.
  let ids: [UInt32] = [40, 10, 30, 20]
  for id in ids {
    let s = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 200))
    s.tag = Int(id)
    s.contentSize = CGSize(width: 320, height: 1000)
    host.views[id] = s
    var n = ExactSceneNode()
    n.generation = 1
    snap.nodes[id] = n
    snap.placements[id] = ExactSceneScrollPlacement(
      node: id, sequence: 1, input_epoch: 0, kind: 0, run: 1, total: 0)
  }
  host.noteListPlacements(ids)
  host.applyListPlacements()
  require(gPlacedAnswers.map(\.node) == [10, 20, 30, 40], "sorted node order violated")
  for id in ids {
    let s = host.views[id] as! UIScrollView
    require(s.contentOffset.y == 800, "end placement offset mismatch for \(id)")
  }

  // Repeated apply on same sequence must not re-answer.
  let beforeRepeat = gPlacedAnswers.count
  host.applyListPlacements()
  require(gPlacedAnswers.count == beforeRepeat, "already-applied sequence re-answered")

  // Generation bump on node 20 prunes stale entry in-place without disturbing node 30.
  let scroll30 = host.views[30] as! UIScrollView
  host.beginListGesture(scroll30) // epoch becomes 1
  snap.nodes[20]?.generation = 2
  snap.placements[20] = ExactSceneScrollPlacement(
    node: 20, sequence: 1, input_epoch: 0, kind: 1, run: 2, total: 35)
  host.noteListPlacements([20])
  let scroll20 = host.views[20] as! UIScrollView
  scroll20.contentOffset.y = 100
  host.applyListPlacements()
  require(scroll20.contentOffset.y == 135, "bumped generation must accept fresh sequence 1")

  // Stale end-placement (input_epoch < epoch) answers cancelled without moving scroll30.
  scroll30.contentOffset.y = 123
  snap.placements[30] = ExactSceneScrollPlacement(
    node: 30, sequence: 2, input_epoch: 0, kind: 0, run: 3, total: 0)
  host.noteListPlacements([30])
  host.applyListPlacements()
  require(scroll30.contentOffset.y == 123, "cancelled stale request must not move offset")
  require(gPlacedAnswers.last?.node == 30 && gPlacedAnswers.last?.cancelled == true, "stale cancel missing")
}

@MainActor func testScrollEdgeHost() {
  let host = SessionView()
  let snap = Snapshot()
  host.snapshot = snap

  let scrollA = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
  let textView = UITextView(frame: CGRect(x: 0, y: 0, width: 320, height: 100))
  let plain = UIView(frame: .zero)
  host.views[1] = scrollA
  host.views[2] = textView
  host.views[3] = plain

  // Non-scroll views and UITextView must never be tracked.
  snap.scrollEdges[2] = ExactSceneScrollEdge(node: 2, effect: 2, soft: 0, hard: 0, hidden: 0)
  ScrollEdgeHost.sync(2, on: host)
  ScrollEdgeHost.sync(3, on: host)
  require(ScrollEdgeHost.attached(to: host) == nil, "non-scroll sync must not attach host")

  // Logical soft beats physical hard on LTR left, then flips on RTL.
  scrollA.semanticContentAttribute = .forceLeftToRight
  snap.scrollEdges[1] = ExactSceneScrollEdge(node: 1, effect: 0, soft: 16, hard: 8, hidden: 32)
  ScrollEdgeHost.sync(1, on: host)
  ScrollEdgeHost.sync(1, on: host) // cached fast path
  require(ScrollEdgeHost.attached(to: host)?.isTracking(1) == true, "scrollA must be tracked")
  if #available(iOS 26.0, *) {
    require(scrollA.leftEdgeEffect.style == .soft && !scrollA.leftEdgeEffect.isHidden, "LTR logical start")
    require(scrollA.rightEdgeEffect.isHidden, "LTR logical end hidden")

    scrollA.semanticContentAttribute = .forceRightToLeft
    ScrollEdgeHost.sync(1, on: host)
    require(scrollA.rightEdgeEffect.style == .soft && !scrollA.rightEdgeEffect.isHidden, "RTL logical start")
    require(scrollA.leftEdgeEffect.style == .hard && scrollA.leftEdgeEffect.isHidden, "RTL logical end")

    // Swapping a fresh UIScrollView at the same node id must invalidate ObjectIdentifier cache.
    let scrollB = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
    scrollB.semanticContentAttribute = .forceRightToLeft
    host.views[1] = scrollB
    ScrollEdgeHost.sync(1, on: host)
    require(scrollB.rightEdgeEffect.style == .soft && scrollB.leftEdgeEffect.isHidden, "swapped scroll view missed apply")

    // Row removal resets effects and stops tracking.
    snap.scrollEdges.removeValue(forKey: 1)
    ScrollEdgeHost.sync(1, on: host)
    require(ScrollEdgeHost.attached(to: host)?.isTracking(1) == false, "row removal must untrack")
    require(scrollB.rightEdgeEffect.style == .automatic && !scrollB.leftEdgeEffect.isHidden, "row removal must reset")
  }
  ScrollEdgeHost.detach(from: host)
  require(ScrollEdgeHost.attached(to: host) == nil, "detach must clear host")
}

@MainActor func testBoxShadowHost() {
  gSideTexts.removeAll()
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
  let snap = Snapshot()
  host.snapshot = snap

  let wire1 = makeShadowWire([
    (inset: false, ox: 0, oy: 4, blur: 10, spread: 0, light: 0x10203080, dark: 0x8090a0c0),
    (inset: true, ox: 0, oy: 2, blur: 6, spread: 1, light: 0x11223340, dark: 0xccddee80),
  ])
  var node = ExactSceneNode()
  node.x = 10; node.y = 20; node.width = 200; node.height = 80
  snap.nodes[7] = node
  var paint = ExactScenePaint()
  paint.node = 7
  paint.top_left_x = 12; paint.top_right_x = 12; paint.bottom_right_x = 12; paint.bottom_left_x = 12
  snap.paints[7] = paint
  snap.boxShadows[7] = ExactSceneBoxShadow(node: 7, wire_offset: 0, wire_count: UInt32(wire1.utf8.count))
  gSideTexts[7] = wire1

  // Sync #1 before view mounts: outer exists, inset is deferred until targetHostLayer mounts.
  host.syncBoxShadow(7)
  let shadowHost = BoxShadowHost.attached(to: host)!
  require(shadowHost.outerLayers(for: 7).count == 1, "outer layer must mount before view")

  // Mount target view and sync #2: inset carrier must initialize cleanly (insetPainted edge case).
  let v = UIView(frame: CGRect(x: 10, y: 20, width: 200, height: 80))
  host.addSubview(v)
  host.views[7] = v
  host.syncBoxShadow(7)
  let outer0 = shadowHost.outerLayers(for: 7)[0]
  let inset0 = v.layer.sublayers!.first!
  require(outer0.shadowPath != nil && inset0.shadowPath != nil, "both outer and inset paths must initialize")
  let savedOuterPath = outer0.shadowPath!
  let savedInsetPath = inset0.shadowPath!

  // Origin-only scroll move: frame updates, shadowPath objects stay identical (zero rebuild).
  snap.nodes[7]?.y = 95
  host.syncBoxShadow(7)
  require(outer0.frame.origin.y == 95, "origin move must update outer frame")
  require(outer0.shadowPath === savedOuterPath && inset0.shadowPath === savedInsetPath, "origin move must preserve shadowPath")

  // Dark appearance toggle: opacity updates from lightRgba (0x80) to darkRgba (0xc0), shadowPath preserved.
  v.overrideUserInterfaceStyle = .dark
  host.overrideUserInterfaceStyle = .dark
  v.updateTraitsIfNeeded()
  host.updateTraitsIfNeeded()
  require(v.traitCollection.userInterfaceStyle == .dark, "dark trait must activate")
  host.refreshBoxShadowAppearance()
  let expectedDarkAlpha = Float(0xc0) / 255.0
  require(abs(outer0.shadowOpacity - expectedDarkAlpha) < 0.001, "dark appearance opacity mismatch")
  require(outer0.shadowPath === savedOuterPath, "appearance flip must preserve shadowPath")

  // Size change rebuilds shadowPath cleanly.
  snap.nodes[7]?.width = 260
  host.syncBoxShadow(7)
  require(outer0.shadowPath !== savedOuterPath, "size change must rebuild outer shadowPath")
  require(inset0.shadowPath !== savedInsetPath, "size change must rebuild inset shadowPath")

  // Wire replacement shrinks layer count cleanly; detach cleans everything.
  let wire2 = makeShadowWire([
    (inset: false, ox: 1, oy: 1, blur: 4, spread: 0, light: 0x000000ff, dark: 0xffffffff)
  ])
  gSideTexts[7] = wire2
  host.syncBoxShadow(7)
  require(v.layer.sublayers?.isEmpty ?? true, "removed inset layer must detach from host view")
  host.detachBoxShadowHost()
  require(BoxShadowHost.attached(to: host) == nil, "detachBoxShadowHost must clear host")
}

@MainActor func testBorderPatterns() {
  let host = SessionView()
  var p = ExactScenePaint()
  p.node = 5
  p.top = 2; p.right = 4; p.bottom = 2; p.left = 4
  p.top_left_x = 10; p.top_left_y = 10; p.top_right_x = 10; p.top_right_y = 10
  p.bottom_right_x = 10; p.bottom_right_y = 10; p.bottom_left_x = 10; p.bottom_left_y = 10
  let size = CGSize(width: 120, height: 60)
  let widths: [CGFloat] = [2, 4, 2, 4]
  let radii: Radii = [(10, 10), (10, 10), (10, 10), (10, 10)]
  // Mixed dashed top/bottom (width 2) + dotted right/left (width 4 -> round caps).
  let patterns =
    SceneKernelBorderStyle.dashed.rawValue
    | (SceneKernelBorderStyle.dotted.rawValue << 8)
    | (SceneKernelBorderStyle.dashed.rawValue << 16)
    | (SceneKernelBorderStyle.dotted.rawValue << 24)
  let stroke = borderStrokeHook(host, p, patterns, size, widths, radii)!
  let basePath = CGPath(rect: CGRect(origin: .zero, size: size), transform: nil)
  var dashes: [[NSNumber]?] = []
  var caps: [CAShapeLayerLineCap] = []
  for i in 0..<4 {
    let edge = CAShapeLayer()
    let clip = CAShapeLayer()
    edge.frame = CGRect(origin: .zero, size: size)
    edge.bounds = edge.frame
    edge.fillColor = UIColor.black.cgColor
    edge.path = basePath
    stroke(i, edge, clip)
    let sub = edge.sublayers!.first as! CAShapeLayer
    dashes.append(sub.lineDashPattern)
    caps.append(sub.lineCap)
    require(clip.path != nil, "rounded border edge clip must be populated")
  }
  require(dashes[0] == dashes[2] && dashes[1] == dashes[3] && dashes[0] != dashes[1], "interval cache parity failed")
  require(caps == [.butt, .round, .butt, .round], "mixed dashed/wide-dotted line caps failed")
}

@MainActor func testVectors() {
  // 1. Decode non-dashed, dashed, and clamped cap/join (>2) records.
  let plainData = encodeTestVector(dashed: false, rows: 0, capRaw: 9, joinRaw: 9)
  let (plainRec, endPlain) = try! VectorRecord.decode(plainData)
  require(endPlain == plainData.count && plainRec.nodes.count == 3, "plain vector decode count")
  require(plainRec.nodes[0].shape?.cap == .square && plainRec.nodes[0].shape?.join == .bevel, "clamped cap/join")
  require(plainRec.nodes[1].shape?.path.boundingBoxOfPath == CGRect(x: 1, y: 2, width: 10, height: 12), "rect bounds")
  require(plainRec.nodes[2].shape?.path.boundingBoxOfPath.size == CGSize(width: 12, height: 8), "ellipse bounds")

  let dashedData = encodeTestVector(dashed: true, rows: 0)
  let (dashedRec, _) = try! VectorRecord.decode(dashedData)
  require(dashedRec.nodes[0].shape?.dashes.isEmpty == true, "baked dashes should flatten into path")

  // 2. decodeRuntime: single-node lazy depths + nested depth limit enforcement (8 ok, 9 fails).
  let rt = try! VectorRecord.decodeRuntime(plainData)
  require(rt.nodes.count == 3, "decodeRuntime valid record")
  func nestedRecord(depth: Int) -> Data {
    var w = WireWriter()
    w.u8(0); w.u8(0); w.u16(UInt16(depth + 1)); w.u16(0)
    for i in 0...depth {
      w.u16(i == 0 ? 0xffff : UInt16(i - 1))
      w.u8(0); w.u8(0)
    }
    return Data(w.bytes)
  }
  _ = try! VectorRecord.decodeRuntime(nestedRecord(depth: 8))
  do {
    _ = try VectorRecord.decodeRuntime(nestedRecord(depth: 9))
    require(false, "depth 9 must exceed runtimeMaxDepth")
  } catch VectorRecordError.budgetExceeded {
  } catch {
    require(false, "unexpected error for depth 9: \(error)")
  }

  // 3. Catalogue with alias + static vectorFace zero subtree walk + dynamic vectorFace row update.
  let dynData = encodeTestVector(dashed: false, rows: 1)
  var catW = WireWriter()
  catW.u32(3)
  catW.u32(1); catW.u32(UInt32(plainData.count)); catW.bytes.append(contentsOf: plainData)
  catW.u32(2); catW.u32(0); catW.u32(1) // alias to site 1
  catW.u32(3); catW.u32(UInt32(dynData.count)); catW.bytes.append(contentsOf: dynData)

  let host = SessionView()
  let snap = Snapshot()
  host.snapshot = snap
  host.vectorCatalogue = try! VectorCatalogue(Data(catW.bytes))

  let staticView = SceneVectorView(frame: CGRect(x: 0, y: 0, width: 24, height: 24))
  host.views[10] = staticView
  var sn = ExactSceneNode()
  sn.kind = SceneKind.svg.rawValue
  snap.nodes[10] = sn
  var svp = ExactSceneVectorPaint()
  svp.node = 10; svp.site = 2; svp.current = 1; svp.light = 0x112233ff; svp.dark = 0xeeeeeeff
  snap.vectorPaints[10] = svp
  host.vectorFace(10)
  host.vectorFace(10)
  require(snap.subtreeCalls == 0, "static icon vectorFace must never walk subtree")

  // Dynamic icon walks subtree and updates bound row colour; resetRecycledVector clears state.
  let dynView = SceneVectorView(frame: CGRect(x: 0, y: 0, width: 24, height: 24))
  host.views[20] = dynView
  snap.nodes[20] = sn
  var dvp = ExactSceneVectorPaint()
  dvp.node = 20; dvp.site = 3; dvp.current = 0
  snap.vectorPaints[20] = dvp
  var childVp = ExactSceneVectorPaint()
  childVp.node = 21; childVp.site = 4; childVp.fill = 1; childVp.fill_light = 0x2266aaff; childVp.fill_dark = 0x88ccffff
  snap.vectorPaints[21] = childVp
  snap.subtrees[20] = [20, 21]
  snap.parents[21] = 20
  host.vectorFace(20)
  require(snap.subtreeCalls == 1 && dynView.paints.count == 1, "dynamic icon row binding failed")
  require(host.vectorRoots([10, 21]) == Set([10, 20]), "vectorRoots failed")
  host.resetRecycledVector(10, staticView)
  require(staticView.current == nil && staticView.vector == nil, "resetRecycledVector failed")
}

@main @MainActor
struct ParityMain {
  static func main() {
    testListPlacement()
    testScrollEdgeHost()
    testBoxShadowHost()
    testBorderPatterns()
    testVectors()
    print("HOT_PATH_PARITY_OK")
  }
}
"#;
