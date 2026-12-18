import AppKit
import QuartzCore

private struct VectorDrawing: Hashable {
  let site: UInt32
  let size: CGSize
  let scale: CGFloat
  let dark: Bool
  let tint: UInt32?
  let system: CGColor?
  let rows: [UInt32?]
}

final class MacVectorStore {
  // Catalogue aliases share geometry and a cache identity, including across different sites.
  fileprivate var records: [UInt32: (site: UInt32, record: VectorRecord)] = [:]
  @MainActor fileprivate private(set) var images: [VectorDrawing: CGImage] = [:]
  @MainActor private var order: [VectorDrawing] = []

  @MainActor fileprivate func remember(_ image: CGImage, for key: VectorDrawing) {
    if order.count == 32 { images.removeValue(forKey: order.removeFirst()) }
    order.append(key)
    images[key] = image
  }

  convenience init() {
    let data =
      Bundle.main.url(forResource: "vectors", withExtension: "bin")
      .flatMap { url in try? Data(contentsOf: url, options: .mappedIfSafe) } ?? Data()
    self.init(data: data)
  }

  init(data: Data) {
    var at = 0
    func readU32() -> UInt32? {
      guard at + 4 <= data.count else { return nil }
      defer { at += 4 }
      return data.withUnsafeBytes {
        UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: at, as: UInt32.self))
      }
    }
    guard let count = readU32() else { return }
    for _ in 0..<count {
      guard let site = readU32(), let rawLen = readU32() else { break }
      let end = at + Int(rawLen)
      if rawLen == 0 {
        guard let target = readU32(), let shared = records[target] else { break }
        records[site] = shared
        continue
      }
      guard end <= data.count else { break }
      if let (rec, decoded) = try? VectorRecord.decode(data, range: at..<end), decoded == end {
        records[site] = (site, rec)
      }
      at = end
    }
  }
}

enum MacVectorRowValue {
  case color(UInt32, UInt32)
  case path(String)
  case metric(CGFloat)
}

