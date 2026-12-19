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
    var ancestor = view.superview
    while let parent = ancestor, parent !== host,
      NSEdgeInsetsEqual(parent.additionalSafeAreaInsets, NSEdgeInsets())
    {
      ancestor = parent.superview
    }
    guard let parent = ancestor else { return nil }
    let safe: NSEdgeInsets
    if parent === host {
      safe = insets(host.safeAreaInsets)
    } else if let inherited = localInsets(parent, in: host) {
      safe = inherited
    } else {
      return nil
    }
    let outer = parent === host ? host.bounds : parent.convert(parent.bounds, to: host)
    let inner = view.convert(view.bounds, to: host)
    let extra = view.additionalSafeAreaInsets
    func remaining(_ edge: CGFloat, _ distance: CGFloat) -> CGFloat {
      max(0, edge - max(0, distance))
    }
    return NSEdgeInsets(
      top: remaining(safe.top, inner.minY - outer.minY) + extra.top,
      left: remaining(safe.left, inner.minX - outer.minX) + extra.left,
      bottom: remaining(safe.bottom, outer.maxY - inner.maxY) + extra.bottom,
      right: remaining(safe.right, outer.maxX - inner.maxX) + extra.right)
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
