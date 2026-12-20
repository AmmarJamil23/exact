import AppKit

// AppKit can change the clip insets without laying out the scroll view.
class MacGeometryClip: NSClipView {
  override var contentInsets: NSEdgeInsets {
    didSet {
      guard !NSEdgeInsetsEqual(oldValue, contentInsets),
        let scroll = superview as? SceneScrollView, let host = scroll.host
      else { return }
      host.scrollGeometry.schedule(host, node: scroll.nodeId)
    }
  }
}
