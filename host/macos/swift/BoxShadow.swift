import AppKit
import Foundation
import QuartzCore

/// Non-interactive layer-backed AppKit carrier for one outer `box-shadow` layer (`LLP 1258.003` D2).
/// Hosted as a sibling `NSView` directly behind its target view so both AppKit's live compositor
/// and `cacheDisplay` snapshots render multi-layer outer shadows unclipped by `overflow="hidden"`.
@MainActor
private final class MacOuterShadowView: NSView {
  struct Spec: Equatable {
    let packedRgba: UInt32
    let offset: CGSize
    let radius, corner: CGFloat
    let rect: CGRect
  }

  weak var shadowHost: MacBoxShadowHost?
  var spec: Spec?
  private var renderedKey: MacBoxShadowHost.OuterImageKey?
  private var renderedCenter = CGRect(x: 0, y: 0, width: 1, height: 1)

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layerContentsRedrawPolicy = .onSetNeedsDisplay
    layer?.actions = macNoAnimActions
    layer?.masksToBounds = false
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create MacOuterShadowView programmatically")
  }

  override var isFlipped: Bool { true }
  override var wantsUpdateLayer: Bool { true }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  func update(_ next: Spec) {
    guard spec != next else { return }
    spec = next
    renderedKey = nil
    needsDisplay = true
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    if renderedKey?.scale != (window?.backingScaleFactor ?? 2.0) {
      renderedKey = nil
      needsDisplay = true
    }
  }

  override func updateLayer() {
    guard let layer else { return }
    guard let spec, (spec.packedRgba & 0xff) > 0,
      bounds.width > 0, bounds.height > 0, spec.rect.width > 0, spec.rect.height > 0
    else {
      (layer.contents, renderedKey) = (nil, nil)
      return
    }
    let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
    let space = macWindowRGBSpace(window)
    let (padX, padY) = (spec.rect.minX, spec.rect.minY)
    let blurPad = ceil(spec.radius * 4.0) + 4.0
    let capX = ceil(max(0, padX) + spec.corner + blurPad + abs(spec.offset.width))
    let capY = ceil(max(0, padY) + spec.corner + blurPad + abs(spec.offset.height))
    let canSlice =
      padX >= 0 && padY >= 0 && abs((bounds.width - spec.rect.maxX) - padX) < 1e-4
      && abs((bounds.height - spec.rect.maxY) - padY) < 1e-4
      && abs(bounds.width * scale - (bounds.width * scale).rounded()) < 1e-4
      && abs(bounds.height * scale - (bounds.height * scale).rounded()) < 1e-4
    let (sliceX, sliceY) = (
      canSlice && bounds.width > 2 * capX + 2, canSlice && bounds.height > 2 * capY + 2
    )
    let (sw, sh) = (sliceX ? 2 * capX + 2 : bounds.width, sliceY ? 2 * capY + 2 : bounds.height)
    let sRect = CGRect(x: padX, y: padY, width: sw - 2 * padX, height: sh - 2 * padY)
    let flippedParent = superview?.isFlipped == true
    let key = MacBoxShadowHost.OuterImageKey(
      width: sw, height: sh, scale: scale,
      ox: spec.offset.width, oy: spec.offset.height, radius: spec.radius,
      rx: sRect.minX, ry: sRect.minY, rw: sRect.width, rh: sRect.height,
      corner: spec.corner, packedRgba: spec.packedRgba, flippedParent: flippedParent, space: space)
    let center = CGRect(
      x: sliceX ? capX / sw : 0, y: sliceY ? capY / sh : 0,
      width: sliceX ? 2 / sw : 1, height: sliceY ? 2 / sh : 1)
    if renderedKey == key && renderedCenter == center && layer.contents != nil { return }
    let draw: () -> CGImage? = {
      let (pw, ph) = (max(1, Int(ceil(sw * scale))), max(1, Int(ceil(sh * scale))))
      guard
        let ctx = CGContext(
          data: nil, width: pw, height: ph, bitsPerComponent: 8, bytesPerRow: 0, space: space,
          bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue
            | CGBitmapInfo.byteOrder32Little.rawValue)
      else { return nil }
      let rgba = macPackedRGBA(spec.packedRgba)
      let color = CGColor(srgbRed: rgba.r, green: rgba.g, blue: rgba.b, alpha: 1.0)
      ctx.translateBy(x: 0, y: CGFloat(ph))
      ctx.scaleBy(x: scale, y: -scale)
      let ySign: CGFloat = flippedParent ? 1.0 : -1.0
      ctx.setShadow(
        offset: CGSize(
          width: spec.offset.width * scale, height: ySign * spec.offset.height * scale),
        blur: spec.radius * 2.0 * scale, color: color.copy(alpha: rgba.a) ?? color)
      let path = CGPath(
        roundedRect: sRect, cornerWidth: spec.corner, cornerHeight: spec.corner, transform: nil)
      let outerClip = CGMutablePath()
      outerClip.addRect(CGRect(x: 0, y: 0, width: sw, height: sh))
      outerClip.addPath(path)
      ctx.addPath(outerClip)
      ctx.clip(using: .evenOdd)
      ctx.addPath(path)
      ctx.setFillColor(color)
      ctx.fillPath()
      return ctx.makeImage()
    }
    let image = shadowHost?.imageCache.image(for: key, draw) ?? draw()
    (renderedKey, renderedCenter) = (key, center)
    layer.contentsScale = scale
    layer.contentsGravity = (sliceX || sliceY) ? .resize : .bottomLeft
    layer.contentsCenter = center
    layer.contents = image
  }
}

