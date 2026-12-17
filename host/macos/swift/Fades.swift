/// Keep animation time on the layer. A retained row can move or receive
/// different exit instructions without restarting its entrance.
@MainActor final class MacFades: AppleKeyframeTracks {
  /// Transform tracks add to the static transform the laid-out frame holds.
  typealias Track = (path: String, value: (MotionStopSpec) -> Double?)
  struct Basis: Equatable { let reduced: Bool, opacity, w, h, angle, x, y: Float }
  nonisolated static func opacity() -> Track { ("opacity", { $0.opacity.map(Double.init) }) }

  nonisolated static func tracks(_ spec: MotionAnimSpec, _ b: Basis) -> [Track] {
    return [
      opacity(),
      ("transform", { $0.rotate.map { Double($0 - b.angle) * .pi / 180 } }),
      ("transform.translation.x", { $0.translate.map { Double($0.0 + $0.2 * b.w - b.x) } }),
      ("transform.translation.y", { $0.translate.map { Double($0.1 + $0.3 * b.h - b.y) } }),
    ].filter { track in spec.stops.contains { track.value($0) != nil } }
  }

  private struct Clock {
    let start: CFTimeInterval
    let pause: CFTimeInterval?
  }

  private struct State {
    weak var layer: CALayer?
    let generation: UInt32
    let wire: String
    let enter: [MotionAnimSpec]
    let exit: [MotionAnimSpec]
    let clocks: [Clock]
    let basis: Basis

    func clear() { for i in enter.indices { MacFades.remove(layer, "exact.keyframe.\(i)") } }
  }

  nonisolated static func remove(_ layer: CALayer?, _ key: String) {
    for name in layer?.animationKeys() ?? [] where name.hasPrefix(key + ".") {
      layer?.removeAnimation(forKey: name)
    }
  }

  private var states: [UInt32: State] = [:]

  func retire(
    _ host: SessionView, _ snapshot: Snapshot, _ removed: [UInt32], _ whole: Bool,
    _ recycled: (UInt32) -> Bool
  ) {
    guard !states.isEmpty else { return }
    let gone = whole ? host.views.keys.filter { snapshot.node($0) == nil } : removed
    guard !gone.isEmpty else { return }
    let retiring = Set(gone.compactMap { host.views[$0].map(ObjectIdentifier.init) })
    for id in gone {
      guard let old = states.removeValue(forKey: id) else { continue }
      defer { old.clear() }
      guard !old.exit.isEmpty, !recycled(id),
        !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
        let view = host.views[id], view.window != nil, !view.isHiddenOrHasHiddenAncestor,
        let layer = old.layer, layer === view.layer
      else { continue }
      var parent = view.superview
      while let item = parent, !retiring.contains(ObjectIdentifier(item)) {
        parent = item.superview
      }
      if parent == nil { depart(layer, old.exit, old.basis, scale: host.textScale) }
    }
  }

