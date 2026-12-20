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
  fileprivate var settling: (from: CGPoint, to: CGPoint, size: CGSize, content: CGSize)?

  #if !os(tvOS)
    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
      guard super.gestureRecognizerShouldBegin(recognizer) else { return false }
      guard recognizer === panGestureRecognizer else { return true }
      let delta = panGestureRecognizer.translation(in: nil)
      return !yieldsToPager(delta == .zero ? panGestureRecognizer.velocity(in: nil) : delta)
    }

    func yieldsToPager(_ delta: CGPoint) -> Bool {
      guard abs(delta.x) > abs(delta.y), maximumZoomScale == 1, !alwaysBounceHorizontal,
        contentSize.width + adjustedContentInset.left + adjustedContentInset.right <= bounds.width
          + 0.5
      else { return false }
      var ancestor = superview
      while let view = ancestor, !(view is UIScrollView) { ancestor = view.superview }
      guard let pager = ancestor as? SnapScroll, pager.isScrollEnabled, pager.maximumZoomScale == 1,
        let host = delegate as? SessionView, pager.delegate === host, let scene = host.snapshot,
        let port: ExactSceneSnapPort = scene.row(UInt32(clamping: pager.tag), .snapport),
        port.axes == 1, port.mandatory != 0
      else { return false }
      let inset = pager.adjustedContentInset
      return pager.contentSize.width + inset.left + inset.right > pager.bounds.width + 0.5
        && pager.contentSize.height + inset.top + inset.bottom <= pager.bounds.height + 0.5
    }
  #endif

  override func setContentOffset(_ offset: CGPoint, animated: Bool) {
    settling = nil
    super.setContentOffset(offset, animated: animated)
  }
}

#if !REPORTS
  extension SessionView: UIScrollViewDelegate {
    func scrollViewWillBeginDragging(_ scroll: UIScrollView) {
      beginSnapDrag(self, scroll)
    }
    func scrollViewDidEndDecelerating(_ scroll: UIScrollView) {
      endSnap(self, scroll)
    }
    func scrollViewDidEndDragging(_ scroll: UIScrollView, willDecelerate decelerate: Bool) {
      if !decelerate { endSnap(self, scroll) }
    }
  }
#endif

@MainActor func endSnap(_ host: SessionView, _ scroll: UIScrollView) {
  if !scroll.isTracking { (scroll as? SnapScroll)?.settling = nil }
}

@MainActor func beginSnapDrag(_ host: SessionView, _ scroll: UIScrollView) {
  guard let view = scroll as? SnapScroll else { return }
  var origin = scroll.contentOffset
  if let (from, to, size, content) = view.settling,
    size == scroll.bounds.size, content == scroll.contentSize
  {
    // A new flick can catch the previous one between release and its stop.
    // Count that stop once, even when the strip is wider than a page.
    func start(_ now: CGFloat, _ a: CGFloat, _ b: CGFloat) -> CGFloat {
      min(a, b) < now && now < max(a, b) ? b : now
    }
    origin.x = start(origin.x, from.x, to.x)
    origin.y = start(origin.y, from.y, to.y)
  }
  view.settling = nil
  view.snapDragOrigin = origin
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
    if let view, view.snapDragOrigin != nil {
      view.settling = (scroll.contentOffset, target.pointee, size, scroll.contentSize)
    }
  }
}

private func finishDeleteSwipe(_: some UIView, _: UIScrollView, _: inout CGFloat) {}