/// Opt-in macOS multi-layer & `inset` `box-shadow` presenter (`LLP 1258.003` D2, `P9`, `P12`).
///
/// Decodes `Table::BoxShadow` via schema-generated `ShadowWire.decode(...)`:
/// - Outer layers render as sibling `MacOuterShadowView`s placed directly behind the target view
///   inside its superview (so `masksToBounds` / corner-clip masks on the target never clip outer
///   shadows, and AppKit `cacheDisplay` captures them identically to live rendering), in reverse
///   authored order so layer 0 is topmost.
/// - Inset layers render inside the target view's layer above its background fill and below
///   borders/children, masked to the inner rounded rect via an even-odd inverse `CAShapeLayer`.
@MainActor
final class MacBoxShadowHost {
  fileprivate struct OuterImageKey: Hashable {
    let width, height, scale, ox, oy, radius, rx, ry, rw, rh, corner: CGFloat
    let packedRgba: UInt32
    let flippedParent: Bool
    let space: CGColorSpace
  }

  private struct SyncKey: Equatable {
    let wire: String
    let dark: Bool
    let frame: CGRect
    let boundsSize: CGSize
    let alpha, zPosition, baseCorner: CGFloat
    let parentId, layerId: ObjectIdentifier?
  }

  private struct Carriers {
    var outer: [MacOuterShadowView] = []
    var inset: [CAShapeLayer] = []
    var outerSpecs: [ShadowLayer] = []
    var insetSpecs: [ShadowLayer] = []
    var lastKey: SyncKey?
  }

  fileprivate let imageCache = MacImageClockCache<OuterImageKey>(
    entryLimit: 32, byteLimit: 4 * 1024 * 1024, smallEntryBytes: 1024 * 1024,
    maxEntryBytes: 1024 * 1024)
  private var entries: [UInt32: Carriers] = [:]

  /// Returns the ordered outer shadow carrier views owned by `id`, if any (`Applier` z-ordering).
  func outerCarriers(for id: UInt32) -> [NSView] {
    entries.isEmpty ? [] : (entries[id]?.outer ?? [])
  }

