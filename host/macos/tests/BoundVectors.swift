func packedNSColor(_ rgba: UInt32) -> NSColor {
  NSColor(
    srgbRed: CGFloat((rgba >> 24) & 255) / 255.0,
    green: CGFloat((rgba >> 16) & 255) / 255.0,
    blue: CGFloat((rgba >> 8) & 255) / 255.0,
    alpha: CGFloat(rgba & 255) / 255.0)
}

func macViewAppearance(_ view: NSView) -> NSAppearance {
  var cur: NSView? = view
  while let v = cur {
    if let explicit = v.appearance { return explicit }
    cur = v.superview
  }
  return view.window?.appearance ?? view.effectiveAppearance
}

func macLabelInk(_ drawing: NSAppearance) -> CGColor {
  var ink: CGColor?
  drawing.performAsCurrentDrawingAppearance { ink = NSColor.labelColor.cgColor }
  return ink ?? NSColor.labelColor.cgColor
}

protocol MacAccessibilityLeaf: AnyObject {
  var axHidden: Bool { get set }
}

final class SessionView: NSView {
  var vectorStoreStorage: AnyObject?
}

final class Snapshot {
  var rows: [UInt32: ExactSceneVectorPaint] = [:]
  var sideText: [UInt64: String] = [:]
  var raw: UnsafeRawPointer? { UnsafeRawPointer(Unmanaged.passUnretained(self).toOpaque()) }
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneVectorPaint? {
    table == .vectorpaint ? rows[id] : nil
  }
  func subtree(_ roots: [UInt32]) -> [UInt32] { Array(rows.keys).sorted() }
  func isAccessibilityHidden(_ id: UInt32) -> Bool { false }
  func name(_ id: UInt32) -> String { "Dynamic icon" }
}

func stringBytes(_ fetch: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  guard let ptr = fetch(&count), count > 0 else { return "" }
  return String(decoding: UnsafeBufferPointer(start: ptr, count: count), as: UTF8.self)
}

private var scratchTextBuffer: [UInt8] = []

func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ key: UInt64, _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  guard let raw, table == SceneTable.vectorpaint.rawValue else {
    count.pointee = 0
    return nil
  }
  let snap = Unmanaged<Snapshot>.fromOpaque(raw).takeUnretainedValue()
  guard let text = snap.sideText[key], !text.isEmpty else {
    count.pointee = 0
    return nil
  }
  scratchTextBuffer = Array(text.utf8)
  count.pointee = scratchTextBuffer.count
  return scratchTextBuffer.withUnsafeBufferPointer(\.baseAddress)
}

func near(_ a: CGFloat, _ b: CGFloat, _ eps: CGFloat = 0.02) -> Bool {
  abs(a - b) <= eps
}

func nearRect(_ a: CGRect, _ b: CGRect) -> Bool {
  near(a.minX, b.minX) && near(a.minY, b.minY) && near(a.width, b.width) && near(a.height, b.height)
}

let args = CommandLine.arguments
precondition(args.count == 5, "expected <dir> <rootSite> <pathSite> <circleSite>")
let dir = URL(fileURLWithPath: args[1])
let rootSite = UInt32(args[2])!
let pathSite = UInt32(args[3])!
let circleSite = UInt32(args[4])!

let catalogueData = try Data(contentsOf: dir.appendingPathComponent("vectors.bin"))
let wire1 = try Data(contentsOf: dir.appendingPathComponent("wire1.bin")).base64EncodedString()
let wire2 = try Data(contentsOf: dir.appendingPathComponent("wire2.bin")).base64EncodedString()

let store = MacVectorStore(data: catalogueData)
let host = SessionView(frame: .zero)
host.vectorStoreStorage = store

func makeSnapshot(
  dWire: String, strokeWidth: Float, strokeOpacity: Float, radius: Float,
  fillLight: UInt32 = 0xff00_00ff, fillDark: UInt32 = 0x00ff_00ff
) -> Snapshot {
  let snap = Snapshot()
  snap.rows[1] = ExactSceneVectorPaint(
    node: 1, site: rootSite, current: 1, light: 0x1122_33ff, dark: 0xeeff_ffff,
    fill: 0, fill_light: 0, fill_dark: 0, stroke: 0, stroke_light: 0, stroke_dark: 0,
    radius: 0, stroke_width: 0, stroke_opacity: 0, path_offset: 0, path_count: 0)
  snap.rows[2] = ExactSceneVectorPaint(
    node: 2, site: pathSite, current: 0, light: 0, dark: 0,
    fill: 1, fill_light: 0, fill_dark: 0, stroke: 0, stroke_light: 0, stroke_dark: 0,
    radius: 0, stroke_width: strokeWidth, stroke_opacity: strokeOpacity, path_offset: 0,
    path_count: 0)
  snap.rows[3] = ExactSceneVectorPaint(
    node: 3, site: circleSite, current: 0, light: 0, dark: 0,
    fill: 1, fill_light: fillLight, fill_dark: fillDark, stroke: 0, stroke_light: 0, stroke_dark: 0,
    radius: radius, stroke_width: 0, stroke_opacity: 0, path_offset: 0, path_count: 0)
  snap.sideText[2] = dWire
  return snap
}

func shapeLayers(of view: SceneVectorView) -> [CAShapeLayer] {
  (view.layer?.sublayers?.first?.sublayers ?? []).compactMap { $0 as? CAShapeLayer }
}

let view = SceneVectorView(nodeId: 1, frame: CGRect(x: 0, y: 0, width: 24, height: 24))
view.appearance = NSAppearance(named: .aqua)

