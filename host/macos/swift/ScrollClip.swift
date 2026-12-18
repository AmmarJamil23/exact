import AppKit

// AppKit exposes one inset per edge for both tracks. The vertical track
// owns its two endpoints and the horizontal track owns the other two.
struct MacScrollPolicy: Equatable {
  var manual, automaticIndicators: Bool
  var content, track: NSEdgeInsets

  // AppKit adds the content inset to each endpoint.
  func offsets(safe: NSEdgeInsets, inset: NSEdgeInsets) -> NSEdgeInsets {
    let base = automaticIndicators ? safe : NSEdgeInsets()
    return NSEdgeInsets(
      top: base.top + track.top - inset.top, left: base.left + track.left - inset.left,
      bottom: base.bottom + track.bottom - inset.bottom,
      right: base.right + track.right - inset.right)
  }

  static func == (a: Self, b: Self) -> Bool {
    a.manual == b.manual && a.automaticIndicators == b.automaticIndicators
      && NSEdgeInsetsEqual(a.content, b.content) && NSEdgeInsetsEqual(a.track, b.track)
  }
}

extension NSClipView {
  // AppKit's native origin at rest includes the leading insets. Core and
  // snap targets measure distance from that resting position.
  var scrollRange: CGRect { measuredScrollRange.range }

  var measuredScrollRange: (range: CGRect, valid: Bool) {
    let edges = contentInsets
    let doc = documentRect
    let width = doc.width - bounds.width + edges.left + edges.right
    let height = doc.height - bounds.height + edges.top + edges.bottom
    let range = CGRect(
      x: -edges.left, y: -edges.top, width: max(0, width), height: max(0, height))
    return (range, width.isFinite && height.isFinite)
  }

  var scrollPosition: CGPoint {
    CGPoint(x: bounds.minX + contentInsets.left, y: bounds.minY + contentInsets.top)
  }

  func scrollToPosition(_ point: CGPoint) {
    scroll(to: CGPoint(x: point.x - contentInsets.left, y: point.y - contentInsets.top))
  }
}

/// Clamp only subpixel drift at either native limit, preserving elastic overscroll.
final class RangeClipView: NSClipView {
  override func scroll(to newOrigin: NSPoint) {
    guard documentView != nil else {
      super.scroll(to: newOrigin)
      return
    }
    let scale = macRasterScale(self, window?.backingScaleFactor ?? 2.0)
    let eps = 1.0 / scale
    let range = scrollRange
    var p = newOrigin
    if p.x < range.minX && p.x > range.minX - eps { p.x = range.minX }
    if p.x > range.maxX && p.x < range.maxX + eps { p.x = range.maxX }
    if p.y < range.minY && p.y > range.minY - eps { p.y = range.minY }
    if p.y > range.maxY && p.y < range.maxY + eps { p.y = range.maxY }
    super.scroll(to: p)
  }
}
