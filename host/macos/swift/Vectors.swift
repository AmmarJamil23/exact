import AppKit
import QuartzCore

private struct VectorDrawing: Hashable {
  let site: UInt32
  let size: CGSize
  let scale: CGFloat
  let dark: Bool
  let tint: UInt32?
  let system: CGColor?
  let rows: [UInt32]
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
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private var store: MacVectorStore?
  private var record: VectorRecord?
  private var drawing: VectorDrawing?
  private let rootLayer = CALayer()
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
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
    rootLayer.anchorPoint = .zero
    rootLayer.actions = ["transform": NSNull(), "sublayerTransform": NSNull()]
    layer?.addSublayer(rootLayer)
    layer?.masksToBounds = true
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneVectorView programmatically")
  }

  override var isFlipped: Bool { true }
  override var isOpaque: Bool { false }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  private func clearLayers() {
    record = nil
    drawing = nil
    rootLayer.sublayers = nil
    shapeLayers.removeAll(keepingCapacity: true)
    pathWires.removeAll(keepingCapacity: true)
    metricValues.removeAll(keepingCapacity: true)
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    incarnation &+= 1
    store = nil
    rootLayer.contents = nil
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
      setAccessibilityRole(.image)
    }
    current = hasCurrent ? (currentLight, currentDark) : nil
    if !rec.boundShapes.isEmpty, record == nil {
      record = rec
      rebuildLayers(for: rec)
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
    repaint()
  }

  private func applyBound(_ index: Int, node: Int, what: UInt8, value: MacVectorRowValue?) {
    guard shapeLayers.indices.contains(node), let layer = shapeLayers[node] as? CAShapeLayer,
      let shape = record?.nodes[node].shape
    else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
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
      layer.path = path
      return
    }
    let metric: CGFloat = if case .metric(let v) = value { v } else { 0 }
    if let prev = metricValues[index], prev == metric || (prev.isNaN && metric.isNaN) { return }
    metricValues[index] = metric
    switch what {
    case 4:
      let box = shape.path.boundingBoxOfPath
      let valid = metric > 0 && max(abs(box.midX), abs(box.midY)) + metric <= runtimeMaxCoord
      layer.path =
        valid
        ? CGPath(
          ellipseIn: CGRect(
            x: box.midX - metric, y: box.midY - metric, width: 2 * metric, height: 2 * metric),
          transform: nil)
        : CGMutablePath()
    case 5:
      let width = metric >= 0 && metric <= runtimeMaxStrokeWidth ? metric : 0
      record?.nodes[node].shape?.width = width
      layer.lineWidth = width
    case 6:
      record?.nodes[node].shape?.strokeOpacity = metric.isFinite ? min(1, max(0, metric)) : 0
      drawing = nil
    default: break
    }
  }

  private func rebuildLayers(for rec: VectorRecord) {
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
          shape.actions = [
            "fillColor": NSNull(), "strokeColor": NSNull(), "path": NSNull(), "lineWidth": NSNull(),
          ]
          return shape
        } ?? CALayer()
      l.anchorPoint = .zero
      l.opacity = node.opacity
      if let t = node.transform { l.setAffineTransform(t) }
      (node.parent.map { shapeLayers[$0] } ?? rootLayer).addSublayer(l)
      shapeLayers.append(l)
    }
  }

  func repaint() {
    guard let store, !bounds.isEmpty else { return }
    let appearance = macViewAppearance(self)
    let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let scale = window?.backingScaleFactor ?? rootLayer.contentsScale
    let tint = current.map { dark ? $0.1 : $0.0 }
    let key = VectorDrawing(
      site: site, size: bounds.size, scale: scale, dark: dark, tint: tint,
      system: tint == nil ? macLabelInk(appearance) : nil,
      rows: rowColors.map { pair in pair.map { dark ? $0.1 : $0.0 } ?? 0 })
    guard key != drawing else { return }
    drawing = key
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    rootLayer.bounds = CGRect(origin: .zero, size: key.size)
    rootLayer.contentsScale = scale
    if record == nil, let image = store.images[key] {
      display(image)
      return
    }
    rootLayer.contents = nil
    guard let rec = record ?? store.records[key.site]?.record else { return }
    let ink = key.system ?? packedNSColor(key.tint!).cgColor
    rootLayer.sublayerTransform = CATransform3DMakeAffineTransform(rec.viewBoxTransform(key.size))
    if shapeLayers.isEmpty { rebuildLayers(for: rec) }
    func resolve(_ paint: VectorPaint, opacity: CGFloat) -> CGColor? {
      let base: CGColor
      switch paint {
      case .none: return nil
      case .current: base = ink
      case .color(let l, let d): base = packedNSColor(dark ? d : l).cgColor
      case .row(let idx) where key.rows[idx] & 255 != 0:
        base = packedNSColor(key.rows[idx]).cgColor
      case .row: return nil
      }
      return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
    }
    for (node, layer) in zip(rec.nodes, shapeLayers) {
      layer.contentsScale = scale
      guard let s = node.shape, let shape = layer as? CAShapeLayer else { continue }
      shape.fillColor = resolve(s.fill, opacity: s.fillOpacity)
      shape.strokeColor = resolve(s.stroke, opacity: s.strokeOpacity)
    }

    // Keep bound shapes, system ink and fractional geometry live. At most 32 RGBA icons of 64² pixels.
    guard record == nil, tint != nil, key.rows.count <= 8,
      let w = Int(exactly: key.size.width * scale), let h = Int(exactly: key.size.height * scale),
      (1...64).contains(w), (1...64).contains(h),
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    ctx.translateBy(x: 0, y: CGFloat(h))
    ctx.scaleBy(x: scale, y: -scale)
    rootLayer.render(in: ctx)
    guard let image = ctx.makeImage() else { return }
    store.remember(image, for: key)
    display(image)
  }

  private func display(_ image: CGImage) {
    rootLayer.contents = image
    rootLayer.sublayers = nil
    shapeLayers.removeAll(keepingCapacity: true)
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    repaint()
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    repaint()
  }

  override func layout() {
    super.layout()
    if drawing?.size != bounds.size { repaint() }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    repaint()
  }

  override func isAccessibilityElement() -> Bool {
    !axHidden && !(accessibilityLabel() ?? "").isEmpty
  }
}
