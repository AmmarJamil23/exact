#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

private final class DraggingScrollView: ScrollView {
    override var isDragging: Bool { true }
}
private final class DeceleratingScrollView: ScrollView {
    override var isDecelerating: Bool { true }
}

/// CSS scroll chaining at a touch's start (LLP 1070 G1; Q4, ruled
/// provisionally pending a real-finger feel test): an inner scroller at its
/// edge hands an outward drag to the scroller around it under
/// `overscroll-behavior: auto`; `contain` keeps UIKit's rubber band, and
/// `none` keeps the gesture with no band. `passesOn` is a decision over the
/// velocity and the geometry, checked without a finger:
///   bun host/apple/build.mjs --test --ios
final class ScrollChainIOSTests: XCTestCase {
    /// CSS `overflow: hidden` scrolls from a script, never from a person: UIKit's writes through a drag and its
    /// coast leave that axis, and the host's own (`ScrollView.writingOffset`) and a write at rest move it.
    func testAPersonsScrollLeavesAnAxisTheStyleHides() {
        let frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        let resting = ScrollView(frame: frame), drag = DraggingScrollView(frame: frame), coast = DeceleratingScrollView(frame: frame)
        for scroll in [resting, drag, coast] {
            scroll.contentSize = CGSize(width: 600, height: 500)
            scroll.contentOffset = CGPoint(x: 30, y: 40)
            scroll.scrollsX = false
            scroll.contentOffset = CGPoint(x: 120, y: 100)
        }
        XCTAssertEqual(drag.contentOffset, CGPoint(x: 30, y: 100))
        XCTAssertEqual(coast.contentOffset, CGPoint(x: 30, y: 100))
        XCTAssertEqual(resting.contentOffset, CGPoint(x: 120, y: 100))
        ScrollView.writingOffset { drag.contentOffset.x = 120 }
        XCTAssertEqual(drag.contentOffset, CGPoint(x: 120, y: 100))
        // The range shrinks under the drag: UIKit's clamp brings the offset back inside it
        drag.contentSize.width = 250
        drag.contentOffset.x = 50
        XCTAssertEqual(drag.contentOffset.x, 50)
        drag.contentOffset.x = 20
        XCTAssertEqual(drag.contentOffset.x, 50, "and inside it the drag holds it again")
    }

