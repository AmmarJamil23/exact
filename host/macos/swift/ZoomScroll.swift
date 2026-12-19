import AppKit

extension SceneScrollView {
  // AppKit subtracts the list's position in document units from a title
  // bar measured in window points. Convert the bar before the subtraction.
  override var safeAreaInsets: NSEdgeInsets {
    guard primary, let host, host.pageZoom.factor != 1, let window,
      window === host.window, isDescendant(of: host)
    else { return super.safeAreaInsets }
    let safe = host.pageZoom.insets(host.safeAreaInsets)
    let page = host.bounds
    let list = convert(bounds, to: host)
    let extra = additionalSafeAreaInsets
    return NSEdgeInsets(
      top: max(0, safe.top - (list.minY - page.minY)) + extra.top,
      left: max(0, safe.left - (list.minX - page.minX)) + extra.left,
      bottom: max(0, safe.bottom - (page.maxY - list.maxY)) + extra.bottom,
      right: max(0, safe.right - (page.maxX - list.maxX)) + extra.right)
  }
}
