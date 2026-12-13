#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// The places scrollers hold through the background (`holdScrollPlaces`, `putScrollPlacesBack`), around the layout at the
/// cover display's compact size UIKit makes for the system's snapshots on an iPhone Duo. No test can send its app to the
/// background, so these call the scene's two moments themselves; the Duo smoke's `search-background` leg sends it there.
extension SearchLevelsIOSTests {
    func testActivationRestoresBothEdgesOfASplitDetailAfterAMissedLayout() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the split lays its columns out in a window scene") }
        let fixture = try boot(regular: true, fullScreen: true)
        try fixture.navigate("/long-detail")
        try fixture.navigate("/book/a")
        let detail = try XCTUnwrap(fixture.split.detail.topViewController as? RouteController)
        let scene = try XCTUnwrap(detail.view.window?.windowScene)
        let scroll = try XCTUnwrap(try fixture.node("detail-scroll").scrollView)
        let footer = try fixture.node("detail-footer")
        func trailingEdge() -> CGFloat { footer.convert(footer.bounds, to: detail.view).maxX }
        func band() throws -> UIEdgeInsets { try XCTUnwrap(fixture.session.presenter.owners.toldUpdates[detail.node.id]?.band) }
        detail.navigationItem.largeTitleDisplayMode = .always
        detail.navigationController?.view.layoutIfNeeded()
        fixture.settle("the navigation bar")
        let original = trailingEdge(), extra = detail.additionalSafeAreaInsets
        let before = detail.view.safeAreaInsets
        detail.additionalSafeAreaInsets = UIEdgeInsets(top: extra.top, left: extra.left + 48, bottom: extra.bottom, right: extra.right + 60)
        detail.view.layoutIfNeeded()
        fixture.settle("the narrower detail")
        XCTAssertEqual(try band().left, before.left + 48, accuracy: 0.5)
        XCTAssertEqual(try band().right, before.right + 60, accuracy: 0.5)
        XCTAssertEqual(trailingEdge(), original - 60, accuracy: 0.5)

        // Measure the bar as UIKit restores the insets. The measurement consumes the layout with route
        // updates muted, so activation has to recover both edges even when the split stays the same size.
        detail.additionalSafeAreaInsets = extra
        _ = fixture.host.openTop(scroll, in: detail)
        NotificationCenter.default.post(name: UIScene.didActivateNotification, object: scene)
        detail.view.layoutIfNeeded()
        fixture.settle("the detail after activation")
        XCTAssertEqual(detail.view.safeAreaInsets.left, before.left, accuracy: 0.5)
        XCTAssertEqual(detail.view.safeAreaInsets.right, before.right, accuracy: 0.5)
        XCTAssertEqual(try band().left, before.left, accuracy: 0.5)
        XCTAssertEqual(try band().right, before.right, accuracy: 0.5)
        XCTAssertEqual(trailingEdge(), original, accuracy: 0.5)
    }

    func testAPageAtItsEndComesBackToItsEndThroughTheSnapshotsLayout() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the split lays its columns out in a window scene") }
        let (fixture, scroll) = try longDetail()
        let i = scroll.adjustedContentInset
        scroll.setContentOffset(CGPoint(x: 0, y: scroll.contentSize.height + i.bottom - scroll.bounds.height), animated: false)
        let last = try lastLine(fixture)
        try snapshotLayout(fixture)
        XCTAssertEqual(try lastLine(fixture), last, accuracy: 0.5, "the last line where it was, offset \(scroll.contentOffset.y)")
    }

    func testAPageInItsMiddleComesBackWithItsLineInPlace() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the split lays its columns out in a window scene") }
        let (fixture, scroll) = try longDetail()
        scroll.setContentOffset(CGPoint(x: 0, y: 600), animated: false)
        let line = try XCTUnwrap((0..<40).compactMap { try? fixture.node("line-\($0)") }.first { line in
            let rect = line.convert(line.bounds, to: scroll)
            return rect.minY >= scroll.contentOffset.y + scroll.adjustedContentInset.top
        })
        let place = { line.convert(line.bounds, to: scroll).minY - scroll.contentOffset.y }
        let before = place()
        try snapshotLayout(fixture)
        XCTAssertEqual(place(), before, accuracy: 0.5, "the first whole line where it was")
    }

    /// The app's own scroll while the scene is away, a `scrollTop` write as a batch makes it, is where it comes back to
    func testAScrollTheAppWritesWhileAwayStays() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "the split lays its columns out in a window scene") }
        let (fixture, scroll) = try longDetail()
        let i = scroll.adjustedContentInset
        scroll.setContentOffset(CGPoint(x: 0, y: scroll.contentSize.height + i.bottom - scroll.bounds.height), animated: false)
        let node = try fixture.node("detail-scroll")
        fixture.session.presenter.holdScrollPlaces()
        node.pendingScrollTop = 200
        node.askedToScroll()
        node.applyPendingScroll()
        fixture.session.presenter.putScrollPlacesBack()
        XCTAssertEqual(scroll.contentOffset.y + node.scrollTopInset(scroll), 200, accuracy: 0.5)
    }

    /// The split's book with a page longer than the window, and that page's scroller
    private func longDetail() throws -> (Fixture, UIScrollView) {
        let fixture = try boot(regular: true)
        try fixture.navigate("/long-detail")
        try fixture.navigate("/book/a")
        let scroll = try XCTUnwrap(try fixture.node("detail-scroll").scrollView)
        scroll.layoutIfNeeded()
        XCTAssertGreaterThan(scroll.contentSize.height, scroll.bounds.height, "the page is longer than its port")
        return (fixture, scroll)
    }

    private func lastLine(_ fixture: Fixture) throws -> CGFloat {
        let line = try fixture.node("line-39"), window = try XCTUnwrap(window)
        return line.convert(line.bounds, to: window).maxY
    }

    /// The scene's stay in the background: its places held, the window laid out at the cover display's compact size and
    /// back, as UIKit does for the system's snapshots, and the places taken back as it enters the foreground
    private func snapshotLayout(_ fixture: Fixture) throws {
        fixture.session.presenter.holdScrollPlaces()
        resize(regular: false)
        fixture.settle("the cover display's compact layout")
        resize(regular: true)
        fixture.settle("the window's own layout again")
        fixture.session.presenter.putScrollPlacesBack()
    }
}
#endif