// 1. Initial configure with bound path, stroke-width, stroke-opacity, circle radius, and fill colour.
let s1 = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: 0.4, radius: 6.0)
precondition(configureMacVectorView(view, 1, s1, host, "icon"))
let layers = shapeLayers(of: view)
precondition(layers.count == 2, "expected path + circle layers")
let pathLayer = layers[0]
let circleLayer = layers[1]
let artwork: MacAccessibilityLeaf = view
artwork.axHidden = true
precondition(!view.isAccessibilityElement())
artwork.axHidden = false
precondition(view.isAccessibilityElement() && shapeLayers(of: view)[0] === pathLayer)
precondition(pathLayer.actions?["path"] is NSNull)
precondition(pathLayer.actions?["lineWidth"] is NSNull)
precondition(nearRect(pathLayer.path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))
precondition(near(pathLayer.lineWidth, 2.0))
precondition(near(pathLayer.strokeColor!.alpha, 0.4))
precondition(
  nearRect(circleLayer.path!.boundingBoxOfPath, CGRect(x: 6, y: 6, width: 12, height: 12)))

// 2. Dynamic update: new path, wider stroke, full opacity, radius -> 0 clears circle path.
let s2 = makeSnapshot(
  dWire: wire2, strokeWidth: 4.5, strokeOpacity: 1.0, radius: 0.0,
  fillLight: 0x0000_ffff, fillDark: 0x0000_ffff)
precondition(configureMacVectorView(view, 1, s2, host, "icon"))
precondition(nearRect(pathLayer.path!.boundingBoxOfPath, CGRect(x: 2, y: 4, width: 18, height: 14)))
precondition(near(pathLayer.lineWidth, 4.5))
precondition(near(pathLayer.strokeColor!.alpha, 1.0))
precondition(circleLayer.path!.isEmpty, "radius 0 must clear circle geometry")

// 3. Radius 0 -> 9 preserves the baked unit-circle centre at (12, 12).
let s3 = makeSnapshot(dWire: wire2, strokeWidth: 4.5, strokeOpacity: 1.0, radius: 9.0)
precondition(configureMacVectorView(view, 1, s3, host, "icon"))
precondition(
  nearRect(circleLayer.path!.boundingBoxOfPath, CGRect(x: 3, y: 3, width: 18, height: 18)))

// 4. Empty or malformed path wire clears stale geometry instead of retaining previous outline.
for badWire in ["", "not-valid-base64!!!", "AAAA"] {
  let badSnap = makeSnapshot(dWire: badWire, strokeWidth: 4.5, strokeOpacity: 1.0, radius: 9.0)
  precondition(configureMacVectorView(view, 1, badSnap, host, "icon"))
  precondition(pathLayer.path!.isEmpty, "invalid d wire \(badWire) must clear stale path")
}
precondition(configureMacVectorView(view, 1, s1, host, "icon"))
precondition(nearRect(pathLayer.path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))

// 5. Out-of-bounds metrics fail closed and appearance repaint preserves dynamic stroke-opacity.
for badWidth in [Float(-1), Float(100), Float.nan] {
  let snap = makeSnapshot(dWire: wire1, strokeWidth: badWidth, strokeOpacity: 0.5, radius: 200_000)
  precondition(configureMacVectorView(view, 1, snap, host, "icon"))
  precondition(pathLayer.lineWidth == 0, "out-of-range stroke-width must clamp to 0")
  precondition(circleLayer.path!.isEmpty, "out-of-range radius must clear path")
}
precondition(near(pathLayer.strokeColor!.alpha, 0.5))
view.appearance = NSAppearance(named: .darkAqua)
view.repaint()
precondition(near(pathLayer.strokeColor!.alpha, 0.5), "dark repaint must preserve stroke-opacity")

let clampedLow = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: -0.5, radius: 4.0)
precondition(configureMacVectorView(view, 1, clampedLow, host, "icon"))
precondition(near(pathLayer.strokeColor!.alpha, 0.0))
let clampedHigh = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: 1.5, radius: 4.0)
precondition(configureMacVectorView(view, 1, clampedHigh, host, "icon"))
precondition(near(pathLayer.strokeColor!.alpha, 1.0))

// 6. resetForRecycle clears cached wires/metrics so reusing the same site reapplies cleanly.
view.resetForRecycle(newId: 99)
precondition(shapeLayers(of: view).isEmpty)
let recycledSnap = makeSnapshot(dWire: wire1, strokeWidth: 2.0, strokeOpacity: 0.4, radius: 6.0)
precondition(configureMacVectorView(view, 1, recycledSnap, host, "recycled"))
let recycledLayers = shapeLayers(of: view)
precondition(recycledLayers.count == 2)
precondition(
  nearRect(recycledLayers[0].path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))
precondition(near(recycledLayers[0].lineWidth, 2.0))
precondition(near(recycledLayers[0].strokeColor!.alpha, 0.4))

// 7. Two views sharing one MacVectorStore record keep independent bound geometry and metrics.
let peer = SceneVectorView(nodeId: 200, frame: CGRect(x: 0, y: 0, width: 24, height: 24))
let peerSnap = makeSnapshot(dWire: wire2, strokeWidth: 5.0, strokeOpacity: 0.8, radius: 3.0)
precondition(configureMacVectorView(peer, 1, peerSnap, host, "peer"))
let peerLayers = shapeLayers(of: peer)
precondition(
  nearRect(peerLayers[0].path!.boundingBoxOfPath, CGRect(x: 2, y: 4, width: 18, height: 14)))
precondition(near(peerLayers[0].lineWidth, 5.0))
precondition(near(peerLayers[0].strokeColor!.alpha, 0.8))
precondition(
  nearRect(recycledLayers[0].path!.boundingBoxOfPath, CGRect(x: 0, y: 0, width: 12, height: 12)))
precondition(near(recycledLayers[0].lineWidth, 2.0))
precondition(near(recycledLayers[0].strokeColor!.alpha, 0.4))
