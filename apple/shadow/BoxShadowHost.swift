import ObjectiveC
import UIKit

/// Opt-in UIKit multi-layer & `inset` `box-shadow` presenter (`P9` opt-in link unit,
/// `P12` session-scoped via associated object on `SessionView`, `LLP 1258.003` D2).
@MainActor
final class BoxShadowHost {
  private struct Carriers {
    var outer: [CALayer] = []
    var inset: [CALayer] = []
    var wire = ""
    var outerSpecs: [ShadowLayer] = []
    var insetSpecs: [ShadowLayer] = []
    var size = CGSize(width: -1, height: -1)
    var baseCorner: CGFloat = -1
    var dark = false, painted = false, insetPainted = false
  }

  private var entries: [UInt32: Carriers] = [:]
  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())

  static func attached(to view: SessionView) -> BoxShadowHost? {
    objc_getAssociatedObject(view, key) as? BoxShadowHost
  }
  static func ensure(on view: SessionView) -> BoxShadowHost {
    if let existing = attached(to: view) { return existing }
    let host = BoxShadowHost()
    objc_setAssociatedObject(view, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }
  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    for entry in host.entries.values {
      for l in entry.outer { l.removeFromSuperlayer() }
      for l in entry.inset { l.removeFromSuperlayer() }
    }
    host.entries.removeAll()
    objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func sync(_ id: UInt32, on session: SessionView, verified: Bool = false) {
    guard let snapshot = session.snapshot, let node = snapshot.node(id),
      verified || (snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil)
    else {
      retire(id)
      return
    }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.boxshadow.rawValue, UInt64(id), $0)
    }
    var entry = entries[id] ?? Carriers()
    let wireChanged = !entry.painted || entry.wire != wire
    if wireChanged {
      guard let parsed = ShadowWire.decode(wire), !parsed.isEmpty else {
        retire(id)
        return
      }
      entry.wire = wire
      entry.outerSpecs.removeAll(keepingCapacity: true)
      entry.insetSpecs.removeAll(keepingCapacity: true)
      for spec in parsed {
        if spec.inset { entry.insetSpecs.append(spec) } else { entry.outerSpecs.append(spec) }
      }
      entry.insetPainted = false
    }

    let paintLayer = session.layers[id]
    let targetView = session.views[id]
    let targetHostLayer: CALayer? = paintLayer ?? targetView?.layer
    while entry.outer.count > entry.outerSpecs.count {
      entry.outer.removeLast().removeFromSuperlayer()
    }
    while entry.outer.count < entry.outerSpecs.count {
      let l = CALayer()
      suppressLayerActions(l)
      (l.backgroundColor, l.masksToBounds) = (nil, false)
      if let owner = targetHostLayer {
        l.opacity = owner.opacity
        if let fade = owner.animation(forKey: "exact.opacity") {
          l.add(fade, forKey: "exact.opacity")
        }
      }
      entry.outer.append(l)
    }
    while entry.inset.count > entry.insetSpecs.count {
      entry.inset.removeLast().removeFromSuperlayer()
    }
    while entry.inset.count < entry.insetSpecs.count {
      let l = CALayer()
      suppressLayerActions(l)
      (l.masksToBounds, l.cornerCurve) = (true, .continuous)
      entry.inset.append(l)
    }

    let placement = session.placement(id)
    let frame = placement?.1 ?? node.frame
    let dark = (targetView ?? placement?.0 ?? session).traitCollection.userInterfaceStyle == .dark
    let paint: ExactScenePaint? = snapshot.row(id, .paint)
    let baseCorner: CGFloat =
      paint.map {
        max(
          CGFloat(max(0, $0.top_left_x)), CGFloat(max(0, $0.top_right_x)),
          CGFloat(max(0, $0.bottom_right_x)), CGFloat(max(0, $0.bottom_left_x)))
      } ?? 0
    let sizeChanged = wireChanged || entry.size != frame.size
    let geometryChanged = sizeChanged || entry.baseCorner != baseCorner
    let colorChanged = wireChanged || entry.dark != dark
    let z = targetHostLayer?.zPosition ?? 0
    let targetTransform = targetHostLayer?.transform

    // Render outer layers in reverse authored order so layer 0 paints topmost behind the box.
    for (idx, spec) in entry.outerSpecs.reversed().enumerated() {
      let layer = entry.outer[idx]
      session.frameLayer(layer, frame)
      if let targetTransform, !CATransform3DEqualToTransform(layer.transform, targetTransform) {
        layer.transform = targetTransform
      }
      if layer.zPosition != z { layer.zPosition = z }
      if colorChanged {
        let rgba = dark ? spec.darkRgba : spec.lightRgba
        layer.shadowColor = Self.opaqueColor(rgba)
        layer.shadowOpacity = Float(rgba & 255) / 255
      }
      if wireChanged {
        layer.shadowOffset = CGSize(width: CGFloat(spec.offsetX), height: CGFloat(spec.offsetY))
        layer.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
      }
      if geometryChanged {
        let spread = CGFloat(spec.spread)
        let shadowBounds = CGRect(origin: .zero, size: frame.size).insetBy(dx: -spread, dy: -spread)
        let corner = Self.clampedCorner(baseCorner, shadowBounds.size, spread)
        layer.shadowPath =
          corner <= 0 && shadowBounds.width > 0 && shadowBounds.height > 0
          ? CGPath(rect: shadowBounds, transform: nil)
          : UIBezierPath(roundedRect: shadowBounds, cornerRadius: corner).cgPath
      }
      if let paintLayer, let parent = paintLayer.superlayer {
        session.placeLayer(layer, below: paintLayer, in: parent)
      } else if let targetView, let parent = targetView.layer.superlayer {
        session.placeLayer(layer, below: targetView.layer, in: parent)
      } else if let target = placement?.0, layer.superlayer !== target.layer {
        target.layer.insertSublayer(layer, at: 0)
      }
    }

    // Keep inset carriers in authored order so the first inset paints on top, even after reuse.
    if let hostLayer = targetHostLayer, !entry.insetSpecs.isEmpty {
      let initInset = !entry.insetPainted
      let localBounds = CGRect(origin: .zero, size: frame.size)
      let clampedBase = Self.clampedCorner(baseCorner, localBounds.size, 0)
      for (layer, spec) in zip(entry.inset, entry.insetSpecs) {
        if sizeChanged || initInset { layer.frame = localBounds }
        if geometryChanged || initInset { layer.cornerRadius = clampedBase }
        if colorChanged || initInset {
          let rgba = dark ? spec.darkRgba : spec.lightRgba
          layer.shadowColor = Self.opaqueColor(rgba)
          layer.shadowOpacity = Float(rgba & 255) / 255
        }
        if wireChanged || initInset {
          layer.shadowOffset = CGSize(width: CGFloat(spec.offsetX), height: CGFloat(spec.offsetY))
          layer.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
        }
        if geometryChanged || initInset {
          let spread = CGFloat(spec.spread)
          let pad = max(CGFloat(spec.blur) * 2 + abs(spread) + 16, 32)
          let outerRect = localBounds.insetBy(
            dx: -pad - abs(CGFloat(spec.offsetX)), dy: -pad - abs(CGFloat(spec.offsetY)))
          let cutoutRect = localBounds.insetBy(dx: spread, dy: spread)
          // Only cast the shadow: Core Animation uses nonzero winding for shadowPath.
          let path = UIBezierPath(rect: outerRect)
          if !cutoutRect.isEmpty {
            let corner = max(
              0, min(clampedBase - spread, min(cutoutRect.width, cutoutRect.height) * 0.5))
            path.append(UIBezierPath(roundedRect: cutoutRect, cornerRadius: corner).reversing())
          }
          layer.shadowPath = path.cgPath
        }
        if layer.superlayer !== hostLayer { hostLayer.insertSublayer(layer, at: 0) }
      }
      entry.insetPainted = true
    } else {
      for l in entry.inset { l.removeFromSuperlayer() }
      entry.insetPainted = false
    }

    (entry.size, entry.baseCorner, entry.dark, entry.painted) = (frame.size, baseCorner, dark, true)
    entries[id] = entry
  }

  func outerLayers(for id: UInt32) -> [CALayer] { entries[id]?.outer ?? [] }
  func syncTransform(_ transform: CATransform3D, for id: UInt32) {
    for layer in outerLayers(for: id) { layer.transform = transform }
  }
  func retire(_ id: UInt32) {
    guard !entries.isEmpty, let entry = entries.removeValue(forKey: id) else { return }
    for l in entry.outer { l.removeFromSuperlayer() }
    for l in entry.inset { l.removeFromSuperlayer() }
  }
  func refreshAppearance(on session: SessionView) {
    guard !entries.isEmpty else { return }
    for id in Array(entries.keys) { sync(id, on: session) }
  }
  private static func opaqueColor(_ rgba: UInt32) -> CGColor {
    CGColor(
      srgbRed: CGFloat((rgba >> 24) & 255) / 255, green: CGFloat((rgba >> 16) & 255) / 255,
      blue: CGFloat((rgba >> 8) & 255) / 255, alpha: 1)
  }
  private static func clampedCorner(_ base: CGFloat, _ size: CGSize, _ spread: CGFloat) -> CGFloat {
    base <= 0 ? 0 : min(max(0, base + spread), min(size.width, size.height) * 0.5)
  }
}

extension SessionView {
  func syncBoxShadow(_ id: UInt32) {
    if let snapshot, snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil {
      BoxShadowHost.ensure(on: self).sync(id, on: self, verified: true)
    } else {
      BoxShadowHost.attached(to: self)?.retire(id)
    }
  }
  func retireBoxShadow(_ id: UInt32) { BoxShadowHost.attached(to: self)?.retire(id) }
  func refreshBoxShadowAppearance() {
    BoxShadowHost.attached(to: self)?.refreshAppearance(on: self)
  }
  func syncBoxShadowTransform(_ id: UInt32, _ transform: CATransform3D) {
    BoxShadowHost.attached(to: self)?.syncTransform(transform, for: id)
  }
  func detachBoxShadowHost() { BoxShadowHost.detach(from: self) }
}
