import AppKit
import CoreText
import Foundation

struct ExactSceneMetrics {
  var width: Float
  var height: Float
  var baseline: Float
}
struct ExactSceneMeasureStyle {
  var family: UInt32 = 0
  var size: Float = 14
  var weight: UInt32 = 400
  var slant: UInt32 = 0
  var numeric: UInt32 = 0
  var spacing: Float = 0
  var line_height: Float = 0
  var line_height_set: UInt32 = 0
}
struct ExactSceneMeasureRun {
  var style = ExactSceneMeasureStyle()
  var text_offset: UInt32 = 0
  var text_count: UInt32 = 0
}
struct ExactSceneMeasureParagraph {
  var strut = ExactSceneMeasureStyle()
  var whitespace: UInt32 = 0
  var clamp: UInt32 = 0
}
struct ExactScenePaint {
  var background_light: UInt32 = 0
  var background_dark: UInt32 = 0
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
  var top_light: UInt32 = 0
  var right_light: UInt32 = 0
  var bottom_light: UInt32 = 0
  var left_light: UInt32 = 0
  var top_dark: UInt32 = 0
  var right_dark: UInt32 = 0
  var bottom_dark: UInt32 = 0
  var left_dark: UInt32 = 0
  var top_left_x: Float = 0
  var top_left_y: Float = 0
  var top_right_x: Float = 0
  var top_right_y: Float = 0
  var bottom_right_x: Float = 0
  var bottom_right_y: Float = 0
  var bottom_left_x: Float = 0
  var bottom_left_y: Float = 0
}

let macosHasTypography = false
let macCoreOffMain = true
func macWhitespaceIsNowrap(_ w: UInt32) -> Bool { w == 1 }
func macWhitespaceWraps(_ w: UInt32) -> Bool { w == 0 || w == 3 }
func macWhitespaceIsPre(_ w: UInt32) -> Bool { w == 2 }
func macWhitespaceIsPreLine(_ w: UInt32) -> Bool { w == 3 }
func macTextDecoration(_ d: UInt32) -> [NSAttributedString.Key: Any] { [:] }
func resolveMacCustomFont(
  _ s: UnsafeMutableRawPointer?, _ f: UInt32, _ sz: CGFloat, _ w: UInt32, _ sl: UInt32, _ n: UInt32
) -> NSFont? { nil }

struct MacBackground {
  mutating func reset() {}
  func painted(_ layer: CALayer) {}
}
struct MacInlineRuns: Hashable {
  var joined: String? { nil }
  func attributed(_ style: NSParagraphStyle, _ color: Any, _ dark: Bool) -> NSAttributedString? {
    nil
  }
}
enum MacParagraph {
  static func reader(_ view: SceneTextView) -> NSTextView? { nil }
  static func display(_ reader: NSTextView, _ text: NSAttributedString) {}
}
class SceneControlView: NSView {
  init(nodeId: UInt32, frame: NSRect = .zero) { super.init(frame: frame) }
  required init?(coder: NSCoder) { fatalError() }
  func resetForRecycle(newId: UInt32) {}
}

final class TestScrollView: NSScrollView {
  var rowImages: MacRowImages?
  var isLiveScrolling = false {
    didSet { rowImages?.active = isLiveScrolling }
  }
}

@MainActor func appRowImage(
  _ view: NSView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ space: CGColorSpace,
  _ draw: () -> CGImage?
) -> CGImage? {
  guard let list = view.enclosingScrollView as? TestScrollView else { return draw() }
  let images = list.rowImages ?? MacRowImages(active: list.isLiveScrolling)
  if list.rowImages == nil { list.rowImages = images }
  return images.image(label, ink, view.bounds.size, scale, space, draw)
}

private final class ScaleWindow: NSWindow {
  var scale: CGFloat = 2
  override var backingScaleFactor: CGFloat { scale }
}

