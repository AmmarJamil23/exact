import AppKit
import QuartzCore

func packedCGColor(_ rgba: UInt32) -> CGColor {
  CGColor(
    srgbRed: CGFloat((rgba >> 24) & 255) / 255.0,
    green: CGFloat((rgba >> 16) & 255) / 255.0,
    blue: CGFloat((rgba >> 8) & 255) / 255.0,
    alpha: CGFloat(rgba & 255) / 255.0)
}

func packedNSColor(_ rgba: UInt32) -> NSColor { NSColor(cgColor: packedCGColor(rgba))! }

func macPaintMatches(_ row: ExactScenePaint?, _ p: ExactScenePaint?) -> Bool {
  guard let row, let p else { return row == nil && p == nil }
  return (row.background_light, row.background_dark, row.top, row.right, row.bottom, row.left)
    == (p.background_light, p.background_dark, p.top, p.right, p.bottom, p.left)
    && (row.top_light, row.right_light, row.bottom_light, row.left_light)
      == (p.top_light, p.right_light, p.bottom_light, p.left_light)
    && (row.top_dark, row.right_dark, row.bottom_dark, row.left_dark)
      == (p.top_dark, p.right_dark, p.bottom_dark, p.left_dark)
    && (row.top_left_x, row.top_left_y, row.top_right_x, row.top_right_y)
      == (p.top_left_x, p.top_left_y, p.top_right_x, p.top_right_y)
    && (row.bottom_left_x, row.bottom_left_y, row.bottom_right_x, row.bottom_right_y)
      == (p.bottom_left_x, p.bottom_left_y, p.bottom_right_x, p.bottom_right_y)
}

@MainActor struct MacBoxBorder {
  func matches(_ other: Self) -> Bool {
    top == other.top && right == other.right && bottom == other.bottom && left == other.left
      && c0 == other.c0 && c1 == other.c1 && c2 == other.c2 && c3 == other.c3
      && r0 == other.r0 && r1 == other.r1 && r2 == other.r2 && r3 == other.r3
  }

  let top, right, bottom, left: CGFloat
  let r0, r1, r2, r3: (CGFloat, CGFloat)
  let c0, c1, c2, c3: UInt32
  let activeMask: UInt8
  let uniformColor: Bool
  let sameRadius: Bool
  let maxRadius: CGFloat
  let uniform: Bool
  var anyRadius: Bool { maxRadius > 0 }
  var uniformWidth: CGFloat { top }
  var uniformRgba: UInt32 { c0 }

  init(_ p: ExactScenePaint, dark: Bool) {
    (top, right, bottom, left) = (
      CGFloat(max(0, p.top)), CGFloat(max(0, p.right)),
      CGFloat(max(0, p.bottom)), CGFloat(max(0, p.left))
    )
    r0 = (CGFloat(max(0, p.top_left_x)), CGFloat(max(0, p.top_left_y)))
    r1 = (CGFloat(max(0, p.top_right_x)), CGFloat(max(0, p.top_right_y)))
    r2 = (CGFloat(max(0, p.bottom_right_x)), CGFloat(max(0, p.bottom_right_y)))
    r3 = (CGFloat(max(0, p.bottom_left_x)), CGFloat(max(0, p.bottom_left_y)))
    (c0, c1, c2, c3) =
      dark
      ? (p.top_dark, p.right_dark, p.bottom_dark, p.left_dark)
      : (p.top_light, p.right_light, p.bottom_light, p.left_light)
    let mask: UInt8 =
      (top > 0 ? 1 : 0) | (right > 0 ? 2 : 0) | (bottom > 0 ? 4 : 0) | (left > 0 ? 8 : 0)
    activeMask = mask
    let first =
      mask & 1 != 0 ? c0 : (mask & 2 != 0 ? c1 : (mask & 4 != 0 ? c2 : c3))
    let sameColor =
      (mask & 1 == 0 || c0 == first) && (mask & 2 == 0 || c1 == first)
      && (mask & 4 == 0 || c2 == first) && (mask & 8 == 0 || c3 == first)
    uniformColor = sameColor
    let rx = r0.0
    sameRadius =
      r0.1 == rx && r1.0 == rx && r1.1 == rx && r2.0 == rx && r2.1 == rx && r3.0 == rx
      && r3.1 == rx
    maxRadius = max(max(r0.0, r0.1), max(r1.0, r1.1), max(r2.0, r2.1), max(r3.0, r3.1))
    uniform = sameRadius && sameColor && top == right && top == bottom && top == left
  }

