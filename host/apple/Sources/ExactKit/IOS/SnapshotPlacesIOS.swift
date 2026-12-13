// Scroll offsets through the system's snapshots: the layouts UIKit makes while a scene is in the background are no one's.
#if os(iOS) || os(tvOS)
import UIKit

/// Save `scrollLeft` relative to the content. A sidebar can appear or change width while the scene is away,
/// so the same UIKit x offset would put the page under the sidebar even when only a script can scroll it sideways.
/// Keep the vertical offset with the bar as it was, or follow the end if the reader was there.
struct SnapshotPlace {
    let scrollLeft: CGFloat, offsetY: CGFloat, content: CGSize, atEnd: Bool, asks: UInt64
}

extension Presenter {
    /// The scene entered the background. UIKit then lays the window out for the system's snapshots, at other sizes and
    /// in the other appearance: an iPhone Duo's at the cover display's size, 466 × 678 points, where a scroller at its
    /// end is clamped to the shorter range (iOS 27.1 simulator). No one sees those layouts, so each scroller in the
    /// window keeps its offset now, to take back as the scene returns, as UIKit keeps `contentOffset`.
    func holdScrollPlaces() {
        snapshotPlaces.removeAll()
        for id in scrollers {
            guard let node = views[id], let sv = node.scrollView, sv.window != nil else { continue }
            let end = sv.contentSize.height + sv.adjustedContentInset.bottom - sv.bounds.height
            let atEnd = end > -sv.adjustedContentInset.top && sv.contentOffset.y >= end - 0.5
            snapshotPlaces[id] = SnapshotPlace(scrollLeft: sv.contentOffset.x + node.scrollLeftInset(sv), offsetY: sv.contentOffset.y,
                                                content: sv.contentSize, atEnd: atEnd, asks: scrollAskCount)
        }
    }

    /// The scene is entering the foreground, laid out at its own size again: each scroller takes its offset back,
    /// within its range, unanimated inside any animation UIKit has open, as nothing showed it lost. Not where the app
    /// asked it to move while away (a `scrollTop` write, a reveal), nor where its content changed size meanwhile, as a
    /// batch's anchoring already placed the reader in that content, unless it rested at its end: the snapshots' widths
    /// measure rows the reader never reached (a self-sizing list's), and its end is still where the reader was.
    func putScrollPlacesBack() {
        guard !snapshotPlaces.isEmpty else { return }
        let places = snapshotPlaces
        snapshotPlaces.removeAll()
        UIView.performWithoutAnimation {
            for (id, place) in places {
                guard let node = views[id], node.lastScrollAsk <= place.asks, let sv = node.scrollView, sv.window != nil else { continue }
                sv.layoutIfNeeded()
                // Its insets again, from the band of the layout it comes back to: the last write measured a size of the
                // snapshots', and the terms that bring a write did not change (LLP 1123 D14)
                if sv.writerHolds { _ = node.writeTerms() }
                let same = abs(sv.contentSize.width - place.content.width) < 0.5 && abs(sv.contentSize.height - place.content.height) < 0.5
                guard same || place.atEnd else { continue }
                let i = sv.adjustedContentInset, end = max(-i.top, sv.contentSize.height + i.bottom - sv.bounds.height)
                let offsetX = place.scrollLeft - node.scrollLeftInset(sv)
                let x = min(max(offsetX, -i.left), max(-i.left, sv.contentSize.width + i.right - sv.bounds.width))
                let y = place.atEnd ? end : min(max(place.offsetY, -i.top), end)
                let target = PixelGrid.offset(CGPoint(x: x, y: y), in: sv)
                if !PixelGrid.same(target, sv.contentOffset, in: sv) { sv.setContentOffset(target, animated: false) }
            }
        }
    }
}
#endif
