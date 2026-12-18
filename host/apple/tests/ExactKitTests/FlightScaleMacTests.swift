#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactFlights
@testable import ExactImages
@testable import ExactGradients

/// LLP 1013.000 D4.4 as amended (2026-10-05), on AppKit (`FlightScaleIOSTests`):
/// a flying view that is not an image keeps its own layout and is scaled
/// whole, its layer included, in a clip that is the shown box.
final class FlightScaleMacTests: XCTestCase {
    func testSiblingChangesDuringAFlightPreserveLandingAndKeyViewOrder() throws {
        _ = NSApplication.shared
        let preferences = DisplayPreferences.agent
        DisplayPreferences.agent = (false, false)
        defer { DisplayPreferences.agent = preferences }
        let cases: [(ids: [Int], exiting: Bool, flying: [Int])] = [
            ([4, 2, 3], false, [3]), ([5, 2, 3, 4], false, [3]), ([2, 3], false, [3]),
            ([4, 2, 3], true, [3]), ([4, 2, 3], true, [3, 4]),
        ]
        for (ids, exiting, flying) in cases {
            let p = Presenter()
            defer { p.reset() }
            p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 300)
            let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.autorecalculatesKeyViewLoop = false
            window.contentView = p.viewport
            defer { window.close() }
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 9, "kind": "view"],
                ["op": "create", "id": 2, "kind": "input"],
                ["op": "create", "id": 3, "kind": "input"],
                ["op": "create", "id": 4, "kind": "input"],
                ["op": "create", "id": 5, "kind": "input"],
                ["op": "create", "id": 6, "kind": "view"],
                ["op": "children", "id": 1, "ids": exiting ? [2, 3, 6, 4] : [2, 3, 4]],
                ["op": "roots", "ids": [1, 9]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
                ["op": "frame", "id": 9, "x": 300, "y": 200, "w": 50, "h": 30],
            ] + (2...5).map { ["op": "frame", "id": $0, "x": 10, "y": 10, "w": 200, "h": 30] }))
            let parent = try XCTUnwrap(p.views[1])
            let arriver = try XCTUnwrap(p.views[3])
            let decoration = NSView()
            parent.container.addSubview(decoration, positioned: .below, relativeTo: nil)
            p.apply(wireBatch(flying.map { ["op": "flight", "id": $0, "from": 9] } +
                (exiting ? [["op": "exit", "id": 6]] : [])))
            let slot = try XCTUnwrap(p.flights[3]?.slot)
            let overlay = try XCTUnwrap(p.flights[3]?.container)
            XCTAssertTrue(slot.superview === parent.container)
            XCTAssertTrue(p.isFlying(arriver))

            p.apply(wireBatch([["op": "children", "id": 1, "ids": ids]]))
            var expected = ids
            if exiting { expected.insert(6, at: 2) }
            let peers = parent.container.subviews.filter { $0 is NodeView || $0 is FlightSlot }
            XCTAssertEqual(peers.firstIndex { $0 === slot }, expected.firstIndex(of: 3))
            XCTAssertTrue(parent.container.subviews.first === decoration)
            XCTAssertTrue(window.contentView?.subviews.last === overlay, "the flight overlay stays above the viewport's content")
            p.apply(wireBatch(flying.reversed().map { ["op": "land", "id": $0] }))
            XCTAssertEqual(parent.container.subviews.compactMap { ($0 as? NodeView)?.id }, expected.map(UInt32.init))
            XCTAssertTrue(parent.container.subviews.first === decoration)
            if exiting {
                let ghost = try XCTUnwrap(parent.container.subviews.compactMap { $0 as? NodeView }.first { $0.id == 6 })
                XCTAssertTrue(ghost.paintGhost)
                XCTAssertGreaterThan(ghost.paintZPosition, arriver.paintZPosition)
            }
            p.syncKeyViewLoop()
            let stops = try ids.map { p.keyView(of: try XCTUnwrap(p.views[UInt32($0)])) }
            XCTAssertTrue(p.viewport.nextValidKeyView === stops.first)
            for (index, stop) in stops.enumerated() {
                XCTAssertTrue(stop.nextValidKeyView === stops[(index + 1) % stops.count], "Tab order for \(ids)")
            }
            let front = try XCTUnwrap(p.views[UInt32(ids.last!)])
            let hit = try XCTUnwrap(parent.hitTest(NSPoint(x: 20, y: 20)))
            XCTAssertTrue(hit === front || hit.isDescendant(of: front), "the last equal-rank sibling receives the hit")
        }
    }

    func testACardFliesScaledWholeInItsClipAndLandsAtItsLayout() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        card.applyStyle(["border_radius_top_left": 40, "border_radius_top_right": 40, "border_radius_bottom_left": 40, "border_radius_bottom_right": 40])
        let text = NodeView(id: 3, kind: "view", presenter: p)
        p.views[3] = text; card.container.addSubview(text)
        text.frame = NSRect(x: 100, y: 300, width: 200, height: 40)
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op)
        p.presentFlight(2, 0.5)
        p.flightsBatchApplied()
        // Halfway from (300, 600, 56, 84) to (0, 62, 402, 714) in the
        // unflipped content view: from y 190 to 98 in the flipped flight layer.
        let clip = try XCTUnwrap(card.superview as? FlightClip)
        XCTAssertEqual(clip.frame, NSRect(x: 150, y: 144, width: 229, height: 399))
        XCTAssertEqual(clip.layer?.masksToBounds, true)
        XCTAssertEqual(clip.layer?.cornerRadius ?? 0, 20, accuracy: 0.01, "0 and 40 mixed")
        // AppKit's geometry knows nothing of a layer's scale: the card keeps
        // its own frame at the clip's top left, and its layer is scaled about
        // that origin, so what Core Animation draws is the card scaled whole.
        let s = 229.0 / 402.0
        let cardLayer = try XCTUnwrap(card.layer)
        XCTAssertEqual(card.frame, NSRect(x: 0, y: 0, width: 402, height: 714), "its own size: its surface as laid out")
        XCTAssertEqual(cardLayer.anchorPoint, .zero)
        XCTAssertEqual(cardLayer.affineTransform(), CGAffineTransform(scaleX: s, y: s))
        XCTAssertEqual(text.frame, NSRect(x: 100, y: 300, width: 200, height: 40), "its child at its laid-out place, inside the scale")
        // AppKit laying the card out again keeps the flight's scale.
        card.needsLayout = true; card.layoutSubtreeIfNeeded()
        XCTAssertEqual(cardLayer.affineTransform(), CGAffineTransform(scaleX: s, y: s))
        p.landFlight(try XCTUnwrap(p.flights[2]))
        XCTAssertNil(clip.superview, "the clip goes")
        XCTAssertEqual(card.frame, NSRect(x: 0, y: 62, width: 402, height: 714))
        XCTAssertEqual(cardLayer.affineTransform(), .identity, "unscaled again")

        // Equal tall cards keep one clip radius. A percentage resolves to different lengths on the two axes.
        let rounded: NodeStyle = ["border_radius": ["pct": 25]]
        thumb.frame = CGRect(x: 100, y: 100, width: 100, height: 200)
        card.frame = CGRect(x: 200, y: 200, width: 100, height: 200)
        thumb.applyStyle(rounded)
        card.applyStyle(rounded)
        p.beginFlight(op)
        p.presentFlight(2, 0.5)
        p.flightsBatchApplied()
        let portraitClip = try XCTUnwrap(card.superview as? FlightClip)
        XCTAssertEqual(portraitClip.layer?.cornerRadius ?? 0, 25, accuracy: 0.01)
        p.landFlight(try XCTUnwrap(p.flights[2]))
    }

    /// A card that plays a transform animation flies by the flight's scale
    /// alone, about its top left: the animation comes off for the flight and
    /// goes back on, about the card's centre, when it lands.
    func testAFlightOwnsTheTransformOfACardThatAnimatesIt() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        let key = "pulse#0#transform.scale.x"
        p.apply(wireBatch([["op": "animations", "id": 2, "specs": [["id": key, "k": "transform.scale.x", "s": 0.0, "dl": 0.0,
            "d": 1.0, "n": -1.0, "t": [0.0, 1.0], "v": [0.5, 1.5], "c": [], "fill": 0.0]]]]))
        let cardLayer = try XCTUnwrap(card.layer)
        XCTAssertNotNil(cardLayer.animation(forKey: key))
        XCTAssertEqual(cardLayer.anchorPoint, CGPoint(x: 0.5, y: 0.5))
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        let s = 229.0 / 402.0
        XCTAssertNil(cardLayer.animation(forKey: key), "the flight's scale is the card's whole transform")
        XCTAssertEqual(cardLayer.anchorPoint, .zero)
        XCTAssertEqual(cardLayer.position, .zero, "at the clip's top left")
        XCTAssertEqual(cardLayer.affineTransform(), CGAffineTransform(scaleX: s, y: s))
        p.landFlight(try XCTUnwrap(p.flights[2]))
        XCTAssertNotNil(cardLayer.animation(forKey: key), "it plays again once landed")
        XCTAssertEqual(cardLayer.anchorPoint, CGPoint(x: 0.5, y: 0.5))
        XCTAssertEqual(cardLayer.position, CGPoint(x: card.frame.midX, y: card.frame.midY))
        XCTAssertEqual(cardLayer.affineTransform(), .identity)
    }

    /// A card that starts to leave while it flies is released and flies on;
    /// destroyed, nothing of the flight's hold on its transform is kept.
    func testACardDestroyedInFlightLeavesNoAnimationStateBehind() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        p.apply(wireBatch([["op": "exit", "id": 2]]))
        p.presentFlight(2, 0.75); p.flightsBatchApplied()
        p.apply(wireBatch([["op": "destroy", "id": 2]]))
        XCTAssertNil(p.flights[2])
        XCTAssertFalse(p.boxAnimations.tracks(2))
    }

    /// Caught mid-way, a flight flies on from its clip as shown, its rect and
    /// radius, with the content view unlayered as in an app: AppKit's
    /// geometry, which knows nothing of the card's scale, is the clip's.
    /// Its place gone before it lands, it goes back to the parent it flew
    /// from, where it lay at lift or where a frame op in flight put it,
    /// unscaled, and the clip goes, as on UIKit (`FlightScaleIOSTests`): the
    /// flight layer takes no clicks (LLP 1156.008.001 A2).
    func testAnInterruptedFlightAndALandingWithoutItsPlace() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        let card = NodeView(id: 2, kind: "view", presenter: p)
        p.views[2] = card; content.addSubview(card)
        card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        card.applyStyle(["border_radius_top_left": 40, "border_radius_top_right": 40, "border_radius_bottom_left": 40, "border_radius_bottom_right": 40])
        var op = BatchOp(op: .flight, nodeID: 2)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        let clip = try XCTUnwrap(card.superview as? FlightClip)
        let other = NodeView(id: 4, kind: "view", presenter: p)
        p.views[4] = other; content.addSubview(other)
        other.frame = NSRect(x: 10, y: 10, width: 100, height: 100)
        var again = BatchOp(op: .flight, nodeID: 4)
        again.payload["from"] = NSNumber(value: 2)
        p.beginFlight(again)
        let source = try XCTUnwrap(p.flights[4]?.source)
        XCTAssertEqual(source.rect.width, 229, accuracy: 0.01, "the clip's width, not the card's 402")
        XCTAssertEqual(source.rect.height, 399, accuracy: 0.01)
        XCTAssertEqual(source.radius, 20, accuracy: 0.01)
        let flight = try XCTUnwrap(p.flights[2])
        flight.slot?.removeFromSuperview()
        p.landFlight(flight)
        XCTAssertNil(clip.superview, "the clip goes")
        XCTAssertNil(card.flightLook)
        XCTAssertEqual(card.layer?.affineTransform() ?? .identity, .identity, "unscaled")
        XCTAssertTrue(card.superview === content, "in the parent it flew from")
        XCTAssertEqual(card.frame, NSRect(x: 0, y: 62, width: 402, height: 714), "where it lay at lift")
        // The flight begun from the card never lifted: landing it moves nothing.
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertTrue(other.superview === content)

        p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
        let moved = NSRect(x: 20, y: 80, width: 300, height: 500)
        p.applyFrame(card, moved)
        XCTAssertTrue(card.superview is FlightClip, "a frame op in flight goes to its slot")
        let second = try XCTUnwrap(p.flights[2])
        second.slot?.removeFromSuperview()
        p.landFlight(second)
        XCTAssertTrue(card.superview === content)
        XCTAssertEqual(card.frame, moved, "where the frame op put it")
    }

    /// The arriver's corners as its style says when it lands, not as they
    /// were at lift (`FlightScaleIOSTests`): a clipping box rounded in flight
    /// carries its radius on its layer once landed, and one whose radius
    /// changed in flight carries the new one, with or without its place.
    func testALandedArriverTakesTheCornersItsStyleGaveItInFlight() throws {
        func round(_ r: Double) -> NodeStyle {
            ["overflow_x": .string("hidden"), "overflow_y": .string("hidden"),
             "border_radius_top_left": .number(r), "border_radius_top_right": .number(r), "border_radius_bottom_left": .number(r), "border_radius_bottom_right": .number(r)]
        }
        func land(lifting from: Double, styled to: Double, keepPlace: Bool) throws -> CGFloat {
            let p = Presenter()
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
            let content = try XCTUnwrap(window.contentView)
            content.wantsLayer = true
            let thumb = NodeView(id: 1, kind: "view", presenter: p)
            p.views[1] = thumb; content.addSubview(thumb)
            thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
            let card = NodeView(id: 2, kind: "view", presenter: p)
            p.views[2] = card; content.addSubview(card)
            card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
            card.applyStyle(round(from)); card.applyBoxLayer()
            var op = BatchOp(op: .flight, nodeID: 2)
            op.payload["from"] = NSNumber(value: 1)
            p.beginFlight(op); p.presentFlight(2, 0.5); p.flightsBatchApplied()
            card.applyStyle(round(to))
            card.applyBoxLayer()
            let flight = try XCTUnwrap(p.flights[2])
            if !keepPlace { flight.slot?.removeFromSuperview() }
            p.landFlight(flight)
            XCTAssertNil(card.flightLook)
            return card.layer?.cornerRadius ?? -1
        }
        XCTAssertEqual(try land(lifting: 0, styled: 18, keepPlace: true), 18, accuracy: 0.01, "rounded in flight")
        XCTAssertEqual(try land(lifting: 40, styled: 18, keepPlace: true), 18, accuracy: 0.01, "the new radius, not the lift's")
        XCTAssertEqual(try land(lifting: 0, styled: 18, keepPlace: false), 18, accuracy: 0.01, "landed without its place")
    }

    /// Its clip as its style says when it lands: an image's interpolated
    /// radius, on a backing layer, clipped it, and it lands unclipped with its
    /// overflow visible; a box whose overflow changed in flight keeps the new
    /// one, its radius on its layer only where it clips; a scroller that
    /// reaches leaves the clip to its scroll view (`clipsItself`).
    func testALandedArriverTakesTheClipItsStyleGivesIt() throws {
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 402, height: 874), styleMask: [.borderless], backing: .buffered, defer: false)
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let thumb = NodeView(id: 1, kind: "view", presenter: p)
        p.views[1] = thumb; content.addSubview(thumb)
        thumb.frame = NSRect(x: 300, y: 600, width: 56, height: 84)
        thumb.applyStyle(["border_radius_top_left": 12, "border_radius_top_right": 12, "border_radius_bottom_left": 12, "border_radius_bottom_right": 12])
        let photo = NodeView(id: 6, kind: "image", presenter: p)
        p.views[6] = photo; content.addSubview(photo)
        photo.frame = NSRect(x: 0, y: 100, width: 402, height: 300)
        var op = BatchOp(op: .flight, nodeID: 6)
        op.payload["from"] = NSNumber(value: 1)
        p.beginFlight(op); p.presentFlight(6, 0.5); p.flightsBatchApplied()
        XCTAssertEqual(photo.layer?.masksToBounds, true, "flying clipped")
        p.landFlight(try XCTUnwrap(p.flights[6]))
        XCTAssertEqual(photo.layer?.masksToBounds, false, "its overflow is visible")
        XCTAssertFalse(photo.clipsToBounds)
        func style(_ o: String) -> NodeStyle {
            ["overflow_x": .string(o), "overflow_y": .string(o), "border_radius_top_left": 18, "border_radius_top_right": 18, "border_radius_bottom_left": 18, "border_radius_bottom_right": 18]
        }
        for (from, to) in [("hidden", "visible"), ("visible", "hidden")] {
            let card = NodeView(id: 2, kind: "view", presenter: p)
            p.views[2] = card; content.addSubview(card)
            card.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
            card.applyStyle(style(from)); card.applyBoxLayer()
            var fly = BatchOp(op: .flight, nodeID: 2)
            fly.payload["from"] = NSNumber(value: 1)
            p.beginFlight(fly); p.presentFlight(2, 0.5); p.flightsBatchApplied()
            card.applyStyle(style(to)); card.applyBoxLayer()
            p.landFlight(try XCTUnwrap(p.flights[2]))
            XCTAssertEqual(card.layer?.masksToBounds, to == "hidden", "\(from) → \(to) in flight")
            XCTAssertEqual(card.layer?.cornerRadius ?? -1, to == "hidden" ? 18 : 0, accuracy: 0.01, "its radius on its layer only where it clips")
            card.removeFromSuperview()
        }
        let pane = NodeView(id: 3, kind: "view", presenter: p)
        p.views[3] = pane; content.addSubview(pane)
        pane.frame = NSRect(x: 0, y: 62, width: 402, height: 714)
        pane.applyStyle(["overflow_x": .string("hidden"), "overflow_y": .string("auto")]); pane.applyBoxLayer()
        pane.setReach(NSEdgeInsets(top: 20, left: 0, bottom: 0, right: 0))
        XCTAssertFalse(pane.clipsToBounds)
        var fly = BatchOp(op: .flight, nodeID: 3)
        fly.payload["from"] = NSNumber(value: 1)
        p.beginFlight(fly); p.presentFlight(3, 0.5); p.flightsBatchApplied()
        p.landFlight(try XCTUnwrap(p.flights[3]))
        XCTAssertFalse(pane.clipsToBounds, "the strip its reach draws is not cut off")
        XCTAssertEqual(pane.layer?.masksToBounds, false)
    }

    func testZoomableScrollerKeepsZoomWhileItsOnlyChildFlies() throws {
        _ = NSApplication.shared
        let preferences = DisplayPreferences.agent
        DisplayPreferences.agent = (false, false)
        defer { DisplayPreferences.agent = preferences }
        let p = Presenter()
        defer { p.reset() }
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 400)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "scroll",
             "props": ["scrollZoom": "2"],
             "style": ["overflow_x": "auto", "overflow_y": "auto", "min_zoom": 1.0, "max_zoom": 4.0]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 300, "h": 300],
            ["op": "content", "id": 3, "w": 200, "h": 200],
            ["op": "frame", "id": 4, "x": 20, "y": 20, "w": 200, "h": 200],
        ]))
        let scroller = try XCTUnwrap(p.views[3])
        let sv = try XCTUnwrap(scroller.scroll)
        let child = try XCTUnwrap(p.views[4])
        XCTAssertEqual(sv.magnification, 2, accuracy: 0.01)
        XCTAssertTrue(sv.zoom?.child === child)

        // Start a flight on the scroller's only child, then apply another batch so `settleZoom` runs mid-flight.
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(child))
        p.apply(wireBatch([
            ["op": "frame", "id": 4, "x": 20, "y": 20, "w": 220, "h": 220],
            ["op": "content", "id": 3, "w": 220, "h": 220],
        ]))
        XCTAssertNotNil(sv.zoom, "flying the sole child must not drop zoom")
        XCTAssertEqual(sv.magnification, 2, accuracy: 0.01, "zoom scale stays at 2 while the child flies")
        XCTAssertTrue(sv.zoom?.child === child)
        XCTAssertEqual(p.flights[4]?.slot?.frame, NSRect(x: 0, y: 0, width: 220, height: 220),
                       "flying zoomed child's slot keeps document origin (0, 0)")

        // Adding a second sibling alongside the flying child still drops zoom (two children cannot zoom).
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view"],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "frame", "id": 5, "x": 0, "y": 220, "w": 100, "h": 40],
        ]))
        XCTAssertNil(sv.zoom, "a second child alongside a flying child drops zoom")
        XCTAssertEqual(sv.magnification, 1, accuracy: 0.01)

        // Removing the extra sibling and landing restores zoom cleanly.
        p.apply(wireBatch([
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "destroy", "id": 5],
            ["op": "land", "id": 4],
            ["op": "props", "id": 3, "set": ["scrollZoom": "2.5"]],
        ]))
        XCTAssertFalse(p.isFlying(child))
        XCTAssertEqual(sv.magnification, 2.5, accuracy: 0.01)
        XCTAssertTrue(sv.zoom?.child === child)
    }

    private struct MacImageFlightFixture {
        let rootDir: URL
        let presenter: Presenter
        let loader: RasterLoader
        let resolver: AssetResolver
        let window: NSWindow
        let savedPrefs: (Bool, Bool)?
        func land(_ view: NodeView) {
            view.loadGeneration += 1
            loader.load(view, source: "photo.png", resolver: resolver)
            let end = Date(timeIntervalSinceNow: 5)
            while view.raster == nil && Date() < end {
                RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01))
            }
        }
        func teardown() {
            loader.shutdown()
            withExtendedLifetime(resolver) {}
            presenter.reset()
            window.close()
            DisplayPreferences.agent = savedPrefs
            try? FileManager.default.removeItem(at: rootDir)
        }
    }

    private func makeMacImageFlightFixture(alpha: CGFloat = 1) throws -> MacImageFlightFixture {
        _ = NSApplication.shared
        let savedPrefs = DisplayPreferences.agent
        DisplayPreferences.agent = (false, false)
        let rootDir = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-flight-letterbox-mac-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: rootDir, withIntermediateDirectories: false)
        let ctx = try XCTUnwrap(CGContext(data: nil, width: 300, height: 200, bitsPerComponent: 8, bytesPerRow: 300 * 4,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.setFillColor(red: 0.9, green: 0.88, blue: 0.8, alpha: alpha); ctx.fill(CGRect(x: 0, y: 0, width: 300, height: 200))
        let dest = try XCTUnwrap(CGImageDestinationCreateWithURL(rootDir.appendingPathComponent("photo.png") as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(dest, try XCTUnwrap(ctx.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(dest))
        let p = Presenter(), loader = RasterLoader(), resolver = AssetResolver(root: rootDir)
        p.viewport.frame = NSRect(x: 0, y: 0, width: 700, height: 800)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        return MacImageFlightFixture(rootDir: rootDir, presenter: p, loader: loader, resolver: resolver, window: window, savedPrefs: savedPrefs)
    }

    private func renderMacPixel(_ view: NodeView, x: Int, y: Int) throws -> [UInt8] {
        let w = Int(view.bounds.width.rounded()), h = Int(view.bounds.height.rounded())
        let ctx = try XCTUnwrap(CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        try XCTUnwrap(view.layer).render(in: ctx)
        let bytes = try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self).advanced(by: 4 * (y * w + x))
        return Array(UnsafeBufferPointer(start: bytes, count: 4))
    }

    private static let roundedCoverStyle: [String: Any] = [
        "object_fit": "cover",
        "background_color": [30, 53, 69, 255],
        "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
        "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0,
    ]

    func testContainToCoverImageFlightHidesPlaceholderAndRoundsPhotoLayer() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let card = try XCTUnwrap(p.views[4])
        weak let lifted = try XCTUnwrap(card.flightLook)
        card.displayIfNeeded()
        XCTAssertNil(card.layer?.backgroundColor, "placeholder fill stays clear on frame 0 before arriver raster lands")
        XCTAssertNil(card.boxFill, "placeholder fill sublayer stays clear on frame 0")
        fx.land(card)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        card.displayIfNeeded()
        XCTAssertNil(card.layer?.backgroundColor)
        XCTAssertNil(card.boxFill)
        XCTAssertEqual(card.layer?.cornerRadius ?? -1, 4.0, accuracy: 0.05)
        XCTAssertTrue(try XCTUnwrap(card.flightLook) === lifted)
        let cardImg = try XCTUnwrap(card.imageLayer)
        XCTAssertEqual(cardImg.cornerRadius, 4.0, accuracy: 0.05)
        XCTAssertTrue(cardImg.masksToBounds)
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertNil(lifted)
        XCTAssertNotNil(card.layer?.backgroundColor ?? card.boxFill?.backgroundColor, "landing restores the card's background color")
    }

    func testCoverToContainImageFlightUnroundsPhotoLayerEdges() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let viewer = try XCTUnwrap(p.views[4])
        let openImg = try XCTUnwrap(viewer.imageLayer)
        XCTAssertEqual(openImg.cornerRadius, 12.0, accuracy: 0.05)
        XCTAssertTrue(openImg.masksToBounds)
        p.landFlight(try XCTUnwrap(p.flights[4]))
    }

    func testContainImageMattePreservedOnArriverButDoesNotExposeCoverPlaceholder() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain", "background_color": [0, 0, 0, 255]]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 100.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": ["object_fit": "contain", "background_color": [255, 255, 255, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 20.0, "y": 100.0, "w": 300.0, "h": 400.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let matte = try XCTUnwrap(p.views[4])
        fx.land(matte)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        matte.displayIfNeeded()
        XCTAssertNotNil(matte.layer?.backgroundColor ?? matte.boxFill?.backgroundColor, "an intentional matte stays painted")
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let card = try XCTUnwrap(p.views[5])
        fx.land(card)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0]]))
        card.displayIfNeeded()
        XCTAssertNil(card.layer?.backgroundColor)
        XCTAssertNil(card.boxFill)
        XCTAssertEqual(try XCTUnwrap(card.imageLayer).cornerRadius, 4.0, accuracy: 0.05)
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testFractionalPixelGridCoverCardMatchesSnappedCoverage() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.25, "y": 20.25, "w": 100.75, "h": 66.75],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let frac = try XCTUnwrap(p.views[4])
        fx.land(frac)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        frac.displayIfNeeded()
        XCTAssertNil(frac.layer?.backgroundColor)
        XCTAssertNil(frac.boxFill)
        XCTAssertEqual(try XCTUnwrap(frac.imageLayer).cornerRadius, 4.0, accuracy: 0.05)
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": ["object_fit": "cover", "background_color": [220, 40, 40, 255]]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 40.0, "y": 200.0, "w": 160.0, "h": 120.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let cover2 = try XCTUnwrap(p.views[5])
        fx.land(cover2)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0]]))
        cover2.displayIfNeeded()
        XCTAssertNotNil(cover2.layer?.backgroundColor ?? cover2.boxFill?.backgroundColor,
                        "fractional cover-to-cover flight preserves destination background")
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testRoundedContainAndPartialCornerImageFlightMatchesRestingCorners() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let topRoundedCover: [String: Any] = [
            "object_fit": "cover",
            "background_color": [30, 53, 69, 255],
            "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 0.0, "border_radius_bottom_left": 0.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image",
             "style": ["object_fit": "contain", "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
                       "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 500.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": topRoundedCover],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let topCard = try XCTUnwrap(p.views[4])
        fx.land(topCard)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertEqual(try XCTUnwrap(topCard.imageLayer).cornerRadius, 0.0, accuracy: 0.01)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        let topImg = try XCTUnwrap(topCard.imageLayer)
        XCTAssertEqual(topImg.cornerRadius, 16.0, accuracy: 0.05)
        XCTAssertEqual(topImg.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "top-only rounded destination rounds only the top corners of imageLayer")
        XCTAssertEqual(topCard.layer?.cornerRadius ?? -1, 16.0, accuracy: 0.05)
        XCTAssertEqual(topCard.layer?.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "outer layer shares the top-only mask so bottom corners stay square")
        p.landFlight(try XCTUnwrap(p.flights[4]))
    }

    func testTopRoundedCoverToAllRoundedContainPreservesTopMaskAtLift() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let topRoundedCover: [String: Any] = [
            "object_fit": "cover",
            "background_color": [30, 53, 69, 255],
            "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 0.0, "border_radius_bottom_left": 0.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 4, "kind": "image", "style": topRoundedCover],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [4, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[4]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image",
             "style": ["object_fit": "contain", "overflow_x": "hidden", "overflow_y": "hidden",
                       "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
                       "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 10.0, "y": 80.0, "w": 300.0, "h": 500.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let allRounded = try XCTUnwrap(p.views[5])
        allRounded.displayIfNeeded()
        XCTAssertEqual(allRounded.layer?.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "applyBoxLayer must not overwrite the flight's blended maskedCorners on frame 0")
        p.landFlight(try XCTUnwrap(p.flights[5]))
        XCTAssertEqual(allRounded.layer?.maskedCorners, NodeView.allFlightCorners,
                       "landing restores all four corners on the destination layer")
    }

    func testNearEdgeRoundedContainAndNonImageSourcePreserveBoxClip() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image",
             "style": ["object_fit": "contain", "border_radius_top_left": 24.0, "border_radius_top_right": 24.0,
                       "border_radius_bottom_right": 24.0, "border_radius_bottom_left": 24.0]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 300.0, "h": 204.0],
            ["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let near = try XCTUnwrap(p.views[4])
        fx.land(near)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertEqual(near.layer?.cornerRadius ?? -1, 24.0, accuracy: 0.05)
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view",
             "style": ["border_radius_top_left": 24.0, "border_radius_top_right": 24.0,
                       "border_radius_bottom_right": 24.0, "border_radius_bottom_left": 24.0]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "frame", "id": 5, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
        ]))
        p.apply(wireBatch([
            ["op": "flight", "id": 6, "from": 5], ["op": "destroy", "id": 5],
            ["op": "create", "id": 6, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [4, 6]],
            ["op": "frame", "id": 6, "x": 10.0, "y": 80.0, "w": 300.0, "h": 204.0],
            ["op": "present", "id": 6, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let dest = try XCTUnwrap(p.views[6])
        fx.land(dest)
        p.apply(wireBatch([["op": "present", "id": 6, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertEqual(dest.layer?.cornerRadius ?? -1, 24.0, accuracy: 0.05)
        p.landFlight(try XCTUnwrap(p.flights[6]))
    }

    func testTransparentCoverBitmapKeepsInsidePhotoFillWithoutLetterboxBars() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": ["object_fit": "cover", "background_color": [255, 0, 0, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let redCover = try XCTUnwrap(p.views[4])
        fx.land(redCover)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        redCover.displayIfNeeded()
        XCTAssertNil(redCover.layer?.backgroundColor)
        XCTAssertNil(redCover.boxFill)
        XCTAssertNotNil(try XCTUnwrap(redCover.imageLayer).backgroundColor)
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertNotNil(redCover.layer?.backgroundColor ?? redCover.boxFill?.backgroundColor)
        XCTAssertNil(redCover.imageLayer?.backgroundColor)
    }

    func testInterruptedPartialCornersAndFractionalCoverPreserveGeometry() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let topOnly: [String: Any] = [
            "object_fit": "cover", "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 0.0, "border_radius_bottom_left": 0.0,
        ]
        let bottomOnly: [String: Any] = [
            "object_fit": "cover", "border_radius_top_left": 0.0, "border_radius_top_right": 0.0,
            "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": topOnly],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let b = try XCTUnwrap(p.views[4])
        fx.land(b)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": bottomOnly],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let c = try XCTUnwrap(p.views[5])
        XCTAssertEqual(try XCTUnwrap(c.imageLayer).maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner])
        p.landFlight(try XCTUnwrap(p.flights[5]))

        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 6]],
            ["op": "frame", "id": 6, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
        ]))
        fx.land(try XCTUnwrap(p.views[6]))
        p.apply(wireBatch([
            ["op": "flight", "id": 7, "from": 6], ["op": "destroy", "id": 6],
            ["op": "create", "id": 7, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 7]],
            ["op": "frame", "id": 7, "x": 10.25, "y": 20.25, "w": 100.75, "h": 66.75],
            ["op": "present", "id": 7, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let frac = try XCTUnwrap(p.views[7])
        fx.land(frac)
        p.apply(wireBatch([["op": "present", "id": 7, "property": "flight", "x": 1.0, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 8, "from": 7], ["op": "destroy", "id": 7],
            ["op": "create", "id": 8, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 8]],
            ["op": "frame", "id": 8, "x": 40.0, "y": 200.0, "w": 160.0, "h": 120.0],
            ["op": "present", "id": 8, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let last = try XCTUnwrap(p.views[8])
        XCTAssertFalse(last.flightLook?.hideBoxFill ?? true)
        p.landFlight(try XCTUnwrap(p.flights[8]))

        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [5, 8, 9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
        ]))
        fx.land(try XCTUnwrap(p.views[9]))
        p.apply(wireBatch([
            ["op": "flight", "id": 10, "from": 9], ["op": "destroy", "id": 9],
            ["op": "create", "id": 10, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 8, 10]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 10, "property": "flight", "x": 0.75, "y": 0.0],
        ]))
        let wideDest = try XCTUnwrap(p.views[10])
        fx.land(wideDest)
        p.apply(wireBatch([["op": "present", "id": 10, "property": "flight", "x": 0.75, "y": 0.0]]))
        XCTAssertTrue(wideDest.flightLook?.coversBox ?? false,
                      "mid-flight interpolated image that already fills shown marks coversBox true")
        p.landFlight(try XCTUnwrap(p.flights[10]))
    }

    func testSymbolImageFlightPreservesBackgroundFill() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 500.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image",
             "props": ["imageSource": "symbol:sf/heart.fill", "symbolName": "heart.fill"],
             "style": ["object_fit": "cover", "background_color": [220, 40, 40, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 40.0, "y": 200.0, "w": 80.0, "h": 80.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let sym = try XCTUnwrap(p.views[4])
        sym.displayIfNeeded()
        XCTAssertTrue(sym.hasSymbolLeaf)
        XCTAssertFalse(sym.flightLook?.hideBoxFill ?? true)
        XCTAssertNotNil(sym.layer?.backgroundColor ?? sym.boxFill?.backgroundColor)
        p.landFlight(try XCTUnwrap(p.flights[4]))
    }

    func testGradientPlaceholderHiddenDuringContainCoverImageFlightAndRestored() throws {
        ExactGradients.install()
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let gradientCard: [String: Any] = [
            "object_fit": "cover",
            "background_image": ["linear": 180.0, "stops": [0.0, 30.0, 53.0, 69.0, 255.0, 1.0, 12.0, 24.0, 36.0, 255.0]],
            "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": gradientCard],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let gradCard = try XCTUnwrap(p.views[4])
        fx.land(gradCard)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        gradCard.displayIfNeeded()
        XCTAssertNil(gradCard.boxGradient, "gradient placeholder sublayer stays hidden during contain-to-cover flight")
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertNotNil(gradCard.boxGradient, "landing restores the gradient placeholder sublayer")
    }

    func testBackgroundColorAnimationHiddenDuringHideBoxFillAndRestored() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let pulse: [String: Any] = ["id": "pulse", "k": "backgroundColor", "s": 0.0, "dl": 0.0, "d": 1.0, "n": 100.0,
                                    "t": [0.0, 1.0], "v": [[30, 53, 69, 255], [12, 24, 36, 255]], "c": [], "fill": 3.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image",
             "style": ["object_fit": "cover", "background_color": [30, 53, 69, 255],
                       "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
                       "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "animations", "id": 4, "specs": [pulse]],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let pulseCard = try XCTUnwrap(p.views[4])
        fx.land(pulseCard)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertTrue(pulseCard.flightLook?.hideBoxFill == true)
        XCTAssertNil(pulseCard.layer?.animation(forKey: "pulse"),
                     "backgroundColor CA animation stays suppressed while hideBoxFill is active")
        XCTAssertNil(pulseCard.boxFill?.animation(forKey: "pulse"))
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertTrue(pulseCard.layer?.animation(forKey: "pulse") != nil || pulseCard.boxFill?.animation(forKey: "pulse") != nil,
                      "landing restores the backgroundColor CA animation")
    }

    func testMixedAndPartialCornerFlightsInterpolatePerCornerSmoothly() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        var top = Self.roundedCoverStyle
        top["border_radius_bottom_left"] = 0.0; top["border_radius_bottom_right"] = 0.0
        var bottom = Self.roundedCoverStyle
        bottom["border_radius_top_left"] = 0.0; bottom["border_radius_top_right"] = 0.0
        var unequal = Self.roundedCoverStyle
        unequal["border_radius_top_left"] = 4.0; unequal["border_radius_bottom_left"] = 4.0
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": top],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        fx.land(try XCTUnwrap(p.views[4]))
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": bottom],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.499, "y": 0.0],
        ]))
        let mid = try XCTUnwrap(p.views[5])
        fx.land(mid)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.499, "y": 0.0]]))
        let rBefore = try XCTUnwrap(mid.flightLook?.imageEdge.radii)
        XCTAssertTrue(mid.imageLayer?.mask is CAShapeLayer, "mixed partial corners render via per-corner shape mask")
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.501, "y": 0.0]]))
        let rAfter = try XCTUnwrap(mid.flightLook?.imageEdge.radii)
        XCTAssertEqual(abs(rAfter.topLeft.width - rBefore.topLeft.width), 0.016, accuracy: 0.005)
        XCTAssertEqual(abs(rAfter.bottomLeft.width - rBefore.bottomLeft.width), 0.032, accuracy: 0.005)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 1.2, "y": 0.0]]))
        XCTAssertGreaterThanOrEqual(mid.flightLook?.imageEdge.radii.topLeft.width ?? -1, 0)
        p.landFlight(try XCTUnwrap(p.flights[5]))

        p.apply(wireBatch([
            ["op": "flight", "id": 6, "from": 5], ["op": "destroy", "id": 5],
            ["op": "create", "id": 6, "kind": "image", "style": unequal],
            ["op": "children", "id": 3, "ids": [6]],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 6, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let uneven = try XCTUnwrap(p.views[6])
        fx.land(uneven)
        p.apply(wireBatch([["op": "present", "id": 6, "property": "flight", "x": 1.0, "y": 0.0]]))
        uneven.displayIfNeeded()
        let flyingPx = try renderMacPixel(uneven, x: 3, y: 3)
        p.landFlight(try XCTUnwrap(p.flights[6]))
        uneven.displayIfNeeded()
        let landedPx = try renderMacPixel(uneven, x: 3, y: 3)
        XCTAssertEqual(flyingPx[3], landedPx[3], "unequal [4,16,16,4] corners match resting clip at landing")

        p.apply(wireBatch([
            ["op": "flight", "id": 7, "from": 6], ["op": "destroy", "id": 6],
            ["op": "create", "id": 7, "kind": "image", "style": ["object_fit": "cover"]],
            ["op": "children", "id": 3, "ids": [7]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 7, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let square = try XCTUnwrap(p.views[7])
        p.landFlight(try XCTUnwrap(p.flights[7]))
        XCTAssertEqual(square.layer?.maskedCorners, NodeView.allFlightCorners,
                       "landing on a square box resets layer.maskedCorners")
    }

    func testInterruptedCoveredTranslucentFlightPreservesBlendedFillAlpha() throws {
        let fx = try makeMacImageFlightFixture(alpha: 0.5)
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.75, "y": 0.0],
        ]))
        let first = try XCTUnwrap(p.views[4])
        fx.land(first)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.75, "y": 0.0]]))
        first.displayIfNeeded()
        XCTAssertTrue(first.flightLook?.coversBox == true)
        let beforePx = try renderMacPixel(first, x: 100, y: 100)
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let second = try XCTUnwrap(p.views[5])
        fx.land(second)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0]]))
        second.displayIfNeeded()
        XCTAssertTrue(second.flightLook?.hideBoxFill == true)
        XCTAssertEqual(second.imageLayer?.backgroundColor?.alpha ?? -1, 0.75, accuracy: 0.02)
        let afterPx = try renderMacPixel(second, x: 100, y: 100)
        XCTAssertEqual(afterPx, beforePx, "interrupting a covered translucent flight preserves blended fill without flashing")
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testRoundedCoverToMatteAndAnimatedContainMattePreserveCornersAndMatte() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let pulse: [String: Any] = ["id": "pulse", "k": "backgroundColor", "s": 0.0, "dl": 0.0, "d": 1.0, "n": 100.0,
                                    "t": [0.0, 1.0], "v": [[220, 0, 0, 255], [220, 0, 0, 255]], "c": [], "fill": 3.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": Self.roundedCoverStyle],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image",
             "style": ["object_fit": "contain", "background_color": [255, 255, 255, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 500.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let matted = try XCTUnwrap(p.views[4])
        fx.land(matted)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertFalse(matted.flightLook?.hideBoxFill ?? true, "white contain matte stays visible")
        XCTAssertEqual(try XCTUnwrap(matted.imageLayer).cornerRadius, 12.0, accuracy: 0.05,
                       "photo corners interpolate smoothly even while preserving a contain matte")
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 500.0],
            ["op": "animations", "id": 5, "specs": [pulse]],
            ["op": "present", "id": 5, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let animMatte = try XCTUnwrap(p.views[5])
        fx.land(animMatte)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertFalse(animMatte.flightLook?.hideBoxFill ?? true,
                       "contain matte supplied by a backgroundColor animation stays un-suppressed")
        XCTAssertNotNil(animMatte.layer?.animation(forKey: "pulse"))
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testInterruptedSquareFlightAndExitingHiddenFlightCleanup() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        var top = Self.roundedCoverStyle
        top["border_radius_bottom_left"] = 0.0; top["border_radius_bottom_right"] = 0.0
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": ["object_fit": "cover"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        fx.land(try XCTUnwrap(p.views[4]))
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": top],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let partial = try XCTUnwrap(p.views[5])
        fx.land(partial)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertEqual(partial.layer?.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "interrupted square flight does not leak allFlightCorners into a top-only destination")
        XCTAssertEqual(partial.imageLayer?.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner])

        p.apply(wireBatch([
            ["op": "style", "id": 5, "style": ["visibility": "hidden"]],
            ["op": "exit", "id": 5],
            ["op": "land", "id": 5],
        ]))
        XCTAssertNil(p.views[5])
        XCTAssertFalse(p.boxAnimations.tracks(5), "landing a CSS-hidden exiting ghost must not re-insert into boxAnimations.hiddenBoxes")
        p.apply(wireBatch([["op": "destroy", "id": 5]]))
        XCTAssertFalse(p.boxAnimations.tracks(5))
    }

    func testBorderedCoverSuppressesPlaceholderWhilePaddedMattePreservesFill() throws {
        let fx = try makeMacImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        var borderedCover = Self.roundedCoverStyle
        borderedCover["border_width"] = 1.0
        borderedCover["border_color_top"] = [255, 255, 255, 80]
        borderedCover["border_color_right"] = [255, 255, 255, 80]
        borderedCover["border_color_bottom"] = [255, 255, 255, 80]
        borderedCover["border_color_left"] = [255, 255, 255, 80]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": borderedCover],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "content", "id": 4, "x": 1.0, "y": 1.0, "w": 328.0, "h": 208.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let bordered = try XCTUnwrap(p.views[4])
        fx.land(bordered)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        bordered.displayIfNeeded()
        XCTAssertTrue(bordered.flightLook?.hideBoxFill == true, "hairline-bordered cover card suppresses placeholder letterbox bars")
        XCTAssertNil(bordered.layer?.backgroundColor)
        XCTAssertNil(bordered.boxFill)
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": borderedCover],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "content", "id": 5, "x": 13.0, "y": 13.0, "w": 304.0, "h": 184.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let polaroid = try XCTUnwrap(p.views[5])
        fx.land(polaroid)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertFalse(polaroid.flightLook?.hideBoxFill ?? true, "padded Polaroid cover frame keeps its intentional matte")
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testAuthoredMasksEllipticalPercentCornerShapeAndInterruptedGradientContinuity() throws {
        ExactGradients.install()
        let fx = try makeMacImageFlightFixture(alpha: 0.5)
        defer { fx.teardown() }
        let p = fx.presenter
        let fullClip: [String: Any] = ["rule": "nonzero", "commands": [
            ["M", [0.0, 0.0]], ["L", [300.0, 0.0]], ["L", [300.0, 200.0]], ["L", [0.0, 200.0]], ["Z"],
        ]]
        let opaqueMask: [String: Any] = ["linear": 180.0, "stops": [0.0, 0.0, 0.0, 0.0, 255.0, 1.0, 0.0, 0.0, 0.0, 255.0]]
        var clipStyle: [String: Any] = [
            "object_fit": "cover", "background_color": [30, 53, 69, 255],
            "border_radius_top_left": 4.0, "border_radius_top_right": 32.0,
            "border_radius_bottom_right": 32.0, "border_radius_bottom_left": 4.0,
            "clip_path": fullClip,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "image", "style": clipStyle],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 700.0, "h": 800.0],
        ]))
        fx.land(try XCTUnwrap(p.views[2]))
        p.views[2]?.displayIfNeeded()
        let restClipPx = try renderMacPixel(try XCTUnwrap(p.views[2]), x: 3, y: 3)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "style": clipStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let clipped = try XCTUnwrap(p.views[4])
        fx.land(clipped)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        clipped.displayIfNeeded()
        XCTAssertEqual(try renderMacPixel(clipped, x: 3, y: 3)[3], restClipPx[3],
                       "authored clip-path composes with unequal [4,32,32,4] flight outline")
        p.landFlight(try XCTUnwrap(p.flights[4]))

        clipStyle.removeValue(forKey: "clip_path")
        clipStyle["mask_image"] = opaqueMask
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "style": clipStyle],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let masked = try XCTUnwrap(p.views[5])
        fx.land(masked)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0]]))
        masked.displayIfNeeded()
        XCTAssertEqual(try renderMacPixel(masked, x: 3, y: 3)[3], restClipPx[3],
                       "authored mask-image composes with unequal [4,32,32,4] flight outline")
        p.landFlight(try XCTUnwrap(p.flights[5]))

        let ellipseStyle: [String: Any] = ["object_fit": "cover", "border_radius": ["pct": 50.0]]
        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "image", "style": ellipseStyle],
            ["op": "children", "id": 3, "ids": [6]],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
        ]))
        let ellSrc = try XCTUnwrap(p.views[6])
        fx.land(ellSrc); ellSrc.displayIfNeeded()
        let restEllPx = try renderMacPixel(ellSrc, x: 10, y: 21)
        p.apply(wireBatch([
            ["op": "flight", "id": 7, "from": 6], ["op": "destroy", "id": 6],
            ["op": "create", "id": 7, "kind": "image", "style": ellipseStyle],
            ["op": "children", "id": 3, "ids": [7]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "present", "id": 7, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let ellDst = try XCTUnwrap(p.views[7])
        fx.land(ellDst)
        p.apply(wireBatch([["op": "present", "id": 7, "property": "flight", "x": 0.5, "y": 0.0]]))
        ellDst.displayIfNeeded()
        XCTAssertEqual(ellDst.flightLook?.boxRadii.topLeft, CGSize(width: 100, height: 50))
        XCTAssertEqual(try renderMacPixel(ellDst, x: 10, y: 21)[3], restEllPx[3],
                       "50% border-radius on 200x100 keeps elliptical vertical radius during flight")
        p.landFlight(try XCTUnwrap(p.flights[7]))

        let bevelStyle: [String: Any] = ["object_fit": "cover", "border_radius": 32.0, "corner_shape": [0.0, 0.0, 0.0, 0.0]]
        let roundStyle: [String: Any] = ["object_fit": "cover", "border_radius": 32.0]
        p.apply(wireBatch([
            ["op": "create", "id": 8, "kind": "image", "style": bevelStyle],
            ["op": "children", "id": 3, "ids": [8]],
            ["op": "frame", "id": 8, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
        ]))
        let bevelSrc = try XCTUnwrap(p.views[8])
        fx.land(bevelSrc); bevelSrc.displayIfNeeded()
        let bevelRestPx = try renderMacPixel(bevelSrc, x: 12, y: 10)
        p.apply(wireBatch([
            ["op": "flight", "id": 9, "from": 8], ["op": "destroy", "id": 8],
            ["op": "create", "id": 9, "kind": "image", "style": roundStyle],
            ["op": "children", "id": 3, "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "present", "id": 9, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let morph = try XCTUnwrap(p.views[9])
        fx.land(morph)
        p.apply(wireBatch([["op": "present", "id": 9, "property": "flight", "x": 0.0, "y": 0.0]]))
        morph.displayIfNeeded()
        XCTAssertEqual(try renderMacPixel(morph, x: 12, y: 10)[3], bevelRestPx[3],
                       "bevel-to-round flight preserves source corner-shape at p=0")
        p.landFlight(try XCTUnwrap(p.flights[9]))

        let gradCard: [String: Any] = [
            "object_fit": "cover",
            "background_image": ["linear": 180.0, "stops": [0.0, 255.0, 0.0, 0.0, 255.0, 1.0, 255.0, 0.0, 0.0, 255.0]],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "image", "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [10]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
        ]))
        fx.land(try XCTUnwrap(p.views[10]))
        p.apply(wireBatch([
            ["op": "flight", "id": 11, "from": 10], ["op": "destroy", "id": 10],
            ["op": "create", "id": 11, "kind": "image", "style": gradCard],
            ["op": "children", "id": 3, "ids": [11]],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 11, "property": "flight", "x": 0.75, "y": 0.0],
        ]))
        let g1 = try XCTUnwrap(p.views[11])
        fx.land(g1)
        p.apply(wireBatch([["op": "present", "id": 11, "property": "flight", "x": 0.75, "y": 0.0]]))
        g1.displayIfNeeded()
        let beforeGradPx = try renderMacPixel(g1, x: 100, y: 100)
        p.apply(wireBatch([
            ["op": "flight", "id": 12, "from": 11], ["op": "destroy", "id": 11],
            ["op": "create", "id": 12, "kind": "image", "style": gradCard],
            ["op": "children", "id": 3, "ids": [12]],
            ["op": "frame", "id": 12, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 12, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let g2 = try XCTUnwrap(p.views[12])
        fx.land(g2)
        p.apply(wireBatch([["op": "present", "id": 12, "property": "flight", "x": 0.0, "y": 0.0]]))
        g2.displayIfNeeded()
        XCTAssertTrue(g2.flightLook?.hideBoxFill == true)
        XCTAssertEqual(try renderMacPixel(g2, x: 100, y: 100), beforeGradPx,
                       "interrupting a covered translucent gradient-placeholder flight preserves suppression")
        p.landFlight(try XCTUnwrap(p.flights[12]))
        XCTAssertNotNil(g2.boxGradient)
    }
}
#endif
