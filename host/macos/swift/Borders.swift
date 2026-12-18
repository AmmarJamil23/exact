import AppKit
import QuartzCore

func packedNSColor(_ rgba: UInt32) -> NSColor {
  NSColor(
    srgbRed: CGFloat((rgba >> 24) & 255) / 255.0,
    green: CGFloat((rgba >> 16) & 255) / 255.0,
    blue: CGFloat((rgba >> 8) & 255) / 255.0,
    alpha: CGFloat(rgba & 255) / 255.0)
}

func macPaintMatches(_ row: ExactScenePaint?, _ p: ExactScenePaint?) -> Bool {
  guard let row, let p else { return false }
  return row.background_light == p.background_light && row.background_dark == p.background_dark
    && (row.top, row.top_light, row.top_dark) == (p.top, p.top_light, p.top_dark)
    && (row.right, row.right_light, row.right_dark) == (p.right, p.right_light, p.right_dark)
    && (row.bottom, row.bottom_light, row.bottom_dark) == (
      p.bottom, p.bottom_light, p.bottom_dark
    )
    && (row.left, row.left_light, row.left_dark) == (p.left, p.left_light, p.left_dark)
    && row.top_left_x == p.top_left_x && row.top_left_y == p.top_left_y
    && row.top_right_x == p.top_right_x && row.top_right_y == p.top_right_y
    && row.bottom_left_x == p.bottom_left_x && row.bottom_left_y == p.bottom_left_y
    && row.bottom_right_x == p.bottom_right_x && row.bottom_right_y == p.bottom_right_y
}

@MainActor struct MacBoxBorder {
  func matches(_ other: Self) -> Bool {
    widths == other.widths && sideRgba == other.sideRgba && radii.elementsEqual(other.radii, by: ==)
  }

  let widths: [CGFloat]
  let radii: [(CGFloat, CGFloat)]
  let sideRgba: [UInt32]
  let activeSides: [Int]
  let uniformColor: Bool
  let sameRadius: Bool
  let maxRadius: CGFloat
  let uniform: Bool
  var anyRadius: Bool { maxRadius > 0 }

  init(_ p: ExactScenePaint, dark: Bool) {
    widths = [
      CGFloat(max(0, p.top)), CGFloat(max(0, p.right)),
      CGFloat(max(0, p.bottom)), CGFloat(max(0, p.left)),
    ]
    radii = [
      (CGFloat(max(0, p.top_left_x)), CGFloat(max(0, p.top_left_y))),
      (CGFloat(max(0, p.top_right_x)), CGFloat(max(0, p.top_right_y))),
      (CGFloat(max(0, p.bottom_right_x)), CGFloat(max(0, p.bottom_right_y))),
      (CGFloat(max(0, p.bottom_left_x)), CGFloat(max(0, p.bottom_left_y))),
    ]
    sideRgba = [
      dark ? p.top_dark : p.top_light,
      dark ? p.right_dark : p.right_light,
      dark ? p.bottom_dark : p.bottom_light,
      dark ? p.left_dark : p.left_light,
    ]
    let sides = widths.indices.filter { [widths] in widths[$0] > 0 }
    activeSides = sides
    uniformColor = sides.allSatisfy { [sideRgba] in sideRgba[$0] == sideRgba[sides[0]] }
    let radius = radii[0].0
    sameRadius = radii.allSatisfy { $0.0 == radius && $0.1 == radius }
    maxRadius = radii.map { max($0.0, $0.1) }.max() ?? 0
    let width = widths[0]
    uniform = sameRadius && uniformColor && widths.allSatisfy { $0 == width }
  }

  private static let suppressedActions: NSDictionary = [
    "position": NSNull(), "bounds": NSNull(), "frame": NSNull(),
    "backgroundColor": NSNull(), "borderColor": NSNull(), "borderWidth": NSNull(),
    "cornerRadius": NSNull(), "path": NSNull(), "fillColor": NSNull(), "strokeColor": NSNull(),
    "mask": NSNull(), "opacity": NSNull(), "zPosition": NSNull(),
  ]