    func testRemovingAScrollBackendRestoresItsZoomedChild() throws {
        for material in [false, true] {
            let p = Presenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view",
                 "props": material ? ["backgroundMaterial": "regular"] : [:],
                 "style": ["overflow_x": "scroll", "overflow_y": "scroll", "min_zoom": 1, "max_zoom": 4]],
                ["op": "create", "id": 2, "kind": "view"],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 300],
                ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 300, "h": 600],
                ["op": "content", "id": 1, "w": 300, "h": 600],
                ["op": "props", "id": 1, "set": ["scrollZoom": "2"]],
            ]))
            let node = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
            let scroll = try XCTUnwrap(node.scroll), zoom = try XCTUnwrap(node.extras?.zoom)
            XCTAssertEqual(node.materialView != nil, material)
            XCTAssertEqual(scroll.zoomScale, 2)
            XCTAssertEqual(child.zoomFactor, 2)
            XCTAssertNotEqual(child.transform, .identity)
            XCTAssertNil(node.pendingScrollTop)
            XCTAssertNil(node.pendingScrollLeft)
            p.apply(wireBatch([
                ["op": "style", "id": 1, "style": ["overflow_x": "visible", "overflow_y": "visible", "min_zoom": 1, "max_zoom": 4]],
            ]))
            XCTAssertNil(node.scroll)
            XCTAssertFalse(p.scrollers.contains(node.id))
            XCTAssertNil(node.extras?.zoom)
            XCTAssertNil(zoom.proxy.superview)
            XCTAssertEqual(child.zoomFactor, 1)
            XCTAssertEqual(child.zoomShift, .zero)
            XCTAssertEqual(child.transform, .identity)
            XCTAssertEqual(child.laidOutFrame, CGRect(x: 0, y: 0, width: 300, height: 600))
            XCTAssertTrue(child.superview === node.container)
            XCTAssertEqual(scroll.zoomScale, 1)
            XCTAssertEqual(scroll.minimumZoomScale, 1)
            XCTAssertEqual(scroll.maximumZoomScale, 1)
            if let tap = zoom.doubleTap { XCTAssertFalse(scroll.gestureRecognizers?.contains(tap) == true) }
        }
    }

    /// A page that scrolls vertically (it holds the rest: keep it alive), holding a node whose scroller scrolls
    /// on `horizontal`'s axis, 1,000 points of content in a 300-point port.
    private func nested(horizontal: Bool, behavior: String? = nil) -> (ScrollView, ScrollView) {
        let page = ScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 600))
        page.scrollsX = false
        page.contentSize = CGSize(width: 300, height: 3000)
        page.contentOffset = CGPoint(x: 0, y: 500)
        let p = Presenter()
        let owner = NodeView(id: 1, kind: "list", presenter: p)
        owner.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        if let behavior { owner.style[horizontal ? "overscroll_behavior_x" : "overscroll_behavior_y"] = .string(behavior) }
        page.addSubview(owner)
        let inner = ScrollView(frame: owner.bounds)
        inner.scrollsX = horizontal
        inner.scrollsY = !horizontal
        inner.contentSize = horizontal ? CGSize(width: 1000, height: 300) : CGSize(width: 300, height: 1000)
        owner.addSubview(inner)
        owner.scroll = inner
        inner.applyOverscroll(owner)
        return (page, inner)
    }

    func testAnInnerListAtItsStartHandsAnOutwardDragToThePage() {
        let (page, inner) = nested(horizontal: false)
        defer { withExtendedLifetime(page) {} }
        // At its top, a finger moving down pulls toward the start: the page takes it.
        XCTAssertTrue(inner.passesOn(CGPoint(x: 0, y: 400)))
        // Moving up, the inner list has room: it keeps the drag.
        XCTAssertFalse(inner.passesOn(CGPoint(x: 0, y: -400)))
        // Scrolled in, it has room both ways.
        inner.contentOffset = CGPoint(x: 0, y: 200)
        XCTAssertFalse(inner.passesOn(CGPoint(x: 0, y: 400)))
        // At its end, a finger moving up goes to the page.
        inner.contentOffset = CGPoint(x: 0, y: 700)
        XCTAssertTrue(inner.passesOn(CGPoint(x: 0, y: -400)))
    }

    func testAParentThatCannotPanDoesNotTakeTheDrag() {
        let (outer, inner) = nested(horizontal: false)
        let down = CGPoint(x: 0, y: 400)
        outer.isScrollEnabled = false
        XCTAssertTrue(inner.admitsPan(velocity: down, translation: .zero, start: CGPoint(x: 80, y: 80)))
        outer.isScrollEnabled = true
        outer.panGestureRecognizer.isEnabled = false
        XCTAssertFalse(inner.passesOn(down))
        outer.panGestureRecognizer.isEnabled = true
        XCTAssertTrue(inner.passesOn(down))
    }

    func testAnUnknownDirectionOrAContainedAxisKeepsTheGesture() {
        let (page_inner, inner) = nested(horizontal: false)
        defer { withExtendedLifetime(page_inner) {} }
        XCTAssertFalse(inner.passesOn(.zero), "a pan whose direction is unknown is never failed")
        let (page_contained, contained) = nested(horizontal: false, behavior: "contain")
        defer { withExtendedLifetime(page_contained) {} }
        XCTAssertFalse(contained.passesOn(CGPoint(x: 0, y: 400)))
        XCTAssertTrue(contained.bounces, "`contain` keeps the rubber band")
        let (page_none, none) = nested(horizontal: false, behavior: "none")
        defer { withExtendedLifetime(page_none) {} }
        XCTAssertFalse(none.passesOn(CGPoint(x: 0, y: 400)))
        XCTAssertFalse(none.bounces, "`none` has no band")
        if #available(iOS 17.4, *) {
            XCTAssertTrue(none.bouncesHorizontally, "only the vertical axis opts out")
            XCTAssertFalse(none.bouncesVertically)
        }
        // A style change takes effect even before another pan.
        none.superview.flatMap { $0 as? NodeView }?.style["overscroll_behavior_y"] = .string("auto")
        XCTAssertTrue(none.bounces, "leaving `none` restores the band")
        // A sideways flick does not give the band back to a vertical `none`.
        none.superview.flatMap { $0 as? NodeView }?.style["overscroll_behavior_y"] = .string("none")
        _ = none.passesOn(CGPoint(x: 400, y: 0))
        XCTAssertFalse(none.bounces, "a vertical `none` keeps no band under a horizontal drag")
    }

    /// Forced vertical bounce (`fitScroll`): a short page keeps it through a
    /// stray point of width, and a carousel, as tall as its content, does not
    /// take it.
    func testAShortPageBouncesThroughAStrayPointOfWidthAndACarouselDoesNot() {
        let p = Presenter()
        func scroller(content: CGSize, row: Bool = false, rowChild: Bool = false) -> ScrollView {
            let node = NodeView(id: 1, kind: "scroll", presenter: p)
            if row { node.style["display"] = .string("flex") }
            node.frame = CGRect(x: 0, y: 0, width: 300, height: 600)
            let sv = ScrollView(frame: node.bounds)
            sv.scrollsX = true
            sv.scrollsY = true
            node.addSubview(sv)
            if rowChild {
                let strip = NodeView(id: 2, kind: "view", presenter: p)
                strip.style["display"] = .string("flex")
                strip.frame = CGRect(origin: .zero, size: content)
                sv.addSubview(strip)
            }
            node.scroll = sv
            node.content = content
            node.fitScroll()
            return sv
        }
        XCTAssertTrue(scroller(content: CGSize(width: 300, height: 200)).alwaysBounceVertical, "a short page")
        XCTAssertTrue(scroller(content: CGSize(width: 301.5, height: 200)).alwaysBounceVertical, "a short page a point too wide")
        XCTAssertTrue(scroller(content: CGSize(width: 900, height: 1200)).alwaysBounceVertical, "vertical travel")
        XCTAssertTrue(scroller(content: CGSize(width: 320, height: 200)).alwaysBounceVertical, "a short page a few points too wide")
        XCTAssertFalse(scroller(content: CGSize(width: 900, height: 600)).alwaysBounceVertical, "a carousel")
        XCTAssertFalse(scroller(content: CGSize(width: 900, height: 180)).alwaysBounceVertical, "a carousel shorter than its box")
        XCTAssertFalse(scroller(content: CGSize(width: 360, height: 180), row: true).alwaysBounceVertical, "a short flex-row strip")
        XCTAssertFalse(scroller(content: CGSize(width: 360, height: 180), rowChild: true).alwaysBounceVertical, "a block port around a flex-row strip")
        XCTAssertTrue(scroller(content: CGSize(width: 301.5, height: 600)).alwaysBounceVertical, "a page that fills its port, a point too wide")
    }

    func testNothingAroundToTakeItKeepsTheBand() {
        // A strip at its start, dragged right: the page cannot scroll on x.
        let (page_strip, strip) = nested(horizontal: true)
        defer { withExtendedLifetime(page_strip) {} }
        XCTAssertFalse(strip.passesOn(CGPoint(x: 400, y: 0)))
        // A vertical drag on a strip is the page's already (UIKit: the strip
        // has no vertical travel); the rule does not claim it.
        XCTAssertFalse(strip.passesOn(CGPoint(x: 0, y: 400)))
        // The page at its own top cannot take a downward drag either.
        let (page, inner) = nested(horizontal: false)
        defer { withExtendedLifetime(page) {} }
        page.contentOffset = .zero
        XCTAssertFalse(inner.passesOn(CGPoint(x: 0, y: 400)))
    }

    func testANativeRouteBoundaryStopsChainingToThePage() throws {
        let (page, inner) = nested(horizontal: false)
        let owner = try XCTUnwrap(inner.superview)
        let p = Presenter(), route = NodeView(id: 3, kind: "view", presenter: p)
        let viewport = Viewport(frame: page.bounds)
        viewport.documentNode = route
        viewport.contentSize = viewport.bounds.size
        route.frame = viewport.bounds
        page.addSubview(viewport)
        viewport.addSubview(route)
        route.addSubview(owner)
        for behavior in ["auto", "contain", "none", "auto"] {
            route.style["overscroll_behavior_y"] = .string(behavior)
            XCTAssertEqual(inner.chains(CGPoint(x: 0, y: 400)), behavior == "auto", "\(behavior) applies even when the intervening route has no range")
        }
    }
}
#endif