final class SceneVectorView: SceneIdentifiedView, MacAccessibilityLeaf {
  private static let noActions: NSDictionary = [
    "transform": NSNull(), "sublayerTransform": NSNull(),
    "fillColor": NSNull(), "strokeColor": NSNull(), "path": NSNull(), "lineWidth": NSNull(),
  ]

  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private var store: MacVectorStore?
  private var record: VectorRecord?
  private var drawing: VectorDrawing?
  private var rootLayer: CALayer?
  private var shapeLayers: [CALayer] = []
  private var rowColors: [(UInt32, UInt32)?] = []
  private var pathWires: [Int: String] = [:]
  private var metricValues: [Int: CGFloat] = [:]
  private var current: (UInt32, UInt32)?
  private var site: UInt32 = 0
  private var label = ""
  var axHidden: Bool = false

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    translatesAutoresizingMaskIntoConstraints = false
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneVectorView programmatically")
  }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }
  override var wantsUpdateLayer: Bool { true }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  private func ensureRootLayer() -> CALayer? {
    if let rootLayer { return rootLayer }
    guard let layer else { return nil }
    let l = CALayer()
    l.anchorPoint = .zero
    l.setValue(Self.noActions, forKey: #keyPath(CALayer.actions))
    layer.addSublayer(l)
    layer.masksToBounds = true
    rootLayer = l
    return l
  }

  private func clearLayers() {
    record = nil
    drawing = nil
    rootLayer?.sublayers = nil
    shapeLayers.removeAll(keepingCapacity: true)
    pathWires.removeAll(keepingCapacity: true)
    metricValues.removeAll(keepingCapacity: true)
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    incarnation &+= 1
    store = nil
    layer?.contents = nil
    rootLayer?.removeFromSuperlayer()
    rootLayer = nil
    axHidden = false
    label = ""
    setAccessibilityLabel(nil)
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
    rowColors.removeAll(keepingCapacity: true)
    clearLayers()
  }

  func configure(
    site: UInt32, store: MacVectorStore, currentLight: UInt32, currentDark: UInt32,
    hasCurrent: Bool, label: String, rowProvider: (UInt32, UInt8) -> MacVectorRowValue?
  ) {
    guard let (id, rec) = store.records[site] else { return }
    if self.store !== store || self.site != id {
      self.store = store
      self.site = id
      clearLayers()
    }
    current = hasCurrent ? (currentLight, currentDark) : nil
    if !rec.boundShapes.isEmpty, record == nil {
      record = rec
      if !isHiddenOrHasHiddenAncestor, let root = ensureRootLayer() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        rebuildLayers(for: rec, in: root)
        CATransaction.commit()
      }
    }
    rowColors = rec.rows.enumerated().map { index, r in
      let value = rowProvider(r.site, r.what)
      if let node = rec.boundShapes[index] {
        applyBound(index, node: node, what: r.what, value: value)
        return nil
      }
      guard case .color(let l, let d) = value else { return nil }
      return (l, d)
    }
    let ax = label.isEmpty ? (rec.label ?? "") : label
    if !self.label.utf8.elementsEqual(ax.utf8) {
      self.label = ax
      setAccessibilityLabel(ax.isEmpty ? nil : ax)
    }
    if (window != nil || record != nil) && !bounds.isEmpty {
      repaint()
    } else {
      needsDisplay = true
    }
  }

  private func applyRadius(_ value: CGFloat, to layer: CAShapeLayer, shape: VectorShape) {
    let box = shape.path.boundingBoxOfPath
    let valid = value > 0 && max(abs(box.midX), abs(box.midY)) + value <= runtimeMaxCoord
    layer.path =
      valid
      ? CGPath(
        ellipseIn: CGRect(
          x: box.midX - value, y: box.midY - value, width: 2 * value, height: 2 * value),
        transform: nil)
      : CGMutablePath()
  }

  private func applyBound(_ index: Int, node: Int, what: UInt8, value: MacVectorRowValue?) {
    guard let shape = record?.nodes[node].shape else { return }
    let layer = shapeLayers.indices.contains(node) ? shapeLayers[node] as? CAShapeLayer : nil
    if layer != nil {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
    }
    defer { if layer != nil { CATransaction.commit() } }
    if what == 3 {
      let wire = if case .path(let w) = value { w } else { "" }
      guard pathWires[node] != wire else { return }
      pathWires[node] = wire
      let path: CGPath =
        if !wire.isEmpty, let data = Data(base64Encoded: wire),
          let decoded = try? VectorRecord.decodeRuntime(data),
          decoded.nodes.count == 1, let decodedShape = decoded.nodes[0].shape
        {
          decodedShape.path
        } else {
          CGMutablePath()
        }
      record?.nodes[node].shape?.path = path
      layer?.path = path
      return
    }
    let metric: CGFloat = if case .metric(let v) = value { v } else { 0 }
    if let prev = metricValues[index], prev == metric || (prev.isNaN && metric.isNaN) { return }
    metricValues[index] = metric
    switch what {
    case 4:
      if let layer { applyRadius(metric, to: layer, shape: shape) }
    case 5:
      let width = metric >= 0 && metric <= runtimeMaxStrokeWidth ? metric : 0
      record?.nodes[node].shape?.width = width
      layer?.lineWidth = width
    case 6:
      record?.nodes[node].shape?.strokeOpacity = metric.isFinite ? min(1, max(0, metric)) : 0
      drawing = nil
    default: break
    }
  }

  private func rebuildLayers(for rec: VectorRecord, in root: CALayer) {
    for node in rec.nodes {
      let l: CALayer =
        node.shape.map { s in
          let shape = CAShapeLayer()
          shape.path = s.path
          shape.fillRule = s.evenOdd ? .evenOdd : .nonZero
          shape.lineWidth = s.width
          shape.lineCap = s.cap == .round ? .round : (s.cap == .square ? .square : .butt)
          shape.lineJoin = s.join == .round ? .round : (s.join == .bevel ? .bevel : .miter)
          shape.miterLimit = s.miter
          if !s.dashes.isEmpty {
            shape.lineDashPattern = s.dashes.map { NSNumber(value: Double($0)) }
            shape.lineDashPhase = s.dashOffset
          }
          shape.setValue(Self.noActions, forKey: #keyPath(CALayer.actions))
          return shape
        } ?? CALayer()
      l.anchorPoint = .zero
      l.opacity = node.opacity
      if let t = node.transform { l.setAffineTransform(t) }
      (node.parent.map { shapeLayers[$0] } ?? root).addSublayer(l)
      shapeLayers.append(l)
    }
    for (index, row) in rec.rows.enumerated() where row.what == 4 {
      if let node = rec.boundShapes[index], let value = metricValues[index],
        shapeLayers.indices.contains(node), let layer = shapeLayers[node] as? CAShapeLayer,
        let shape = rec.nodes[node].shape
      {
        applyRadius(value, to: layer, shape: shape)
      }
    }
  }

  private var rasterScale: CGFloat {
    window.map { macRasterScale(self, $0.backingScaleFactor) } ?? layer?.contentsScale ?? 2.0
  }

  override func updateLayer() { repaint() }

  func repaint() {
    guard let store, !isHiddenOrHasHiddenAncestor, !bounds.isEmpty, let layer else { return }
    let appearance = macViewAppearance(self)
    let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let scale = rasterScale
    let tint = current.map { dark ? $0.1 : $0.0 }
    let rows = rowColors.isEmpty ? [] : rowColors.map { pair in pair.map { dark ? $0.1 : $0.0 } }
    let key = VectorDrawing(
      site: site, size: bounds.size, scale: scale, dark: dark, tint: tint,
      system: tint == nil || rows.contains(nil) ? macLabelInk(appearance) : nil, rows: rows)
    guard key != drawing else { return }
    drawing = key
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    layer.contentsScale = scale
    if record == nil, let image = store.images[key] {
      display(image, on: layer)
      return
    }
    layer.contents = nil
    guard let rec = record ?? store.records[key.site]?.record else { return }
    guard let root = ensureRootLayer() else { return }
    root.bounds = CGRect(origin: .zero, size: key.size)
    root.contentsScale = scale
    root.sublayerTransform = CATransform3DMakeAffineTransform(rec.viewBoxTransform(key.size))
    if shapeLayers.isEmpty { rebuildLayers(for: rec, in: root) }
    func resolve(_ paint: VectorPaint, opacity: CGFloat) -> CGColor? {
      let rgba: UInt32?
      switch paint {
      case .none: return nil
      case .current: rgba = key.tint
      case .color(let l, let d): rgba = dark ? d : l
      case .row(let idx): rgba = key.rows[idx]
      }
      guard let base = rgba.map(packedCGColor) ?? key.system else { return nil }
      return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
    }
    for (node, sub) in zip(rec.nodes, shapeLayers) {
      sub.contentsScale = scale
      guard let s = node.shape, let shape = sub as? CAShapeLayer else { continue }
      shape.fillColor = resolve(s.fill, opacity: s.fillOpacity)
      shape.strokeColor = resolve(s.stroke, opacity: s.strokeOpacity)
    }

    // Keep bound shapes, system ink and fractional geometry live. At most 32 RGBA icons of 64² pixels.
    guard record == nil, key.system == nil, key.rows.count <= 8,
      let w = Int(exactly: key.size.width * scale), let h = Int(exactly: key.size.height * scale),
      (1...64).contains(w), (1...64).contains(h),
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    ctx.translateBy(x: 0, y: CGFloat(h))
    ctx.scaleBy(x: scale, y: -scale)
    root.render(in: ctx)
    guard let image = ctx.makeImage() else { return }
    store.remember(image, for: key)
    display(image, on: layer)
  }

  private func display(_ image: CGImage, on layer: CALayer) {
    layer.contentsGravity = .resize
    layer.contents = image
    rootLayer?.removeFromSuperlayer()
    rootLayer = nil
    shapeLayers.removeAll(keepingCapacity: true)
  }

  override func viewDidHide() {
    super.viewDidHide()
    drawing = nil
    layer?.contents = nil
    rootLayer?.contents = nil
    rootLayer?.sublayers = nil
    rootLayer?.removeFromSuperlayer()
    rootLayer = nil
    shapeLayers.removeAll(keepingCapacity: false)
  }

  override func viewDidUnhide() {
    super.viewDidUnhide()
    repaint()
    if drawing == nil { needsDisplay = true }
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window != nil { needsDisplay = true }
  }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    if window != nil { needsDisplay = true }
  }
  override func layout() {
    super.layout()
    if let drawing, drawing.scale != rasterScale {
      repaint()
    } else if drawing?.size != bounds.size {
      needsDisplay = true
    }
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    if !bounds.isEmpty { needsDisplay = true }
  }
  override func accessibilityRole() -> NSAccessibility.Role? { .image }
  override func isAccessibilityElement() -> Bool { !axHidden && !label.isEmpty }
}