  func sync(_ view: NSView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView) {
    guard snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil else {
      retire(id)
      return
    }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.boxshadow.rawValue, UInt64(id), $0)
    }
    guard !wire.isEmpty else {
      retire(id)
      return
    }
    let paint: ExactScenePaint? = snapshot.row(id, .paint)
    let isDark = host.isDarkAppearance
    let (targetLayer, parentView) = (view.layer, view.superview)
    let (frame, boundsSize, alpha) = (view.frame, view.bounds.size, view.alphaValue)
    let zPos = targetLayer?.zPosition ?? 0
    let baseCorner =
      paint.map {
        CGFloat(max(0, $0.top_left_x, $0.top_right_x, $0.bottom_right_x, $0.bottom_left_x))
      } ?? 0
    let key = SyncKey(
      wire: wire, dark: isDark, frame: frame, boundsSize: boundsSize, alpha: alpha,
      zPosition: zPos, baseCorner: baseCorner, parentId: parentView.map(ObjectIdentifier.init),
      layerId: targetLayer.map(ObjectIdentifier.init))

    if var existing = entries[id], let prev = existing.lastKey {
      let outerMounted =
        parentView == nil || existing.outer.allSatisfy { $0.superview === parentView }
      let insetMounted =
        targetLayer == nil || existing.inset.allSatisfy { $0.superlayer === targetLayer }
      if prev == key && outerMounted && insetMounted { return }
      if prev.wire == key.wire && prev.dark == key.dark && prev.frame.size == key.frame.size
        && prev.boundsSize == key.boundsSize && prev.baseCorner == key.baseCorner
        && prev.parentId == key.parentId && prev.layerId == key.layerId
        && outerMounted && insetMounted && existing.outer.count == existing.outerSpecs.count
      {
        let (dx, dy) = (frame.minX - prev.frame.minX, frame.minY - prev.frame.minY)
        for carrier in existing.outer {
          if dx != 0 || dy != 0 {
            carrier.setFrameOrigin(NSPoint(x: carrier.frame.minX + dx, y: carrier.frame.minY + dy))
          }
          if carrier.alphaValue != alpha { carrier.alphaValue = alpha }
          if let layer = carrier.layer, layer.zPosition != zPos { layer.zPosition = zPos }
        }
        existing.lastKey = key
        entries[id] = existing
        return
      }
    }

    var entry = entries[id] ?? Carriers()
    let outerSpecs: [ShadowLayer]
    let insetSpecs: [ShadowLayer]
    if entry.lastKey?.wire == wire {
      outerSpecs = entry.outerSpecs
      insetSpecs = entry.insetSpecs
    } else {
      guard let parsed = ShadowWire.decode(wire), !parsed.isEmpty else {
        retire(id)
        return
      }
      outerSpecs = parsed.filter { !$0.inset }
      insetSpecs = parsed.filter { $0.inset }
      entry.outerSpecs = outerSpecs
      entry.insetSpecs = insetSpecs
    }

    while entry.outer.count > outerSpecs.count {
      entry.outer.removeLast().removeFromSuperview()
    }
    while entry.outer.count < outerSpecs.count {
      let carrier = MacOuterShadowView(frame: .zero)
      carrier.shadowHost = self
      entry.outer.append(carrier)
    }
    while entry.inset.count > insetSpecs.count {
      entry.inset.removeLast().removeFromSuperlayer()
    }
    while entry.inset.count < insetSpecs.count {
      let l = CAShapeLayer()
      l.actions = macNoAnimActions
      entry.inset.append(l)
    }

    // Outer shadow carriers live as sibling `NSView`s directly behind `view` inside `parentView`
    // so `overflow="hidden"` (`masksToBounds = true`) on `view` never clips outer shadows.
    if let targetLayer, let parentView, !outerSpecs.isEmpty {
      for (idx, spec) in outerSpecs.reversed().enumerated() {
        let carrier = entry.outer[idx]
        if carrier.alphaValue != alpha { carrier.alphaValue = alpha }
        let (spread, blur, ox, oy) = (
          CGFloat(spec.spread), CGFloat(max(0, spec.blur)),
          CGFloat(spec.offsetX), CGFloat(spec.offsetY)
        )
        let pad = ceil(blur * 2.0 + max(0, spread) + max(abs(ox), abs(oy)) + 4.0)
        let carrierFrame = frame.insetBy(dx: -pad, dy: -pad)
        if carrier.frame != carrierFrame { carrier.frame = carrierFrame }
        let shadowRect = CGRect(x: pad, y: pad, width: frame.width, height: frame.height)
          .insetBy(dx: -spread, dy: -spread)
        carrier.update(
          MacOuterShadowView.Spec(
            packedRgba: isDark ? spec.darkRgba : spec.lightRgba,
            offset: CGSize(width: ox, height: oy), radius: blur * 0.5,
            corner: clampedCorner(baseCorner, for: shadowRect.size, spread: spread),
            rect: shadowRect))
        if let layer = carrier.layer, layer.zPosition != zPos { layer.zPosition = zPos }
        if carrier.superview !== parentView {
          parentView.addSubview(carrier, positioned: .below, relativeTo: view)
          // A shadow can join a fade already in flight.
          if let fade = targetLayer.animation(forKey: "exact.opacity") {
            carrier.layer?.add(fade, forKey: "exact.opacity")
          }
        } else if let targetIdx = parentView.subviews.firstIndex(where: { $0 === view }),
          let curIdx = parentView.subviews.firstIndex(where: { $0 === carrier }),
          curIdx > targetIdx
        {
          carrier.removeFromSuperview()
          parentView.addSubview(carrier, positioned: .below, relativeTo: view)
        }
      }
    } else {
      for v in entry.outer { v.removeFromSuperview() }
    }

    // Inset shadow carriers live inside `view.layer`, clipped to the inner rounded rect via an
    // even-odd inverse `CGPath` so shadow casts inward without spilling outside the box.
    if let targetLayer, !insetSpecs.isEmpty {
      let localBounds = CGRect(origin: .zero, size: view.bounds.size)
      let insetCorner = clampedCorner(baseCorner, for: localBounds.size, spread: 0)
      for (idx, spec) in insetSpecs.reversed().enumerated() {
        let shape = entry.inset[idx]
        // Even-odd inverse shadow path: `CAShapeLayer` fills the outer frame minus the rounded
        // cutout (`fillRule = .evenOdd`) and casts a shadow inward onto the box, clipped by
        // `layer.masksToBounds = true` + `layer.cornerRadius = insetCorner`.
        // Apply `rgba.a` directly to `fillColor` when `spread > 0` so inner solid spread matches
        // CSS inset spread alpha, and keep `shadowOpacity = Float(rgba.a)` for the blurred edge.
        (shape.frame, shape.backgroundColor, shape.masksToBounds) = (localBounds, nil, true)
        (shape.cornerRadius, shape.cornerCurve, shape.fillRule) = (
          insetCorner, CALayerCornerCurve.continuous, CAShapeLayerFillRule.evenOdd
        )
        let rgba = macPackedRGBA(isDark ? spec.darkRgba : spec.lightRgba)
        let opaqueColor = CGColor(srgbRed: rgba.r, green: rgba.g, blue: rgba.b, alpha: 1.0)
        (shape.fillColor, shape.shadowColor, shape.shadowOpacity) = (
          opaqueColor, opaqueColor, Float(rgba.a)
        )
        shape.shadowOffset = CGSize(width: CGFloat(spec.offsetX), height: -CGFloat(spec.offsetY))
        shape.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
        let spread = CGFloat(spec.spread)
        // Offset the cutout slightly outward when `spread == 0` so only the blurred/offset shadow
        // appears inside the box bounds while `fillColor` stays strictly outside `masksToBounds`.
        let pad = max(CGFloat(spec.blur) * 2 + abs(spread) + 16, 32)
        let (outerRect, cutoutRect) = (
          localBounds.insetBy(dx: -pad, dy: -pad), localBounds.insetBy(dx: spread, dy: spread)
        )
        let cutoutCorner = max(
          0, min(insetCorner - spread, min(cutoutRect.width, cutoutRect.height) * 0.5))
        let path = CGMutablePath()
        path.addRect(outerRect)
        if cutoutRect.width > 0 && cutoutRect.height > 0 {
          path.addRoundedRect(
            in: cutoutRect, cornerWidth: cutoutCorner, cornerHeight: cutoutCorner)
        }
        (shape.path, shape.shadowPath) = (path, nil)
        if shape.superlayer !== targetLayer {
          // Place above fill sublayer (if any) and below borders/children.
          let insertAt: UInt32 = (view is SceneBoxView) ? 1 : 0
          let count = UInt32(targetLayer.sublayers?.count ?? 0)
          targetLayer.insertSublayer(shape, at: min(insertAt, count))
        }
      }
    } else {
      for l in entry.inset { l.removeFromSuperlayer() }
    }

    entry.lastKey = key
    entries[id] = entry
  }

  func retire(_ id: UInt32) {
    guard !entries.isEmpty, let entry = entries.removeValue(forKey: id) else { return }
    for v in entry.outer { v.removeFromSuperview() }
    for l in entry.inset { l.removeFromSuperlayer() }
  }

  private func clampedCorner(_ base: CGFloat, for size: CGSize, spread: CGFloat) -> CGFloat {
    base <= 0 ? 0 : min(max(0, base + spread), min(size.width, size.height) * 0.5)
  }
}

private let macNoAnimActions: [String: CAAction] = [
  "position": NSNull(), "bounds": NSNull(), "frame": NSNull(),
  "contents": NSNull(), "contentsCenter": NSNull(), "contentsScale": NSNull(),
  "shadowPath": NSNull(), "shadowColor": NSNull(), "shadowOpacity": NSNull(),
  "shadowRadius": NSNull(), "shadowOffset": NSNull(),
  "cornerRadius": NSNull(), "zPosition": NSNull(),
]

private func macPackedRGBA(_ packed: UInt32) -> (r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat) {
  let r = CGFloat((packed >> 24) & 0xff) / 255.0
  let g = CGFloat((packed >> 16) & 0xff) / 255.0
  let b = CGFloat((packed >> 8) & 0xff) / 255.0
  let a = CGFloat(packed & 0xff) / 255.0
  return (r, g, b, a)
}