  private func sideColor(_ side: Int) -> UInt32 {
    side == 0 ? c0 : (side == 1 ? c1 : (side == 2 ? c2 : c3))
  }

  private static let suppressedActions: NSDictionary = [
    "position": NSNull(), "bounds": NSNull(), "frame": NSNull(),
    "backgroundColor": NSNull(), "borderColor": NSNull(), "borderWidth": NSNull(),
    "cornerRadius": NSNull(), "path": NSNull(), "fillColor": NSNull(), "strokeColor": NSNull(),
    "mask": NSNull(), "opacity": NSNull(), "zPosition": NSNull(),
  ]

  static func paintUniform(
    _ target: CALayer, bg: CGColor? = nil, radius: CGFloat = 0, width: CGFloat = 0,
    border: CGColor? = nil, curve: CALayerCornerCurve = .continuous
  ) {
    if target.backgroundColor != bg { target.backgroundColor = bg }
    if target.cornerRadius != radius { target.cornerRadius = radius }
    if radius > 0 && target.cornerCurve != curve { target.cornerCurve = curve }
    if target.borderWidth != width { target.borderWidth = width }
    if target.borderColor != border { target.borderColor = border }
  }

  @discardableResult
  static func suppress<T: CALayer>(_ layer: T) -> T {
    layer.setValue(suppressedActions, forKey: #keyPath(CALayer.actions))
    return layer
  }

  static func roundedBoxPath(
    _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ raw: [(CGFloat, CGFloat)]
  ) -> CGPath {
    let f = min(
      1,
      w / max(0.001, max(raw[0].0 + raw[1].0, raw[3].0 + raw[2].0)),
      h / max(0.001, max(raw[0].1 + raw[3].1, raw[1].1 + raw[2].1)))
    let r = raw.map { ($0.0 * f, $0.1 * f) }
    let m: CGFloat = 1.0 - 0.552284749831
    let (x1, y1) = (x + w, y + h)
    let p = CGMutablePath()
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
    p.move(to: pt(x + r[0].0, y))
    p.addLine(to: pt(x1 - r[1].0, y))
    p.addCurve(
      to: pt(x1, y + r[1].1), control1: pt(x1 - r[1].0 * m, y), control2: pt(x1, y + r[1].1 * m))
    p.addLine(to: pt(x1, y1 - r[2].1))
    p.addCurve(
      to: pt(x1 - r[2].0, y1), control1: pt(x1, y1 - r[2].1 * m), control2: pt(x1 - r[2].0 * m, y1))
    p.addLine(to: pt(x + r[3].0, y1))
    p.addCurve(
      to: pt(x, y1 - r[3].1), control1: pt(x + r[3].0 * m, y1), control2: pt(x, y1 - r[3].1 * m))
    p.addLine(to: pt(x, y + r[0].1))
    p.addCurve(
      to: pt(x + r[0].0, y), control1: pt(x, y + r[0].1 * m), control2: pt(x + r[0].0 * m, y))
    p.closeSubpath()
    return p
  }

  func outerPath(_ size: CGSize) -> CGPath {
    Self.roundedBoxPath(0, 0, size.width, size.height, [r0, r1, r2, r3])
  }

  static func clear(_ layers: inout [CALayer]) {
    guard !layers.isEmpty else { return }
    for sub in layers { sub.removeFromSuperlayer() }
    layers.removeAll(keepingCapacity: false)
  }

  func draw(on layer: CALayer, bounds: CGRect, scale: CGFloat, layers borderLayers: inout [CALayer])
  {
    let (w, h) = (bounds.width, bounds.height)
    let (t, rt, b, l) = (top, right, bottom, left)
    guard activeMask != 0, w > 0, h > 0 else {
      Self.clear(&borderLayers)
      return
    }

    // Fast path 2: square per-side borders (e.g. `border-bottom: 1px solid #e5e5ea`, dividers, tabs).
    if !anyRadius {
      let (topH, botH, leftW, rightW) = (
        min(t, max(0, h - b)), min(b, max(0, h - t)),
        min(l, max(0, w - rt)), min(rt, max(0, w - l))
      )
      let midH = max(0, h - topH - botH)
      if borderLayers.first is CAShapeLayer { Self.clear(&borderLayers) }
      var used = 0
      for side in 0..<4 where activeMask & (1 << side) != 0 {
        let rgba = sideColor(side)
        let rect =
          side == 0
          ? CGRect(x: 0, y: 0, width: w, height: topH)
          : side == 1
            ? CGRect(x: w - rightW, y: topH, width: rightW, height: midH)
            : side == 2
              ? CGRect(x: 0, y: h - botH, width: w, height: botH)
              : CGRect(x: 0, y: topH, width: leftW, height: midH)
        guard (rgba & 255) != 0, rect.width > 0, rect.height > 0 else { continue }
        let edge: CALayer
        if used < borderLayers.count {
          edge = borderLayers[used]
        } else {
          edge = Self.suppress(CALayer())
          layer.addSublayer(edge)
          borderLayers.append(edge)
        }
        if edge.frame != rect { edge.frame = rect }
        if edge.contentsScale != scale { edge.contentsScale = scale }
        let color = packedCGColor(rgba)
        if edge.backgroundColor != color { edge.backgroundColor = color }
        used += 1
      }
      while borderLayers.count > used { borderLayers.removeLast().removeFromSuperlayer() }
      return
    }
    Self.clear(&borderLayers)

    // Full path: rounded per-corner + per-side mitered border ring (matching `apple/swift/Style.swift`).
    let innerRadii: [(CGFloat, CGFloat)] = [
      (max(0, r0.0 - l), max(0, r0.1 - t)),
      (max(0, r1.0 - rt), max(0, r1.1 - t)),
      (max(0, r2.0 - rt), max(0, r2.1 - b)),
      (max(0, r3.0 - l), max(0, r3.1 - b)),
    ]
    let ring = CGMutablePath()
    ring.addPath(outerPath(bounds.size))
    if w > l + rt && h > t + b {
      ring.addPath(Self.roundedBoxPath(l, t, w - l - rt, h - t - b, innerRadii))
    }
    func addRing(_ rgba: UInt32, _ frame: CGRect) -> CAShapeLayer {
      let edge = Self.suppress(CAShapeLayer())
      edge.frame = frame
      edge.contentsScale = scale
      edge.path = ring
      edge.fillRule = .evenOdd
      edge.fillColor = packedCGColor(rgba)
      layer.addSublayer(edge)
      borderLayers.append(edge)
      return edge
    }
    if uniformColor {
      let firstSide = activeMask.trailingZeroBitCount
      let rgba = sideColor(firstSide)
      if (rgba & 255) != 0 { _ = addRing(rgba, bounds) }
      return
    }
    let across = max(0.001, l + rt)
    let down = max(0.001, t + b)
    let (tl, tr, br, bl) = (
      CGPoint.zero, CGPoint(x: w, y: 0), CGPoint(x: w, y: h), CGPoint(x: 0, y: h)
    )
    let fullRect = [tl, tr, br, bl]
    let quads: [[CGPoint]] = [
      l + rt == 0 ? fullRect : [tl, tr, CGPoint(x: l * w / across, y: t * w / across)],
      t + b == 0 ? fullRect : [tr, br, CGPoint(x: w - rt * h / down, y: t * h / down)],
      l + rt == 0 ? fullRect : [br, bl, CGPoint(x: l * w / across, y: h - b * w / across)],
      t + b == 0 ? fullRect : [bl, tl, CGPoint(x: l * h / down, y: t * h / down)],
    ]
    // A wedge reaches past the box's middle when it is wider than tall; clip each side layer to
    // its own opposite-band region matching iOS `apple/swift/Style.swift` (`Wave 4b B2`).
    let own: [CGRect] = [
      CGRect(x: 0, y: 0, width: w, height: max(0, h - b)),
      CGRect(x: min(l, w), y: 0, width: max(0, w - l), height: h),
      CGRect(x: 0, y: min(t, h), width: w, height: max(0, h - t)),
      CGRect(x: 0, y: 0, width: max(0, w - rt), height: h),
    ]
    for side in 0..<4 where activeMask & (1 << side) != 0 {
      let rgba = sideColor(side)
      guard (rgba & 255) != 0 else { continue }
      let clip = own[side]
      let edge = addRing(rgba, clip)
      edge.bounds = clip
      edge.masksToBounds = true
      let wedgeMask = Self.suppress(CAShapeLayer())
      let g = CGMutablePath()
      g.addLines(between: quads[side])
      g.closeSubpath()
      wedgeMask.frame = clip
      wedgeMask.bounds = clip
      wedgeMask.contentsScale = scale
      wedgeMask.path = g
      edge.mask = wedgeMask
    }
  }
}

// Keep separate layers only for borders the backing layer cannot draw.
// AppKit can place or resize the view after it receives the paint.
@MainActor protocol MacBorderSurface: NSView {
  var edgeLayers: MacBorderLayers? { get set }
}

@MainActor final class MacBorderLayers {
  let border: MacBoxBorder
  private weak var owner: CALayer?
  private var bounds = CGRect.null
  private var scale: CGFloat = 0
  private var layers: [CALayer] = []
  private var mask: CAShapeLayer?

