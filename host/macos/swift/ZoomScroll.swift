import AppKit

extension SceneScrollView {
  override var safeAreaInsets: NSEdgeInsets {
    // Reading the native value lets AppKit invalidate the clip when an
    // ancestor's additional insets change without a resize.
    let native = super.safeAreaInsets
    guard primary, let host else { return native }
    return host.pageZoom.localInsets(self, in: host) ?? native
  }
}