  func apply(_ host: SessionView, _ snapshot: Snapshot, _ updates: [UInt32]) {
    for id in updates {
      guard let view = host.views[id], let layer = view.layer,
        let node = snapshot.node(id),
        snapshot.row(id, .keyframeanim) as ExactSceneKeyframeAnim? != nil
      else {
        states.removeValue(forKey: id)?.clear()
        continue
      }
      let wire = stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.keyframeanim.rawValue, UInt64(id), $0)
      }
      let reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
      let r: ExactSceneTransform = snapshot.row(id, .transform) ?? .init()
      let (w, h) = (Float(view.bounds.width) / 100, Float(view.bounds.height) / 100)
      let basis = Basis(
        reduced: reduced, opacity: layer.opacity, w: w, h: h,
        angle: r.axis_z < 0 ? -r.angle : r.angle,
        x: r.tx + r.tx_pct * w, y: r.ty + r.ty_pct * h)
      var old = states[id]
      if old?.layer !== layer || old?.generation != node.generation {
        old?.clear()
        old = nil
      }
      if let old, old.wire == wire, old.basis == basis { continue }
      guard let decoded = MotionWire.decode(wire) else {
        states.removeValue(forKey: id)?.clear()
        continue
      }
      // Newly mounted layers can still be waiting for AppKit to attach
      // their ancestors. Start them on the window's existing clock.
      let now = (host.layer ?? layer).convertTime(CACurrentMediaTime(), from: nil)
      var clocks: [Clock] = []
      let tracks = decoded.enter.map { Self.tracks($0, basis) }
      for (i, spec) in decoded.enter.enumerated() {
        let previous = old.flatMap { state -> Clock? in
          guard state.enter.indices.contains(i),
            Self.sameSpecIgnoringPaused(state.enter[i], spec)
          else { return nil }
          return state.clocks[i]
        }
        let elapsed = previous.map { $0.pause ?? (now - $0.start) } ?? 0
        clocks.append(Clock(start: now - elapsed, pause: spec.paused ? elapsed : nil))
        if let old, previous != nil, old.enter[i] == spec, old.basis == basis { continue }
        let key = "exact.keyframe.\(i)"
        Self.remove(layer, key)
        // Additive channels would sum; as in CSS, the last animation wins.
        let later = Set(tracks[(i + 1)...].joined().map(\.path))
        for track in tracks[i] where !later.contains(track.path) {
          play(spec, layer, "\(key).\(track.path)", elapsed, reduced, false, now, track)
        }
      }
      for i in (old?.enter.indices ?? 0..<0).dropFirst(decoded.enter.count) {
        Self.remove(layer, "exact.keyframe.\(i)")
      }
      states[id] = State(
        layer: layer, generation: node.generation, wire: wire, enter: decoded.enter,
        exit: decoded.exit, clocks: clocks, basis: basis)
    }
  }

  func play(
    _ spec: MotionAnimSpec, _ layer: CALayer, _ key: String, _ elapsed: Double,
    _ reduced: Bool, _ exit: Bool, _ now: Double, _ track: Track = opacity()
  ) {
    let resting = track.path == "opacity" ? Double(layer.opacity) : 0
    // AppKit anchors a layer at its origin. Turn about the centre instead.
    // The window server applies each additive whole matrix after the last.
    func add(_ anim: CAKeyframeAnimation) {
      anim.isAdditive = track.path != "opacity"
      anim.valueFunction = track.path == "transform" ? CAValueFunction(name: .rotateZ) : nil
      let (w, h) = (layer.bounds.width / 2, layer.bounds.height / 2)
      for sign: CGFloat in track.path == "transform" ? [-1, 0, 1] : [0] {
        let pin = sign == 0 ? anim : anim.copy() as! CAKeyframeAnimation
        let move = NSValue(caTransform3D: CATransform3DMakeTranslation(sign * w, sign * h, 0))
        if sign != 0 { (pin.valueFunction, pin.values) = (nil, anim.values?.map { _ in move }) }
        layer.add(pin, forKey: sign == 0 ? key : "\(key).\(sign)")
      }
    }
    let delay = Double(spec.delayMs) / 1000 - elapsed
    let duration = Double(spec.durationMs) / 1000
    let active =
      duration == 0 ? 0 : (spec.infinite ? Double.infinity : duration * Double(spec.iterations))
    func sample(_ progress: Double) -> Double {
      sampleTrack(
        spec: spec, progress: progress, resting: resting, extract: track.value,
        lerp: { $0 + ($1 - $0) * $2 }) ?? resting
    }

    if spec.paused || reduced || active == 0 || delay + active <= 0 {
      let forward = spec.fillMode == 1 || spec.fillMode == 3
      let final = Self.finalDirectedProgress(
        direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite)
      let held = CAKeyframeAnimation(keyPath: track.path)
      (held.duration, held.fillMode, held.isRemovedOnCompletion) = (0.0001, .both, false)
      if spec.paused {
        guard let p = Self.directedProgress(spec, atLocalTime: elapsed) else { return }
        held.values = [sample(p), sample(p)]
      } else if !reduced && active == 0 && delay > 0 {
        let backwards = spec.fillMode == 2 || spec.fillMode == 3
        let before =
          backwards ? sample(spec.direction == 1 || spec.direction == 3 ? 1 : 0) : resting
        (held.calculationMode, held.keyTimes) = (.discrete, [0, 1])
        held.values = [before, forward ? sample(final) : resting]
        (held.duration, held.beginTime, held.isRemovedOnCompletion) = (delay, now, !forward)
      } else {
        guard forward && active.isFinite, sample(final) != resting else { return }
        held.values = [sample(final), sample(final)]
      }
      return add(held)
    }
    guard
      let frames = buildTrack(
        spec: spec, reverse: spec.direction == 1 || spec.direction == 3, resting: resting,
        extract: track.value)
    else { return }
    let (anim, _) = makeAppleKeyframe(
      spec, track.path, frames.times, frames.values, frames.timings, layer, delay, exit, now: now)
    if delay == 0 { anim.beginTime = now }
    add(anim)
  }

  // Only the image outlives the view. An exiting card neither receives
  // events nor remains in AppKit's accessibility tree.
  private func depart(_ source: CALayer, _ specs: [MotionAnimSpec], _ b: Basis, scale: CGFloat) {
    let end =
      specs.map { (Double($0.durationMs) * Double($0.iterations) + Double($0.delayMs)) / 1000 }
      .max() ?? 0
    let live = source.presentation() ?? source
    let bounds = source.bounds
    guard end > 0, let parent = source.superlayer, !bounds.isEmpty else { return }
    let factor = min(scale, 2048 / max(bounds.width, bounds.height))
    guard
      let context = CGContext(
        data: nil, width: Int(ceil(bounds.width * factor)),
        height: Int(ceil(bounds.height * factor)),
        bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    let ghost = CALayer()
    ghost.name = "exact.exit"
    for key in ["position", "anchorPoint", "bounds", "transform", "zPosition", "opacity"] {
      ghost.setValue(live.value(forKey: key), forKey: key)
    }
    ghost.contentsScale = factor
    // AppKit can flip an ancestor alone. Match the source's effective
    // coordinates when drawing into the bottom-up bitmap context.
    if source.contentsAreFlipped() {
      context.translateBy(x: 0, y: CGFloat(context.height))
      context.scaleBy(x: factor, y: -factor)
    } else {
      context.scaleBy(x: factor, y: factor)
    }
    context.translateBy(x: -bounds.origin.x, y: -bounds.origin.y)
    let alpha = source.opacity
    source.opacity = 1
    source.render(in: context)
    source.opacity = alpha
    guard let image = context.makeImage() else { return }
    ghost.contents = image
    parent.insertSublayer(ghost, above: source)
    CATransaction.begin()
    CATransaction.setCompletionBlock { [weak ghost] in ghost?.removeFromSuperlayer() }
    let now = parent.convertTime(CACurrentMediaTime(), from: nil)
    for (index, spec) in specs.enumerated() {
      for track in Self.tracks(spec, b) {
        play(spec, ghost, "exact.exit.\(index).\(track.path)", 0, false, true, now, track)
      }
    }
    CATransaction.commit()
  }
}