  static func suppress(_ layer: CALayer) {
    layer.setValue(suppressedActions, forKey: #keyPath(CALayer.actions))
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
    let x1 = x + w
    let y1 = y + h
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

  static func shapeLayer(_ frame: CGRect, scale: CGFloat, path: CGPath) -> CAShapeLayer {
    let shape = CAShapeLayer()
    suppress(shape)
    shape.frame = frame
    shape.contentsScale = scale
    shape.path = path
    return shape
  }

  func outerPath(_ size: CGSize) -> CGPath {
    Self.roundedBoxPath(0, 0, size.width, size.height, radii)
  }

  func draw(on layer: CALayer, bounds: CGRect, scale: CGFloat, layers borderLayers: inout [CALayer])
  {
    let w = bounds.width
    let h = bounds.height
    let (t, rt, b, l) = (widths[0], widths[1], widths[2], widths[3])
    guard !activeSides.isEmpty, w > 0, h > 0 else { return }

    // Fast path 2: square per-side borders (e.g. `border-bottom: 1px solid #e5e5ea`, dividers, tabs).
    if !anyRadius {
      let topH = min(t, max(0, h - b))
      let botH = min(b, max(0, h - t))
      let leftW = min(l, max(0, w - rt))
      let rightW = min(rt, max(0, w - l))
      let midH = max(0, h - topH - botH)
      let rects = [
        CGRect(x: 0, y: 0, width: w, height: topH),
        CGRect(x: w - rightW, y: topH, width: rightW, height: midH),
        CGRect(x: 0, y: h - botH, width: w, height: botH),
        CGRect(x: 0, y: topH, width: leftW, height: midH),
      ]
      for side in activeSides {
        let rgba = sideRgba[side]
        guard (rgba & 255) != 0, rects[side].width > 0, rects[side].height > 0 else { continue }
        let edge = CALayer()
        Self.suppress(edge)
        edge.frame = rects[side]
        edge.backgroundColor = packedNSColor(rgba).cgColor
        edge.contentsScale = scale
        layer.addSublayer(edge)
        borderLayers.append(edge)
      }
      return
    }

    // Full path: rounded per-corner + per-side mitered border ring (matching `apple/swift/Style.swift`).
    let innerRadii: [(CGFloat, CGFloat)] = [
      (max(0, radii[0].0 - l), max(0, radii[0].1 - t)),
      (max(0, radii[1].0 - rt), max(0, radii[1].1 - t)),
      (max(0, radii[2].0 - rt), max(0, radii[2].1 - b)),
      (max(0, radii[3].0 - l), max(0, radii[3].1 - b)),
    ]
    let ring = CGMutablePath()
    ring.addPath(outerPath(bounds.size))
    if w > l + rt && h > t + b {
      ring.addPath(Self.roundedBoxPath(l, t, w - l - rt, h - t - b, innerRadii))
    }
    if uniformColor {
      let rgba = sideRgba[activeSides[0]]
      if (rgba & 255) != 0 {
        let edge = Self.shapeLayer(bounds, scale: scale, path: ring)
        edge.fillRule = .evenOdd
        edge.fillColor = packedNSColor(rgba).cgColor
        layer.addSublayer(edge)
        borderLayers.append(edge)
      }
      return
    }
    let across = max(0.001, l + rt)
    let down = max(0.001, t + b)
    func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
    let fullRect = [pt(0, 0), pt(w, 0), pt(w, h), pt(0, h)]
    let quads: [[CGPoint]] = [
      l + rt == 0 ? fullRect : [pt(0, 0), pt(w, 0), pt(l * w / across, t * w / across)],
      t + b == 0 ? fullRect : [pt(w, 0), pt(w, h), pt(w - rt * h / down, t * h / down)],
      l + rt == 0 ? fullRect : [pt(w, h), pt(0, h), pt(l * w / across, h - b * w / across)],
      t + b == 0 ? fullRect : [pt(0, h), pt(0, 0), pt(l * h / down, t * h / down)],
    ]
    let own: [CGRect] = [
      CGRect(x: 0, y: 0, width: w, height: max(0, h - b)),
      CGRect(x: min(l, w), y: 0, width: max(0, w - l), height: h),
      CGRect(x: 0, y: min(t, h), width: w, height: max(0, h - t)),
      CGRect(x: 0, y: 0, width: max(0, w - rt), height: h),
    ]
    for side in activeSides {
      let rgba = sideRgba[side]
      guard (rgba & 255) != 0 else { continue }
      let g = CGMutablePath()
      g.addLines(between: quads[side])
      g.closeSubpath()
      let clip = own[side]
      let edge = Self.shapeLayer(clip, scale: scale, path: ring)
      edge.bounds = clip
      edge.masksToBounds = true
      edge.fillRule = .evenOdd
      edge.fillColor = packedNSColor(rgba).cgColor
      let wedgeMask = Self.shapeLayer(clip, scale: scale, path: g)
      wedgeMask.bounds = clip
      edge.mask = wedgeMask
      layer.addSublayer(edge)
      borderLayers.append(edge)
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
    for layer in layers { layer.removeFromSuperlayer() }
    layers.removeAll(keepingCapacity: true)
    if let mask, owner?.mask === mask { owner?.mask = nil }
    owner = nil
  }

  func layout(_ view: NSView) {
    guard let layer = view.layer else { return }
    let nextScale = view.window?.backingScaleFactor ?? layer.contentsScale
    guard owner !== layer || bounds != view.bounds || scale != nextScale else { return }
    clear()
    owner = layer
    bounds = view.bounds
    scale = nextScale
    guard !bounds.isEmpty else { return }
    if !border.sameRadius {
      let shape = MacBoxBorder.shapeLayer(bounds, scale: scale, path: border.outerPath(bounds.size))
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
    let background = bg & 255 != 0 ? packedNSColor(bg).cgColor : nil
    if layer.backgroundColor != background { layer.backgroundColor = background }
    var radius = border.map { $0.sameRadius ? $0.maxRadius : 0 } ?? 0
    if clampRadius { radius = min(radius, min(bounds.width, bounds.height) * 0.5) }
    if layer.cornerRadius != radius { layer.cornerRadius = radius }
    if radius > 0 && layer.cornerCurve != curve { layer.cornerCurve = curve }
    let width = border.map { $0.uniform ? $0.widths[0] : 0 } ?? 0
    let rgba = border?.sideRgba[0] ?? 0
    let color = width > 0 && rgba & 255 != 0 ? packedNSColor(rgba).cgColor : nil
    if layer.borderWidth != width { layer.borderWidth = width }
    if layer.borderColor != color { layer.borderColor = color }
    if let border, !border.uniform {
      if edgeLayers == nil { edgeLayers = MacBorderLayers(border) }
      edgeLayers?.layout(self)
    }
  }
}
