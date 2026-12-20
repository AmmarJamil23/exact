import UIKit

extension SnapAreas {
  // UIKit pages only to multiples of the viewport. Holes, partial-width
  // items, scroll padding and optional stops still use the authored solver.
  fileprivate func pagesByWidth(
    _ id: UInt32, _ port: ExactSceneSnapPort, width: CGFloat, content: CGFloat
  )
    -> Bool
  {
    guard port.axes == 1, port.mandatory != 0, port.padding_left == 0, port.padding_right == 0,
      width > 0, let areas = groups[id], areas.count > 1,
      abs(CGFloat(areas.count) * width - content) < 0.5
    else { return false }
    var covered = Set<Int>()
    for area in areas.values {
      let x = CGFloat(area.x)
      let page = (x / width).rounded()
      guard area.stop_always != 0, area.x_align != 0,
        abs(CGFloat(area.width) - width) < 0.5, abs(x - page * width) < 0.5,
        page >= 0, page < CGFloat(areas.count), covered.insert(Int(page)).inserted
      else { return false }
    }
    return true
  }
}

class SnapScroll: SnapScrollBase {
  var snapDragOrigin: CGPoint?
}

#if !REPORTS
  extension SessionView: UIScrollViewDelegate {
    func scrollViewWillBeginDragging(_ scroll: UIScrollView) {
      beginSnapDrag(self, scroll)
    }
  }
#endif

@MainActor func beginSnapDrag(_ host: SessionView, _ scroll: UIScrollView) {
  guard let view = scroll as? SnapScroll else { return }
  view.snapDragOrigin = scroll.contentOffset
  #if !os(tvOS)
    let id = UInt32(clamping: scroll.tag)
    let inset = scroll.adjustedContentInset
    var pages = false
    if let scene = host.snapshot, let port: ExactSceneSnapPort = scene.row(id, .snapport),
      inset.left == 0, inset.right == 0, scroll.maximumZoomScale == 1,
      scroll.contentSize.height + inset.top + inset.bottom <= scroll.bounds.height + 0.5
    {
      let credit = reorderCredit(host, id)
      pages =
        credit.left == 0 && credit.right == 0
        && scene.snapAreas.pagesByWidth(
          id, port, width: scroll.bounds.width, content: scroll.contentSize.width)
    }
    if pages != scroll.isPagingEnabled { scroll.isPagingEnabled = pages }
  #endif
}

extension SessionView {
  @objc func scrollViewWillEndDragging(
    _ scroll: UIScrollView, withVelocity velocity: CGPoint,
    targetContentOffset target: UnsafeMutablePointer<CGPoint>
  ) {
    let view = scroll as? SnapScroll
    defer { view?.snapDragOrigin = nil }
    let id = UInt32(clamping: scroll.tag)
    guard let s = snapshot, let port: ExactSceneSnapPort = s.row(id, .snapport) else {
      return
    }
    defer { finishDeleteSwipe(self, scroll, &target.pointee.x) }
    // UIKit projects from the interrupted destination. A second clamp
    // from the fractional drag origin would consume the previous page twice.
    #if !os(tvOS)
      guard !scroll.isPagingEnabled else { return }
    #endif
    let size = scroll.bounds.size
    let inset = scroll.adjustedContentInset
    let credit = reorderCredit(self, id)
    let range = CGRect(
      x: -inset.left, y: -inset.top,
      width: max(0, scroll.contentSize.width - size.width + inset.left + inset.right),
      height: max(0, scroll.contentSize.height - size.height + inset.top + inset.bottom))
    let visible = CGRect(
      x: inset.left + credit.left, y: inset.top + credit.top,
      width: max(0, size.width - inset.left - inset.right - credit.left - credit.right),
      height: max(0, size.height - inset.top - inset.bottom - credit.top - credit.bottom))
    target.pointee = s.snapAreas.target(
      id, port, target.pointee, range: range, visible: visible, dragOrigin: view?.snapDragOrigin)
  }
}

private func finishDeleteSwipe(_: some UIView, _: UIScrollView, _: inout CGFloat) {}