  init(_ border: MacBoxBorder) { self.border = border }

  func clear() {
    MacBoxBorder.clear(&layers)
    if let mask, owner?.mask === mask { owner?.mask = nil }
    owner = nil
  }

  func layout(_ view: NSView) {
    guard let layer = view.layer else { return }
    let nextScale =
      view.window.map { macRasterScale(view, $0.backingScaleFactor) } ?? layer.contentsScale
    guard owner !== layer || bounds != view.bounds || scale != nextScale else { return }
    clear()
    owner = layer
    bounds = view.bounds
    scale = nextScale
    guard !bounds.isEmpty else { return }
    if !border.sameRadius {
      let shape = mask ?? MacBoxBorder.suppress(CAShapeLayer())
      shape.frame = bounds
      shape.contentsScale = scale
      shape.path = border.outerPath(bounds.size)
      layer.mask = shape
      mask = shape
    }
    border.draw(on: layer, bounds: bounds, scale: scale, layers: &layers)
  }
}

extension MacBorderSurface {
  func applySurfacePaint(
    _ paint: ExactScenePaint?, dark: Bool, clampRadius: Bool = false,
    curve: CALayerCornerCurve = .continuous
  ) {
    guard let layer else { return }
    let border = paint.map { MacBoxBorder($0, dark: dark) }
    if let old = edgeLayers, border.map({ old.border.matches($0) }) != true {
      old.clear()
      edgeLayers = nil
    }
    let bg = paint.map { dark ? $0.background_dark : $0.background_light } ?? 0
    var radius = border.map { $0.sameRadius ? $0.maxRadius : 0 } ?? 0
    if clampRadius { radius = min(radius, min(bounds.width, bounds.height) * 0.5) }
    let width = border.map { $0.uniform ? $0.uniformWidth : 0 } ?? 0
    let rgba = border?.uniformRgba ?? 0
    MacBoxBorder.paintUniform(
      layer, bg: bg & 255 != 0 ? packedCGColor(bg) : nil, radius: radius, width: width,
      border: width > 0 && rgba & 255 != 0 ? packedCGColor(rgba) : nil, curve: curve)
    if let border, !border.uniform {
      if edgeLayers == nil { edgeLayers = MacBorderLayers(border) }
      edgeLayers?.layout(self)
    }
  }
}
