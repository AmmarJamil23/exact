import AppKit
import QuartzCore

/// Native macOS AppKit `CAShapeLayer` vector view reusing `VectorRecord` verbatim (`LLP 1252` Slice 1c).
/// Never parses SVG at runtime; reads baked `Resources/vectors.bin` once per session (`P12`).
final class MacVectorStore {
  private var records: [UInt32: VectorRecord] = [:]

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
      let length = Int(rawLen)
      if length == 0 {
        guard let targetSite = readU32(), let shared = records[targetSite] else { break }
        records[site] = shared
        continue
      }
      guard at + length <= data.count else { break }
      if let (rec, end) = try? VectorRecord.decode(data, range: at..<(at + length)),
        end == at + length
      {
        records[site] = rec
      }
      at += length
    }
  }

  func record(forSite site: UInt32) -> VectorRecord? {
    records[site]
  }
}

enum MacVectorRowValue {
  case color(UInt32, UInt32)
  case path(String)
  case metric(CGFloat)
}

final class SceneVectorView: NSView, MacAccessibilityLeaf {
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private var record: VectorRecord?
  private let rootLayer = CALayer()
  private var shapeLayers: [CALayer] = []
  private var rowColors: [(UInt32, UInt32)?] = []
  private var pathWires: [Int: String] = [:]
  private var metricValues: [Int: CGFloat] = [:]
  private var currentColorLight: UInt32 = 0x0000_00ff
  private var currentColorDark: UInt32 = 0xffff_ffff
  private var hasAuthoredCurrent = false
  private var lastSite: UInt32 = UInt32.max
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

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    incarnation &+= 1
    lastSite = UInt32.max
    record = nil
    axHidden = false
    setAccessibilityLabel(nil)
    setAccessibilityIdentifier("")
    appearance = nil
    for sub in rootLayer.sublayers ?? [] { sub.removeFromSuperlayer() }
    shapeLayers.removeAll(keepingCapacity: true)
    rowColors.removeAll(keepingCapacity: true)
    pathWires.removeAll(keepingCapacity: true)
    metricValues.removeAll(keepingCapacity: true)
  }

  func configure(
    site: UInt32, store: MacVectorStore, currentLight: UInt32, currentDark: UInt32,
    hasCurrent: Bool, label: String, rowProvider: (UInt32, UInt8) -> MacVectorRowValue?
  ) {
    self.currentColorLight = currentLight
    self.currentColorDark = currentDark
    self.hasAuthoredCurrent = hasCurrent
    if let rec = store.record(forSite: site) {
      if site != lastSite || record == nil {
        lastSite = site
        record = rec
        pathWires.removeAll(keepingCapacity: true)
        metricValues.removeAll(keepingCapacity: true)
        rebuildLayers(for: rec)
      }
      var nextRows: [(UInt32, UInt32)?] = []
      nextRows.reserveCapacity(rec.rows.count)
      for (index, r) in rec.rows.enumerated() {
        if let node = rec.boundShapes[index] {
          nextRows.append(nil)
          switch rowProvider(r.site, r.what) {
          case .path(let wire):
            setPath(node, wire: wire)
          case .metric(let value):
            setMetric(index, node: node, what: r.what, value: value)
          case .color, nil:
            if r.what == 3 {
              setPath(node, wire: "")
            } else {
              setMetric(index, node: node, what: r.what, value: 0)
            }
          }
        } else if case .color(let l, let d) = rowProvider(r.site, r.what) {
          nextRows.append((l, d))
        } else {
          nextRows.append(nil)
        }
      }
      rowColors = nextRows
      let ax = label.isEmpty ? (rec.label ?? "") : label
      setAccessibilityLabel(ax.isEmpty ? nil : ax)
      setAccessibilityRole(.image)
      repaint()
      updateTransform()
    }
  }

  private func setPath(_ node: Int, wire: String) {
    guard shapeLayers.indices.contains(node), let layer = shapeLayers[node] as? CAShapeLayer,
      pathWires[node] != wire
    else { return }
    pathWires[node] = wire
    let path: CGPath
    if !wire.isEmpty, let data = Data(base64Encoded: wire),
      let decoded = try? VectorRecord.decodeRuntime(data),
      decoded.nodes.count == 1, let shape = decoded.nodes[0].shape
    {
      path = shape.path
    } else {
      path = CGMutablePath()
    }
    record?.nodes[node].shape?.path = path
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    layer.path = path
    CATransaction.commit()
  }

  private func setMetric(_ index: Int, node: Int, what: UInt8, value: CGFloat) {
    guard shapeLayers.indices.contains(node), let layer = shapeLayers[node] as? CAShapeLayer,
      let shape = record?.nodes[node].shape
    else { return }
    if let prev = metricValues[index], prev == value || (prev.isNaN && value.isNaN) {
      return
    }
    metricValues[index] = value
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    switch what {
    case 4:
      let box = shape.path.boundingBoxOfPath
      if value > 0 && max(abs(box.midX), abs(box.midY)) + value <= runtimeMaxCoord {
        let rect = CGRect(
          x: box.midX - value, y: box.midY - value, width: 2 * value, height: 2 * value)
        layer.path = CGPath(ellipseIn: rect, transform: nil)
      } else {
        layer.path = CGMutablePath()
      }
    case 5:
      let width = value >= 0 && value <= runtimeMaxStrokeWidth ? value : 0
      record?.nodes[node].shape?.width = width
      layer.lineWidth = width
    case 6:
      let opacity = value.isFinite ? min(1, max(0, value)) : 0
      record?.nodes[node].shape?.strokeOpacity = opacity
    default: break
    }
  }

  private func rebuildLayers(for rec: VectorRecord) {
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    for sub in rootLayer.sublayers ?? [] { sub.removeFromSuperlayer() }
    shapeLayers.removeAll(keepingCapacity: true)
    for node in rec.nodes {
      let l: CALayer
      if let s = node.shape {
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
        l = shape
      } else {
        l = CALayer()
      }
      l.contentsScale = rootLayer.contentsScale
      l.anchorPoint = .zero
      l.opacity = node.opacity
      if let t = node.transform { l.setAffineTransform(t) }
      (node.parent.map { shapeLayers[$0] } ?? rootLayer).addSublayer(l)
      shapeLayers.append(l)
    }
  }

  func repaint() {
    guard let rec = record else { return }
    let drawing = macViewAppearance(self)
    let dark = drawing.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    let current =
      hasAuthoredCurrent
      ? packedNSColor(dark ? currentColorDark : currentColorLight).cgColor : macLabelInk(drawing)
    func resolve(_ paint: VectorPaint, opacity: CGFloat) -> CGColor? {
      switch paint {
      case .none:
        return nil
      case .current:
        return opacity < 0.999 ? current.copy(alpha: current.alpha * opacity) : current
      case .color(let l, let d):
        let base = packedNSColor(dark ? d : l).cgColor
        return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
      case .row(let idx):
        guard idx < rowColors.count, let pair = rowColors[idx] else { return nil }
        let rgba = dark ? pair.1 : pair.0
        guard (rgba & 255) != 0 else { return nil }
        let base = packedNSColor(rgba).cgColor
        return opacity < 0.999 ? base.copy(alpha: base.alpha * opacity) : base
      }
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for (node, layer) in zip(rec.nodes, shapeLayers) {
      guard let s = node.shape, let shape = layer as? CAShapeLayer else { continue }
      shape.fillColor = resolve(s.fill, opacity: s.fillOpacity)
      shape.strokeColor = resolve(s.stroke, opacity: s.strokeOpacity)
    }
    CATransaction.commit()
  }

  private func updateTransform() {
    guard let rec = record, bounds.width > 0, bounds.height > 0 else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    rootLayer.setAffineTransform(rec.viewBoxTransform(bounds.size))
    CATransaction.commit()
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    updateDisplayScale()
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    updateDisplayScale()
  }

  private func updateDisplayScale() {
    guard let window else { return }
    let scale = macRasterScale(self, window.backingScaleFactor)
    guard scale != rootLayer.contentsScale else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    rootLayer.contentsScale = scale
    for layer in shapeLayers { layer.contentsScale = scale }
    CATransaction.commit()
  }

  override func layout() {
    super.layout()
    updateDisplayScale()
    updateTransform()
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    repaint()
  }

  override func isAccessibilityElement() -> Bool {
    !axHidden && !(accessibilityLabel() ?? "").isEmpty
  }
}
