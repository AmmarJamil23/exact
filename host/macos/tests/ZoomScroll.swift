import AppKit

final class SceneLinkTextView: NSView { let textView = NSView() }
func zoomMacPresentations(_ host: SessionView) {}
extension SessionView {
  func presentRefusal(_ reason: String) { preconditionFailure(reason) }
}

MainActor.assumeIsolated {
  let frame = NSMakeRect(40, 40, 800, 600)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  let scroll = SceneScrollView(nodeId: 5, frame: host.bounds)
  scroll.host = host
  host.views[5] = scroll
  host.addSubview(scroll)
  scroll.updateExtent(CGSize(width: 2200, height: 2500))
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  host.layoutSubtreeIfNeeded()
  @MainActor func zoom(_ value: Double) {
    applyMacPageZoom(host, 74, UInt32(truncatingIfNeeded: value.bitPattern))
    applyMacPageZoom(host, 75, UInt32(value.bitPattern >> 32))
    host.layoutSubtreeIfNeeded()
  }
  @MainActor func check(_ y: CGFloat = 0, line: UInt = #line) {
    scroll.frame = host.bounds.divided(atDistance: y, from: .minYEdge).remainder
    host.layoutSubtreeIfNeeded()
    let bar = window.frame.height - window.contentLayoutRect.maxY
    let top = window.frame.height - scroll.flippedDoc.convert(CGPoint.zero, to: nil).y
    precondition(scroll.automaticallyAdjustsContentInsets && bar > 0)
    let expected = max(bar, y * host.pageZoom.factor)
    precondition(abs(top - expected) < 0.51, "row at \(top), expected \(expected)", line: line)
  }
  check()
  for factor in [2.0, 0.5, 1.25, 1.0] {
    zoom(factor)
    check()
    check(8)
    check(40)
  }

  // A fixed frame gets no resize callback on a change of zoom.
  scroll.frame = NSMakeRect(0, 8, 200, 200)
  scroll.additionalSafeAreaInsets.top = 3
  for factor in [2.0, 0.5, 1.0] {
    zoom(factor)
    let expected = host.windowInsets.top / factor - 8 + 3
    precondition(scroll.contentView.contentInsets.top == expected)
  }
  scroll.additionalSafeAreaInsets.top = 0
  zoom(2)
  window.toolbar = NSToolbar(identifier: "zoomed")
  check()
  check(8)
  window.toolbar = nil
  check()
  host.additionalSafeAreaInsets = NSEdgeInsets(top: 10, left: 32, bottom: 30, right: 24)
  scroll.frame = host.bounds.insetBy(dx: 4, dy: 6)
  host.layoutSubtreeIfNeeded()
  let clip = scroll.contentView
  let edges = clip.contentInsets
  let top = host.windowInsets.top / 2 - 6
  precondition(edges.top == top && edges.left == 12 && edges.bottom == 9 && edges.right == 8)
  let credit = NSEdgeInsets(top: 4, left: 5, bottom: 6, right: 7)
  scroll.setNavigationInsets(primary: true, creditLimit: credit, padding: credit)
  host.layoutSubtreeIfNeeded()
  precondition(!scroll.automaticallyAdjustsContentInsets)
  precondition(clip.contentInsets.top == top - 4 && clip.contentInsets.left == 7)
  precondition(clip.contentInsets.bottom == 3 && clip.contentInsets.right == 1)
  precondition(NSEdgeInsetsEqual(scroll.documentCredit, credit))
  scroll.insetWrites = 0
  scroll.needsLayout = true
  host.layoutSubtreeIfNeeded()
  precondition(scroll.insetWrites == 0)
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  host.layoutSubtreeIfNeeded()
  precondition(NSEdgeInsetsEqual(clip.contentInsets, edges))
  // AppKit can assign contentInsets on every layout. Exact must not add a write.
  let native = RecordingScrollView(frame: scroll.frame)
  native.automaticallyAdjustsContentInsets = true
  host.addSubview(native)
  host.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(native.contentView.contentInsets, edges),
    "native child received \(native.contentView.contentInsets), expected \(edges)")
  native.insetWrites = 0
  scroll.insetWrites = 0
  native.needsLayout = true
  scroll.needsLayout = true
  host.layoutSubtreeIfNeeded()
  precondition(scroll.insetWrites == native.insetWrites)
  native.removeFromSuperview()

  // An embedded column adds its own edges after the window has been scaled.
  let column = NSView(frame: host.bounds)
  host.addSubview(column)
  column.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 7, bottom: 17, right: 11)
  column.addSubview(scroll)
  scroll.frame = column.bounds.insetBy(dx: 4, dy: 6)
  host.layoutSubtreeIfNeeded()
  let nested = clip.contentInsets
  precondition(nested.top == top + 12 && nested.left == 19, "nested \(nested) from \(edges)")
  precondition(nested.bottom == 26 && nested.right == 19, "lower \(nested)")
  column.additionalSafeAreaInsets = NSEdgeInsets()
  host.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(clip.contentInsets, edges),
    "restored \(clip.contentInsets), wanted \(edges), safe \(scroll.safeAreaInsets)")

  // A child extending past its container inherits at most the full edge.
  scroll.frame = column.bounds.insetBy(dx: -24, dy: -14)
  host.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(clip.contentInsets, host.pageZoom.insets(host.windowInsets)),
    "overhang \(clip.contentInsets)")

  // The two scrolls occupy the same rectangle in page points. Only one
  // inherits through the inset column. A direct child misses that boundary.
  let reference = NSWindow(
    contentRect: host.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
  let root = NSView(frame: host.bounds)
  reference.contentView = root
  let parent = NSView(frame: root.bounds)
  root.addSubview(parent)
  let nestedScroll = NSScrollView(frame: parent.bounds)
  let direct = NSScrollView(frame: root.bounds)
  parent.addSubview(nestedScroll)
  root.addSubview(direct)
  func matches(_ a: NSEdgeInsets, _ b: NSEdgeInsets) -> Bool {
    abs(a.top - b.top) < 1e-9 && abs(a.left - b.left) < 1e-9
      && abs(a.bottom - b.bottom) < 1e-9 && abs(a.right - b.right) < 1e-9
  }
  for factor in [2.0, 0.5, 1.25, 1.0] {
    zoom(factor)
    reference.setContentSize(host.bounds.size)
    root.additionalSafeAreaInsets = host.pageZoom.insets(host.windowInsets)
    direct.frame = root.bounds
    for gap: CGFloat in [12, 48, 0] {
      column.frame = host.bounds.insetBy(dx: gap, dy: gap)
      parent.frame = root.bounds.insetBy(dx: gap, dy: gap)
      for offset in [CGPoint.zero, CGPoint(x: 5, y: -3)] {
        let bounds = column.bounds.insetBy(dx: -gap, dy: -gap)
        scroll.frame = bounds.offsetBy(dx: offset.x, dy: offset.y)
        nestedScroll.frame = scroll.frame
        root.layoutSubtreeIfNeeded()
        host.layoutSubtreeIfNeeded()
        precondition(matches(column.safeAreaInsets, parent.safeAreaInsets))
        let expected = nestedScroll.contentView.contentInsets
        if offset == .zero {
          precondition(
            matches(direct.contentView.contentInsets, expected) == (gap == 0),
            "an inset parent must change the native comparison")
        }
        precondition(
          matches(clip.contentInsets, expected),
          "zoom \(factor), gap \(gap), offset \(offset), got \(clip.contentInsets), expected \(expected)"
        )
      }
    }
  }

  // The child keeps its frame as the parent moves inside the zoomed band.
  zoom(0.5)
  column.frame = host.bounds
  scroll.frame = NSMakeRect(0, 0, 300, 200)
  column.frame.size = scroll.frame.size
  host.layoutSubtreeIfNeeded()
  let nativeTop = host.windowInsets.top
  for y in [nativeTop + 5, nativeTop + 20, nativeTop + 5] {
    column.frame.origin.y = y
    host.layoutSubtreeIfNeeded()
    let expected = nativeTop * 2 - y
    precondition(
      abs(clip.contentInsets.top - expected) < 1e-9,
      "parent at \(y) left \(clip.contentInsets.top), expected \(expected), safe \(scroll.safeAreaInsets.top)"
    )
  }

  scroll.setNavigationInsets(primary: true, creditLimit: credit, padding: credit)
  for remaining: CGFloat in [2, 0, 10] {
    column.frame.origin.y = nativeTop * 2 - remaining
    host.layoutSubtreeIfNeeded()
    precondition(
      scroll.documentCredit.top == min(credit.top, remaining)
        && clip.contentInsets.top == max(0, remaining - credit.top),
      "remaining \(remaining), credit \(scroll.documentCredit.top), clip \(clip.contentInsets.top)")
  }
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())

  zoom(2)
  let sheet = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  sheet.contentView = pane
  pane.additionalSafeAreaInsets = credit
  scroll.frame = pane.bounds
  pane.addSubview(scroll)
  pane.layoutSubtreeIfNeeded()
  precondition(NSEdgeInsetsEqual(clip.contentInsets, credit))
}
