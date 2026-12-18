import UIKit

extension ScrollPositionWrites {
  @MainActor func apply(to host: SessionView) {
    for row in writes {
      guard let scroll = host.views[row.node] as? UIScrollView else { continue }
      #if SCROLL && VIEWPORT && NAV_CHROME
        // A fitting inspector can accept a new top without moving its offset.
        if row.axes & 2 != 0, host.scrollInsets.inspectorReader?.id == row.node {
          host.scrollInsets.inspectorReader = nil
        }
      #endif
      let inset = scroll.adjustedContentInset
      let range = CGRect(
        x: -inset.left, y: -inset.top,
        width: max(0, scroll.contentSize.width - scroll.bounds.width + inset.left + inset.right),
        height: max(0, scroll.contentSize.height - scroll.bounds.height + inset.top + inset.bottom))
      let target = row.target(from: scroll.contentOffset, in: range)
      if target != scroll.contentOffset { scroll.setContentOffset(target, animated: false) }
    }
  }
}
