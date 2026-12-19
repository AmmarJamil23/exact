import AppKit

struct MacPageZoom {
  var low: UInt32 = 0
  var factor: CGFloat = 1
  func logical(_ size: CGSize) -> CGSize {
    CGSize(width: size.width / factor, height: size.height / factor)
  }
  func points(_ size: CGSize) -> CGSize {
    CGSize(width: size.width * factor, height: size.height * factor)
  }
  // AppKit reports the title bar in window points even on a scaled content view.
  func insets(_ safe: NSEdgeInsets) -> NSEdgeInsets {
    NSEdgeInsets(
      top: safe.top / factor, left: safe.left / factor,
      bottom: safe.bottom / factor, right: safe.right / factor)
  }

  // AppKit propagates the title bar in window points through a scaled view.
  // Convert it once, then apply each container's additions in page points.
  @MainActor func localInsets(_ view: NSView, in host: NSView) -> NSEdgeInsets? {
    guard factor != 1, let window = view.window, window === host.window else { return nil }
    func remaining(_ edge: CGFloat, _ distance: CGFloat) -> CGFloat {
      max(0, edge - max(0, distance))
    }
    func inherited(_ child: NSView) -> NSEdgeInsets? {
      if child === host { return insets(host.safeAreaInsets) }
      guard let parent = child.superview, let safe = inherited(parent) else { return nil }
      // An overhanging child cannot recover an edge already cleared by its parent.
      let outer = parent.bounds
      let inner = child.frame
      let low = inner.minY - outer.minY
      let high = outer.maxY - inner.maxY
      let flipped = parent.isFlipped
      let extra = child.additionalSafeAreaInsets
      return NSEdgeInsets(
        top: remaining(safe.top, flipped ? low : high) + extra.top,
        left: remaining(safe.left, inner.minX - outer.minX) + extra.left,
        bottom: remaining(safe.bottom, flipped ? high : low) + extra.bottom,
        right: remaining(safe.right, outer.maxX - inner.maxX) + extra.right)
    }
    return inherited(view)
  }
}

@MainActor func applyMacPageZoom(_ host: SessionView, _ kind: UInt32, _ word: UInt32) {
  if kind == 74 {
    host.pageZoom.low = word
    return
  }
  let next = CGFloat(Double(bitPattern: UInt64(word) << 32 | UInt64(host.pageZoom.low)))
  guard next.isFinite && next > 0 else {
    host.presentRefusal("Page zoom requires a positive finite factor")
    return
  }
  guard next != host.pageZoom.factor else { return }
  host.pageZoom.factor = next
  // Keep scroll offsets and native child frames in document coordinates.
  host.setBoundsSize(host.pageZoom.logical(host.frame.size))
  zoomMacPresentations(host)
  for (id, view) in host.views where view.window === host.window {
    for carrier in appOuterShadowCarriers(host, id) { carrier.needsDisplay = true }
    view.needsDisplay = true
    view.needsLayout = true
    (view as? SceneLinkTextView)?.textView.needsDisplay = true
  }
  host.needsLayout = true
}

@MainActor func macRasterScale(_ view: NSView, _ backing: CGFloat) -> CGFloat {
  guard view.window != nil else { return backing }
  let unit = view.convert(NSSize(width: 1, height: 0), to: nil)
  return backing * hypot(unit.width, unit.height)
}