private func waitUntil(_ timeout: TimeInterval, _ condition: () -> Bool) -> Bool {
  let deadline = Date().addingTimeInterval(timeout)
  while !condition() {
    if Date() >= deadline { return false }
    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
  }
  return true
}

private func pumpFor(_ duration: TimeInterval) {
  let deadline = Date().addingTimeInterval(duration)
  while Date() < deadline {
    RunLoop.main.run(mode: .default, before: min(deadline, Date().addingTimeInterval(0.01)))
  }
}

private func imageBytes(_ img: CGImage) -> Data {
  let w = img.width
  let h = img.height
  let ctx = CGContext(
    data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
  return Data(bytes: ctx.data!, count: w * h * 4)
}

@MainActor private func runChecks() {
  _ = NSApplication.shared
  let space = CGColorSpaceCreateDeviceRGB()
  let ink = NSColor.black.cgColor
  let labelView = SceneTextView(frame: NSRect(x: 0, y: 0, width: 120, height: 24))

  func makeLabel(_ text: String) -> MacLabel {
    labelView.configure(
      text: text, font: .systemFont(ofSize: 13), lightInk: 0, darkInk: 0, hasInk: false,
      alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
      whitespace: 0)
    return labelView.label!
  }

  func drawBitmap(_ rows: Int) -> CGImage? {
    CGContext(
      data: nil, width: 64, height: rows, bitsPerComponent: 8, bytesPerRow: 512, space: space,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage()
  }

  // 1. Active scrolling retains cached bitmaps without idle eviction.
  let cache = MacRowImages(active: true)
  cache.idleDelay = 0.03
  var draws = 0
  let first = cache.image(makeLabel("row-0"), ink, CGSize(width: 64, height: 64), 2, space) {
    draws += 1
    return drawBitmap(64)
  }
  precondition(first != nil && draws == 1 && cache.bytes == 64 * 512)
  pumpFor(0.055)
  precondition(cache.bytes == 64 * 512, "evicted while active scrolling")
  let hitWhileActive = cache.image(makeLabel("row-0"), ink, CGSize(width: 64, height: 64), 2, space)
  {
    draws += 1
    return drawBitmap(64)
  }
  precondition(hitWhileActive === first && draws == 1)

  // 2. Re-entering active scroll cancels a pending quiescence trim.
  cache.active = false
  pumpFor(0.01)
  cache.active = true
  pumpFor(0.05)
  precondition(cache.bytes == 64 * 512, "pending trim was not cancelled on new scroll")

  // 3. Settling after scroll evicts cleanly after idleDelay.
  cache.active = false
  precondition(waitUntil(1.5) { cache.bytes == 0 }, "idle trim did not evict after quiescence")
  let afterEvict = cache.image(makeLabel("row-0"), ink, CGSize(width: 64, height: 64), 2, space) {
    draws += 1
    return drawBitmap(64)
  }
  precondition(afterEvict != nil && draws == 2 && cache.bytes == 64 * 512)

  // 4. Subsequent non-live insertion re-arms and evicts once idle again.
  precondition(waitUntil(1.5) { cache.bytes == 0 }, "re-armed idle trim did not evict")

  // 5. Deinit cancels pending trim cleanly with no dangling callback.
  var ephemeral: MacRowImages? = MacRowImages(active: false)
  ephemeral!.idleDelay = 0.02
  _ = ephemeral!.image(makeLabel("ephemeral"), ink, CGSize(width: 64, height: 32), 2, space) {
    drawBitmap(32)
  }
  precondition(ephemeral!.bytes == 32 * 512)
  ephemeral = nil
  pumpFor(0.04)

  // 6. SceneTextView renders pixel-exact CGImages directly through layer.contents across
  //    unchanged reuse, box-paint updates, appearance/scale changes, detach, and recycle.
  let window = ScaleWindow(
    contentRect: NSRect(x: 0, y: 0, width: 200, height: 80),
    styleMask: .borderless, backing: .buffered, defer: false)
  let scroll = TestScrollView(frame: NSRect(x: 0, y: 0, width: 200, height: 80))
  let doc = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 80))
  scroll.documentView = doc
  window.contentView = scroll
  window.appearance = NSAppearance(named: .aqua)
  window.scale = 1

  let text = SceneTextView(frame: NSRect(x: 0, y: 0, width: 140, height: 28))
  doc.addSubview(text)
  text.configure(
    text: "Exact Idle RAM", font: .systemFont(ofSize: 14),
    lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true,
    alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
    whitespace: 0)
  text.updateLayer()
  let img1x = text.layer!.contents as! CGImage
  let pixels1x = imageBytes(img1x)
  precondition(pixels1x.contains { $0 != 0 }, "1x text must render visible glyphs")

  // Unchanged updateLayer reuses the exact same CGImage instance.
  text.updateLayer()
  precondition(text.layer!.contents as AnyObject? === img1x, "unchanged text re-rendered")

  // Box paint color change preserves the existing glyph CGImage.
  var paint = ExactScenePaint()
  paint.bottom = 1
  paint.bottom_light = 0xff00_00ff
  paint.bottom_dark = 0xff00_00ff
  text.configure(
    text: "Exact Idle RAM", font: .systemFont(ofSize: 14),
    lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true,
    alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
    whitespace: 0, paint: paint)
  text.updateLayer()
  let paintedGlyphs = text.layer!.contents as! CGImage
  paint.bottom_light = 0x00ff_00ff
  text.configure(
    text: "Exact Idle RAM", font: .systemFont(ofSize: 14),
    lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true,
    alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
    whitespace: 0, paint: paint)
  text.updateLayer()
  precondition(
    text.layer!.contents as AnyObject? === paintedGlyphs, "paint-only update replaced glyphs")

  // Backing scale change 1x -> 2x produces a 2x-wide CGImage.
  text.configure(
    text: "Exact Idle RAM", font: .systemFont(ofSize: 14),
    lightInk: 0x1122_33ff, darkInk: 0xeeee_eeff, hasInk: true,
    alignment: .left, decoration: 0, spacing: 0, lineHeight: nil, clamp: 1, ellipsis: false,
    whitespace: 0)
  text.updateLayer()
  let light1x = text.layer!.contents as! CGImage
  window.scale = 2
  text.viewDidChangeBackingProperties()
  text.updateLayer()
  let light2x = text.layer!.contents as! CGImage
  precondition(light2x.width >= light1x.width * 2 - 2 && light2x.height == light1x.height * 2)

  // Appearance change aqua -> darkAqua updates glyph pixels.
  let lightPixels = imageBytes(light2x)
  window.appearance = NSAppearance(named: .darkAqua)
  text.viewDidChangeEffectiveAppearance()
  text.updateLayer()
  let dark2x = text.layer!.contents as! CGImage
  precondition(imageBytes(dark2x) != lightPixels, "dark appearance did not redraw ink")

  // Detaching from window releases layer.contents; reattaching redraws pixel-identical glyphs.
  let darkPixels = imageBytes(dark2x)
  text.removeFromSuperview()
  precondition(text.layer?.contents == nil, "detached SceneTextView retained layer.contents")
  doc.addSubview(text)
  text.updateLayer()
  let reattached = text.layer!.contents as! CGImage
  precondition(imageBytes(reattached) == darkPixels, "reattached text pixels differed")

  // Recycle reset releases layer.contents cleanly.
  text.resetForRecycle()
  precondition(text.layer?.contents == nil)

  // Scroll view rowImages idle trim frees cached bitmaps automatically after scroll settles.
  precondition((scroll.rowImages?.bytes ?? 0) > 0)
  scroll.isLiveScrolling = true
  scroll.rowImages?.idleDelay = 0.025
  scroll.isLiveScrolling = false
  precondition(
    waitUntil(1.5) { (scroll.rowImages?.bytes ?? 0) == 0 },
    "scroll view rowImages did not evict after idle")
}

MainActor.assumeIsolated { runChecks() }
