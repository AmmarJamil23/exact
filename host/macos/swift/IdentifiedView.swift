import AppKit

/// Track direct assignments too so row updates need no native identifier lookup.
class SceneIdentifiedView: NSView {
  private(set) var axIdentifier = ""

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }

  init(frame: NSRect, autoresizes: Bool = false) {
    super.init(frame: frame)
    translatesAutoresizingMaskIntoConstraints = autoresizes
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override func setAccessibilityIdentifier(_ value: String?) {
    axIdentifier = value ?? ""
    super.setAccessibilityIdentifier(value)
  }

  func syncMacIdentifier(_ identifier: String) {
    if axIdentifier.utf8.elementsEqual(identifier.utf8) { return }
    setAccessibilityIdentifier(identifier)
  }
}

class SceneLayerNode: SceneIdentifiedView {
  var nodeId: UInt32
  var incarnation: UInt64 = 1

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
  }

  override var wantsUpdateLayer: Bool { true }
}

func macBitmapContext(
  _ width: Int, _ height: Int, _ scale: CGFloat = 1,
  _ space: CGColorSpace = macDeviceRGB
) -> CGContext? {
  guard
    let ctx = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
        | CGBitmapInfo.byteOrder32Little.rawValue)
  else { return nil }
  if scale != 1 { ctx.scaleBy(x: scale, y: scale) }
  return ctx
}

func macDrawBitmap(
  _ size: CGSize, _ scale: CGFloat, _ space: CGColorSpace = macDeviceRGB,
  draw: (CGContext) -> Void
) -> CGImage? {
  guard let width = Int(exactly: ceil(size.width * scale)), width > 0,
    let height = Int(exactly: ceil(size.height * scale)), height > 0,
    let context = macBitmapContext(width, height, scale, space)
  else { return nil }
  return autoreleasepool {
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    draw(context)
    return context.makeImage()
  }
}

let macDeviceRGB = CGColorSpaceCreateDeviceRGB()

@MainActor func macWindowRGBSpace(_ window: NSWindow?) -> CGColorSpace {
  if let rgb = window?.colorSpace?.cgColorSpace, rgb.model == .rgb, rgb.supportsOutput,
    !CGColorSpaceUsesExtendedRange(rgb)
  {
    return rgb
  }
  return macDeviceRGB
}

// Session-owned debounced post-burst idle trimmer. Cancelled on every commit and on deinit.
@MainActor final class MacIdleTrimSchedule {
  private var work: DispatchWorkItem?
  deinit { work?.cancel() }
  func cancel() {
    work?.cancel()
    work = nil
  }
  func arm(delay: TimeInterval, _ body: @escaping @MainActor () -> Void) {
    work?.cancel()
    let item = DispatchWorkItem { MainActor.assumeIsolated { body() } }
    work = item
    DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item)
  }
}

func compactMacDict<K: Hashable, V>(_ d: inout [K: V], floor: Int = 128) {
  guard d.capacity > max(floor, d.count * 4) else { return }
  var next = d.isEmpty ? [:] : [K: V](minimumCapacity: d.count)
  for (k, v) in d { next[k] = v }
  d = next
}
func compactMacSet<T: Hashable>(_ s: inout Set<T>, floor: Int = 128) {
  guard s.capacity > max(floor, s.count * 4) else { return }
  var next = s.isEmpty ? Set<T>() : Set<T>(minimumCapacity: s.count)
  for x in s { next.insert(x) }
  s = next
}
func compactMacArray<T>(_ a: inout [T], floor: Int = 64) {
  guard a.capacity > max(floor, a.count * 4) else { return }
  var next: [T] = []
  if !a.isEmpty {
    next.reserveCapacity(a.count)
    next.append(contentsOf: a)
  }
  a = next
}

@MainActor @inline(__always) func macScrollActivityActive<T: NSView>(_: T) -> Bool { false }
@MainActor @inline(__always) func trimMacScrollReports<T: NSView>(_: T) {}
@MainActor @inline(__always) func trimMacImageCaches<T: NSView>(_: T) {}
@MainActor @inline(__always) func trimMacFontCaches<T: NSView>(_: T) {}
@MainActor @inline(__always) func trimMacDialogCaches<T: NSView>(_: T) {}
@MainActor @inline(__always) func trimMacWorkspaceCaches<T: NSView>(_: T) {}
@MainActor @inline(__always) func trimMacMaterialCaches<T: NSView>(_: T) {}
@MainActor @inline(__always) func compactMacFieldMaterials<T>(_: inout T, floor: Int) {}
@MainActor @inline(__always) func compactMacFades<T>(_: T, floor: Int) {}
