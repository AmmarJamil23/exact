#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactFlights
@testable import ExactImages
@testable import ExactGradients

/// LLP 1013.000 D4 on UIKit: a flying image moves in points from where its
/// leaver drew it to where it draws, the flight layer is above every ranked
/// sibling of its presentation root, and a flight from an overlay above the
/// routes into a route flies above that overlay.
final class FlightsIOSTests: XCTestCase {
    private var window: UIWindow!
    override func tearDown() { window?.isHidden = true; window = nil; super.tearDown() }
    private func presenter() -> Presenter {
        let p = Presenter()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        return p
    }

    func testAFlightDoesNotStoreAnEmptyPanelsTemporaryAccessibilitySuppression() throws {
        for authoredHidden in [false, true] {
            let p = presenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
                ["op": "create", "id": 2, "kind": "view", "props": ["testId": "panel", "accessibilityRole": "tabpanel"]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
                ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 300.0]]))
            let panel = try XCTUnwrap(p.views[2])
            panel.accessibilityElementsHidden = authoredHidden
            p.navigationHost.tabPanels = [panel.id]
            XCTAssertTrue(panel.accessibilityElementsHidden)
            let flight = Flight(id: panel.id, source: FlightSource(rect: panel.convert(panel.bounds, to: nil), radius: 0))
            p.flights[panel.id] = flight
            p.flightsBatchApplied()
            XCTAssertTrue(p.isFlying(panel))
            XCTAssertTrue(panel.accessibilityElementsHidden, "a flying view stays suppressed")
            p.landFlight(flight)
            XCTAssertFalse(p.isFlying(panel))
            XCTAssertTrue(panel.accessibilityElementsHidden, "the landed empty shell stays suppressed")
            panel.addSubview(UILabel())
            XCTAssertEqual(panel.accessibilityElementsHidden, authoredHidden, "landing restores the stored setting")
        }
    }

    /// A photo whose thumbnail is `cover` in a 326×245 box opens into a
    /// `contain` 402×874 box (Signal Clone's viewer). Each end is exactly
    /// its own drawing, and between them the drawn rectangle is the straight
    /// mix of the two: never taller than both ends, as the mix of fractions
    /// was (377 pt mid-flight against 245 and 301).
    func testAFlyingImageMovesInPointsBetweenItsTwoDrawings() {
        let from = CGSize(width: 326, height: 245), to = CGSize(width: 402, height: 874)
        let a = CGRect(x: (from.width - from.height * 4 / 3) / 2, y: 0, width: from.height * 4 / 3, height: from.height)
        let b = CGRect(x: 0, y: (to.height - to.width * 3 / 4) / 2, width: to.width, height: to.width * 3 / 4)
        let start = CGRect(x: a.minX / from.width, y: 0, width: a.width / from.width, height: 1)
        let end = CGRect(x: 0, y: b.minY / to.height, width: 1, height: b.height / to.height)
        func close(_ r: CGRect, _ s: CGRect, _ what: String) {
            XCTAssertEqual(r.minX, s.minX, accuracy: 0.01, what); XCTAssertEqual(r.minY, s.minY, accuracy: 0.01, what)
            XCTAssertEqual(r.width, s.width, accuracy: 0.01, what); XCTAssertEqual(r.height, s.height, accuracy: 0.01, what)
        }
        close(NodeView.interpolateFlightRect(from: from, fit: start, to: to, fit: end, progress: 0), a, "frame 0 is the leaver's drawing")
        close(NodeView.interpolateFlightRect(from: from, fit: start, to: to, fit: end, progress: 1), b, "the last frame is the arriver's")
        for p in stride(from: CGFloat(0.1), through: 0.9, by: 0.1) {
            let r = NodeView.interpolateFlightRect(from: from, fit: start, to: to, fit: end, progress: p)
            XCTAssertEqual(r.height, a.height + (b.height - a.height) * p, accuracy: 0.01, "height is linear at \(p)")
            XCTAssertEqual(r.width, a.width + (b.width - a.width) * p, accuracy: 0.01, "width is linear at \(p)")
            XCTAssertLessThanOrEqual(r.height, max(a.height, b.height) + 0.01, "no bulge at \(p)")
        }
        // A spring's overshoot carries the drawing past the end, as it does the box.
        let over = NodeView.interpolateFlightRect(from: from, fit: start, to: to, fit: end, progress: 1.05)
        XCTAssertEqual(over.width, b.width + (b.width - a.width) * 0.05, accuracy: 0.01)
    }

    // Every node carries a testId, so none is drawn as a flat leaf of its
    // parent (FlatLeavesIOS): a flight needs views.
    /// Two views, the leaver a root child and the arriver's parent placed in
    /// `container`: the leaver flies into the arriver at progress 0.5.
    private func fly(_ p: Presenter, into container: (NodeView) -> Void) throws -> UIView {
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "n2"], "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        container(try XCTUnwrap(p.views[3]))
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2],
            ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "n4"], "style": ["background_color": [0, 0, 255, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 20.0, "y": 500.0, "w": 200.0, "h": 150.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        let arriver = try XCTUnwrap(p.views[4])
        // Not an image: it flies scaled in its clip (D4.4 as amended).
        let layer = try XCTUnwrap((arriver.superview as? FlightClip)?.superview as? FlightLayer, "the arriver flies")
        let shown = arriver.convert(arriver.bounds, to: nil)
        XCTAssertEqual(shown.minY, 300, accuracy: 0.5, "halfway between 100 and 500")
        XCTAssertEqual(shown.width, 300, accuracy: 0.5, "halfway between 400 and 200")
        return layer
    }

    /// A route's content holds a document-plane sibling just above rank ½;
    /// the flight layer, at depth 0, drew under it and the flight was never
    /// seen. It is ranked above every sibling, as a transition snapshot is.
    func testTheFlightLayerIsAboveEveryRankedSibling() throws {
        let p = presenter()
        let plane = UIView(frame: window.bounds)
        let layer = try fly(p) { _ in
            self.window.addSubview(plane)
            plane.setPaintForeground(aboveAuthored: false)
        }
        XCTAssertTrue(layer.superview === window, "in the window, the presentation root here")
        let others = window.subviews.filter { $0 !== layer }
        XCTAssertFalse(others.isEmpty)
        for v in others {
            XCTAssertGreaterThan(layer.layer.zPosition, v.layer.zPosition, "above \(type(of: v))")
        }
    }

    /// A photo closing from an overlay over the routes (the leaver, in the
    /// window's presentation) into a thumbnail in a route (the arriver, in a
    /// controller's view inside it) flies in the outer presentation, over
    /// the overlay's fading backdrop, not under it in the route's.
    func testAFlightFromAnEnclosingPresentationFliesInIt() throws {
        let p = presenter()
        let route = UIViewController()
        let layer = try fly(p) { parent in
            route.view.frame = self.window.bounds
            self.window.insertSubview(route.view, belowSubview: p.viewport)
            route.view.addSubview(parent)
        }
        XCTAssertTrue(layer.superview === window, "the leaver's presentation encloses the arriver's: it flies there")
        XCTAssertFalse(route.view.subviews.contains { $0 is FlightLayer })
    }

    /// The other way, from a route into the window's overlay: B's own
    /// presentation is the outer one, unchanged (D4 step 3).
    func testAFlightIntoTheOuterPresentationFliesInIt() throws {
        let p = presenter()
        let route = UIViewController()
        route.view.frame = window.bounds
        window.insertSubview(route.view, belowSubview: p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]], ["op": "create", "id": 2, "kind": "view", "props": ["testId": "n2"]], ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        let leaver = try XCTUnwrap(p.views[2])
        route.view.addSubview(leaver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "n4"]], ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        let layer = try XCTUnwrap((p.views[4]?.superview as? FlightClip)?.superview as? FlightLayer)
        XCTAssertTrue(layer.superview === window)
    }
    private func png(_ root: URL, _ name: String, width: Int, height: Int, alpha: CGFloat = 1) throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(red: 0.9, green: 0.88, blue: 0.8, alpha: alpha); context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }
    private func land(_ view: NodeView, _ source: String, _ loader: RasterLoader, _ resolver: AssetResolver) {
        view.loadGeneration += 1
        loader.load(view, source: source, resolver: resolver)
        let end = Date(timeIntervalSinceNow: 5)
        while view.raster == nil && Date() < end { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
    }

    /// A new image node's raster lands a turn or more after the commit that
    /// starts its flight, and the leaver is hidden in that commit: on a
    /// device the photo vanished for a frame or two at the start of the
    /// flight (Signal Clone, build 20). Until its own lands, the arriver
    /// draws the leaver's decoded image, in the same transaction; then its
    /// own, at its own size; a flight that ends early lets the leaver's go.
    func testAnArriverDrawsTheLeaversImageUntilItsOwnLands() throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-flight-stand-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "thumb.png", width: 200, height: 150)
        try png(root, "full.png", width: 400, height: 100)
        let p = presenter(), loader = RasterLoader(), resolver = AssetResolver(root: root)
        defer { loader.shutdown(); withExtendedLifetime(resolver) {} }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "n2"], "style": ["object_fit": "none", "object_position": [0.0, 0.0]]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            contentOp(2, 400, 300, padding: [20, 15, 20, 15]),
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        let leaver = try XCTUnwrap(p.views[2])
        land(leaver, "thumb.png", loader, resolver)
        let thumb = try XCTUnwrap(leaver.raster?.image.image, "the leaver's image decoded")
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "n4"], "style": ["object_fit": "contain", "object_position": [0.0, 0.0]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            contentOp(4, 400, 800, padding: [30, 10, 30, 10]),
            ["op": "present", "id": 4, "property": "flight", "x": 0.0, "y": 0.0]]))
        let arriver = try XCTUnwrap(p.views[4])
        XCTAssertNil(arriver.raster, "no raster of its own yet (no session loads it here)")
        XCTAssertTrue(arriver.superview is FlightLayer, "it flies")
        let drawn = try XCTUnwrap(arriver.imageLayer, "it draws in the commit that hid the leaver")
        XCTAssertTrue((drawn.contents as AnyObject?) === thumb, "the leaver's pixels")
        XCTAssertEqual(drawn.frame, CGRect(x: 15, y: 20, width: 200, height: 150))
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        XCTAssertTrue((arriver.imageLayer?.contents as AnyObject?) === thumb, "still the leaver's mid-flight")
        XCTAssertEqual(arriver.flightLook?.image, CGRect(x: 12.5, y: 25, width: 290, height: 217.5))
        land(arriver, "full.png", loader, resolver)
        let full = try XCTUnwrap(arriver.raster?.image.image)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertTrue(((arriver.imageLayer?.contents ?? arriver.imageLayer?.sublayers?.first?.contents) as AnyObject?) === full, "its own pixels once they land")
        XCTAssertNil(arriver.flightLook?.stand, "the leaver's lease let go")
        XCTAssertEqual(arriver.flightLook?.image, CGRect(x: 10, y: 30, width: 380, height: 95))
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertEqual(arriver.imageLayer?.frame, CGRect(x: 10, y: 30, width: 380, height: 95))
    }

    /// A flight whose arriver is destroyed mid-flight drops the look that
    /// holds the leaver's lease, even while something else keeps the view.
    func testAFlightThatEndsEarlyLetsTheLeaversImageGo() throws {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-flight-stand-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        try png(root, "thumb.png", width: 200, height: 150)
        let p = presenter(), loader = RasterLoader(), resolver = AssetResolver(root: root)
        defer { loader.shutdown(); withExtendedLifetime(resolver) {} }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "n1"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "n2"], "style": ["object_fit": "cover"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "n3"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        land(try XCTUnwrap(p.views[2]), "thumb.png", loader, resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "n4"], "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.3, "y": 0.0]]))
        let arriver = try XCTUnwrap(p.views[4])
        XCTAssertNotNil(arriver.flightLook?.stand, "drawing the leaver's image")
        p.apply(wireBatch([["op": "children", "id": 3, "ids": []], ["op": "destroy", "id": 4]]))
        XCTAssertNil(arriver.flightLook, "the look, and the lease in it, went with the flight")
    }

    func testZoomableScrollerKeepsZoomWhileItsOnlyChildFlies() throws {
        let p = presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "thumb"]],
            ["op": "create", "id": 3, "kind": "scroll",
             "props": ["testId": "scroller", "scrollZoom": "2"],
             "style": ["overflow_x": "auto", "overflow_y": "auto", "min_zoom": 1.0, "max_zoom": 4.0]],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "photo"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "content", "id": 3, "w": 200.0, "h": 200.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
        ]))
        let scroller = try XCTUnwrap(p.views[3])
        let sv = try XCTUnwrap(scroller.scroll)
        let child = try XCTUnwrap(p.views[4])
        XCTAssertEqual(sv.zoomScale, 2, accuracy: 0.01)
        XCTAssertTrue(scroller.extras?.zoom?.child === child)

        // Start a flight on the scroller's only child, then trigger another batch so `settleZoom` runs mid-flight.
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(child))
        p.apply(wireBatch([
            ["op": "props", "id": 3, "set": ["scrollZoom": "2.5"]],
            ["op": "content", "id": 3, "w": 200.0, "h": 200.0],
        ]))
        XCTAssertNotNil(scroller.extras?.zoom, "flying the sole child must not drop zoom")
        XCTAssertEqual(sv.zoomScale, 2.5, accuracy: 0.01, "zoom scale stays active while the child flies")
        XCTAssertTrue(scroller.extras?.zoom?.child === child)
        XCTAssertEqual(child.transform, .identity, "zoom placement must not clobber a flying image's identity transform")

        // A second child alongside the flying child still drops zoom.
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "props": ["testId": "extra"]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 200.0, "w": 100.0, "h": 40.0],
        ]))
        XCTAssertNil(scroller.extras?.zoom, "a second child alongside a flying child drops zoom")
        XCTAssertEqual(sv.zoomScale, 1, accuracy: 0.01)

        // Removing the second child and landing applies zoom back onto the landed child.
        p.apply(wireBatch([
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "destroy", "id": 5],
            ["op": "land", "id": 4],
            ["op": "props", "id": 3, "set": ["scrollZoom": "2"]],
        ]))
        XCTAssertFalse(p.isFlying(child))
        XCTAssertEqual(sv.zoomScale, 2, accuracy: 0.01)
        XCTAssertEqual(child.zoomFactor, 2, accuracy: 0.01)
    }

    func testOpacityPresentedWhileFlyingSurvivesShowAndLanding() throws {
        let p = presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "leaver"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "arriver"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 80.0, "h": 80.0],
            ["op": "frame", "id": 3, "x": 160.0, "y": 240.0, "w": 120.0, "h": 90.0],
        ]))
        let arriver = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([
            ["op": "flight", "id": 3, "from": 2],
            ["op": "present", "id": 3, "property": "flight", "x": 0.3, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(arriver))
        p.apply(wireBatch([
            ["op": "present", "id": 3, "property": "opacity", "x": 0.45, "y": 0.0],
            ["op": "present", "id": 3, "property": "flight", "x": 0.7, "y": 0.0],
        ]))
        XCTAssertEqual(arriver.alpha, 0.45, accuracy: 0.01, "opacity presented mid-flight stays through showFlight")
        p.apply(wireBatch([["op": "land", "id": 3]]))
        XCTAssertFalse(p.isFlying(arriver))
        XCTAssertEqual(arriver.alpha, 0.45, accuracy: 0.01, "landing keeps opacity presented while flying")
    }

    func testExitingFlyingViewLandsPlacedAndKeepsGhostState() throws {
        let p = presenter()
        defer { p.reset() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "leaver"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "arriver"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": 80.0, "h": 80.0],
            ["op": "frame", "id": 3, "x": 140.0, "y": 220.0, "w": 100.0, "h": 60.0],
        ]))
        let root = try XCTUnwrap(p.views[1]), arriver = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([
            ["op": "flight", "id": 3, "from": 2],
            ["op": "present", "id": 3, "property": "flight", "x": 0.4, "y": 0.0],
        ]))
        XCTAssertTrue(p.isFlying(arriver))
        p.apply(wireBatch([
            ["op": "exit", "id": 3],
            ["op": "present", "id": 3, "property": "opacity", "x": 0.25, "y": 0.0],
        ]))
        XCTAssertNil(p.views[3], "exit retired the view from views")
        XCTAssertTrue(p.isLeaving(arriver))
        p.apply(wireBatch([["op": "land", "id": 3]]))
        XCTAssertFalse(p.isFlying(arriver))
        XCTAssertTrue(arriver.superview === root, "the exiting ghost returns to its parent")
        XCTAssertEqual(arriver.frame.minX, 140, accuracy: 0.5, "the ghost lands at its laid-out x")
        XCTAssertEqual(arriver.frame.minY, 220, accuracy: 0.5, "the ghost lands at its laid-out y")
        XCTAssertEqual(arriver.frame.width, 100, accuracy: 0.5)
        XCTAssertEqual(arriver.frame.height, 60, accuracy: 0.5)
        XCTAssertFalse(arriver.isUserInteractionEnabled, "landing does not restore touches to an exiting ghost")
        XCTAssertTrue(arriver.accessibilityElementsHidden, "landing does not unhide an exiting ghost from accessibility")
        XCTAssertEqual(arriver.alpha, 0.25, accuracy: 0.01, "landing keeps the exit's presented alpha")
    }

    private struct ImageFlightFixture {
        let root: URL
        let presenter: Presenter
        let loader: RasterLoader
        let resolver: AssetResolver
        func teardown() {
            loader.shutdown()
            withExtendedLifetime(resolver) {}
            try? FileManager.default.removeItem(at: root)
        }
    }

    private func makeImageFlightFixture(alpha: CGFloat = 1) throws -> ImageFlightFixture {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-flight-letterbox-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        try png(root, "photo.png", width: 300, height: 200, alpha: alpha)
        return ImageFlightFixture(root: root, presenter: presenter(), loader: RasterLoader(), resolver: AssetResolver(root: root))
    }

    private static let roundedCoverStyle: [String: Any] = [
        "object_fit": "cover",
        "background_color": [30, 53, 69, 255],
        "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
        "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0,
    ]

    func testContainToCoverImageFlightHidesPlaceholderAndRoundsPhotoLayer() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "feed"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "card"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let card = try XCTUnwrap(p.views[4])
        weak let lifted = try XCTUnwrap(card.flightLook)
        card.layer.displayIfNeeded()
        XCTAssertNil(card.layer.backgroundColor, "placeholder fill stays clear on frame 0 before arriver raster lands")
        XCTAssertNil(card.boxFill, "placeholder sublayer stays clear on frame 0")
        land(card, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        card.layer.displayIfNeeded()
        XCTAssertNil(card.layer.backgroundColor, "placeholder fill must stay clear outside the flying photo")
        XCTAssertNil(card.boxFill)
        XCTAssertEqual(card.layer.cornerRadius, 4.0, accuracy: 0.05)
        XCTAssertTrue(try XCTUnwrap(card.flightLook) === lifted)
        let cardImg = try XCTUnwrap(card.imageLayer)
        XCTAssertEqual(cardImg.cornerRadius, 4.0, accuracy: 0.05)
        XCTAssertTrue(cardImg.masksToBounds)
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertNil(lifted)
        XCTAssertNotNil(card.layer.backgroundColor, "landing restores the card's background color")
        XCTAssertEqual(card.layer.cornerRadius, 16.0, accuracy: 0.05)
    }

    func testCoverToContainImageFlightUnroundsPhotoLayerEdges() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "card"], "style": Self.roundedCoverStyle],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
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
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"],
             "style": ["object_fit": "contain", "background_color": [0, 0, 0, 255]]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 20.0, "y": 100.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "matte"],
             "style": ["object_fit": "contain", "background_color": [255, 255, 255, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 20.0, "y": 100.0, "w": 300.0, "h": 400.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let matte = try XCTUnwrap(p.views[4])
        land(matte, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        matte.layer.displayIfNeeded()
        XCTAssertNotNil(matte.layer.backgroundColor, "an intentional matte around a contain arriver stays painted")
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "card"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let card = try XCTUnwrap(p.views[5])
        land(card, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0]]))
        card.layer.displayIfNeeded()
        XCTAssertNil(card.layer.backgroundColor, "a matted contain source must not expose the cover card's placeholder bars")
        XCTAssertEqual(try XCTUnwrap(card.imageLayer).cornerRadius, 4.0, accuracy: 0.05)
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testFractionalPixelGridCoverCardMatchesSnappedCoverage() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "fracCard"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.25, "y": 20.25, "w": 100.75, "h": 66.75],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let frac = try XCTUnwrap(p.views[4])
        land(frac, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        frac.layer.displayIfNeeded()
        XCTAssertNil(frac.layer.backgroundColor, "fractional-width cover card still suppresses placeholder bars")
        XCTAssertEqual(try XCTUnwrap(frac.imageLayer).cornerRadius, 4.0, accuracy: 0.05)
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "cover2"],
             "style": ["object_fit": "cover", "background_color": [220, 40, 40, 255]]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 40.0, "y": 200.0, "w": 160.0, "h": 120.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let cover2 = try XCTUnwrap(p.views[5])
        land(cover2, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0]]))
        cover2.layer.displayIfNeeded()
        XCTAssertNotNil(cover2.layer.backgroundColor, "fractional cover-to-cover flight preserves destination background")
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testRoundedContainAndPartialCornerImageFlightMatchesRestingCorners() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let topRoundedCover: [String: Any] = [
            "object_fit": "cover",
            "background_color": [30, 53, 69, 255],
            "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 0.0, "border_radius_bottom_left": 0.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "roundedContain"],
             "style": ["object_fit": "contain", "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
                       "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 500.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "topCard"], "style": topRoundedCover],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let topCard = try XCTUnwrap(p.views[4])
        land(topCard, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertEqual(try XCTUnwrap(topCard.imageLayer).cornerRadius, 0.0, accuracy: 0.01,
                       "rounded letterboxed contain source starts with square photo corners")
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        let topImg = try XCTUnwrap(topCard.imageLayer)
        XCTAssertEqual(topImg.cornerRadius, 16.0, accuracy: 0.05)
        XCTAssertEqual(topImg.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "top-only rounded destination rounds only the top corners of imageLayer")
        XCTAssertEqual(topCard.layer.cornerRadius, 16.0, accuracy: 0.05)
        XCTAssertEqual(topCard.layer.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "outer layer shares the top-only mask so bottom corners stay square")
        p.landFlight(try XCTUnwrap(p.flights[4]))
    }

    func testTopRoundedCoverToAllRoundedContainPreservesTopMaskAtLift() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let topRoundedCover: [String: Any] = [
            "object_fit": "cover",
            "background_color": [30, 53, 69, 255],
            "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 0.0, "border_radius_bottom_left": 0.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "topCard"], "style": topRoundedCover],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [4, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[4]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "allRoundedContain"],
             "style": ["object_fit": "contain", "overflow_x": "hidden", "overflow_y": "hidden",
                       "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
                       "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 10.0, "y": 80.0, "w": 300.0, "h": 500.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let allRounded = try XCTUnwrap(p.views[5])
        allRounded.layer.displayIfNeeded()
        XCTAssertEqual(allRounded.layer.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "applyBoxLayer must not overwrite the flight's blended maskedCorners on frame 0")
        p.landFlight(try XCTUnwrap(p.flights[5]))
        XCTAssertEqual(allRounded.layer.maskedCorners, NodeView.allFlightCorners,
                       "landing restores all four corners on the destination layer")
    }

    func testNearEdgeRoundedContainAndNonImageSourcePreserveBoxClip() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "src"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "nearContain"],
             "style": ["object_fit": "contain", "border_radius_top_left": 24.0, "border_radius_top_right": 24.0,
                       "border_radius_bottom_right": 24.0, "border_radius_bottom_left": 24.0]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 300.0, "h": 204.0],
            ["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let near = try XCTUnwrap(p.views[4])
        land(near, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertEqual(near.layer.cornerRadius, 24.0, accuracy: 0.05,
                       "outer box layer keeps the 24pt rounded clip for a near-edge contain destination")
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "view", "props": ["testId": "roundedBox"],
             "style": ["border_radius_top_left": 24.0, "border_radius_top_right": 24.0,
                       "border_radius_bottom_right": 24.0, "border_radius_bottom_left": 24.0]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "frame", "id": 5, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
        ]))
        p.apply(wireBatch([
            ["op": "flight", "id": 6, "from": 5], ["op": "destroy", "id": 5],
            ["op": "create", "id": 6, "kind": "image", "props": ["testId": "destContain"], "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [4, 6]],
            ["op": "frame", "id": 6, "x": 10.0, "y": 80.0, "w": 300.0, "h": 204.0],
            ["op": "present", "id": 6, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let dest = try XCTUnwrap(p.views[6])
        land(dest, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 6, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertEqual(dest.layer.cornerRadius, 24.0, accuracy: 0.05,
                       "a rounded non-image source keeps its 24pt clip at progress 0")
        p.landFlight(try XCTUnwrap(p.flights[6]))
    }

    func testTransparentCoverBitmapKeepsInsidePhotoFillWithoutLetterboxBars() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "redCover"],
             "style": ["object_fit": "cover", "background_color": [255, 0, 0, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let redCover = try XCTUnwrap(p.views[4])
        land(redCover, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 1.0, "y": 0.0]]))
        redCover.layer.displayIfNeeded()
        XCTAssertNil(redCover.layer.backgroundColor, "outer box stays clear so no letterbox bars paint")
        XCTAssertNotNil(try XCTUnwrap(redCover.imageLayer).backgroundColor,
                        "alpha bitmap carries its authored fill strictly inside imageLayer at progress 1")
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertNotNil(redCover.layer.backgroundColor)
        XCTAssertNil(redCover.imageLayer?.backgroundColor, "landing clears imageLayer fill once box owns it")
    }

    func testInterruptedPartialCornersAndFractionalCoverPreserveGeometry() throws {
        let fx = try makeImageFlightFixture()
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
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "a"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "b"], "style": topOnly],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let b = try XCTUnwrap(p.views[4])
        land(b, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "c"], "style": bottomOnly],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let c = try XCTUnwrap(p.views[5])
        XCTAssertEqual(try XCTUnwrap(c.imageLayer).maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
                       "interrupting a top-rounded flight preserves top-rounded corners at progress 0")
        p.landFlight(try XCTUnwrap(p.flights[5]))

        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "image", "props": ["testId": "full"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 6]],
            ["op": "frame", "id": 6, "x": 10.0, "y": 80.0, "w": 300.0, "h": 200.0],
        ]))
        land(try XCTUnwrap(p.views[6]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 7, "from": 6], ["op": "destroy", "id": 6],
            ["op": "create", "id": 7, "kind": "image", "props": ["testId": "frac"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 7]],
            ["op": "frame", "id": 7, "x": 10.25, "y": 20.25, "w": 100.75, "h": 66.75],
            ["op": "present", "id": 7, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let frac = try XCTUnwrap(p.views[7])
        land(frac, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 7, "property": "flight", "x": 1.0, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 8, "from": 7], ["op": "destroy", "id": 7],
            ["op": "create", "id": 8, "kind": "image", "props": ["testId": "last"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 8]],
            ["op": "frame", "id": 8, "x": 40.0, "y": 200.0, "w": 160.0, "h": 120.0],
            ["op": "present", "id": 8, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let last = try XCTUnwrap(p.views[8])
        XCTAssertFalse(last.flightLook?.hideBoxFill ?? true,
                       "interrupting a fractional cover flight into another cover preserves coversBox and fill")
        p.landFlight(try XCTUnwrap(p.flights[8]))

        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "image", "props": ["testId": "wideSrc"], "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [5, 8, 9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
        ]))
        land(try XCTUnwrap(p.views[9]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 10, "from": 9], ["op": "destroy", "id": 9],
            ["op": "create", "id": 10, "kind": "image", "props": ["testId": "wideDest"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5, 8, 10]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 10, "property": "flight", "x": 0.75, "y": 0.0],
        ]))
        let wideDest = try XCTUnwrap(p.views[10])
        land(wideDest, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 10, "property": "flight", "x": 0.75, "y": 0.0]]))
        XCTAssertTrue(wideDest.flightLook?.coversBox ?? false,
                      "mid-flight interpolated image that already fills shown marks coversBox true")
        p.landFlight(try XCTUnwrap(p.flights[10]))
    }

    func testSymbolImageFlightPreservesBackgroundFill() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 300.0, "h": 500.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image",
             "props": ["testId": "sym", "imageSource": "symbol:sf/heart.fill", "symbolName": "heart.fill"],
             "style": ["object_fit": "cover", "background_color": [220, 40, 40, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 40.0, "y": 200.0, "w": 80.0, "h": 80.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let sym = try XCTUnwrap(p.views[4])
        sym.layer.displayIfNeeded()
        XCTAssertTrue(sym.hasSymbol)
        XCTAssertFalse(sym.flightLook?.hideBoxFill ?? true)
        XCTAssertNotNil(sym.layer.backgroundColor, "symbol image keeps its authored background color")
        p.landFlight(try XCTUnwrap(p.flights[4]))
    }

    func testGradientPlaceholderHiddenDuringContainCoverImageFlightAndRestored() throws {
        ExactGradients.install()
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let gradientCard: [String: Any] = [
            "object_fit": "cover",
            "background_image": ["linear": 180.0, "stops": [0.0, 30.0, 53.0, 69.0, 255.0, 1.0, 12.0, 24.0, 36.0, 255.0]],
            "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
            "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "gradCard"], "style": gradientCard],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let gradCard = try XCTUnwrap(p.views[4])
        land(gradCard, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        gradCard.layer.displayIfNeeded()
        XCTAssertNil(gradCard.boxGradient, "gradient placeholder sublayer stays hidden during contain-to-cover flight")
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertNotNil(gradCard.boxGradient, "landing restores the gradient placeholder sublayer")
    }

    func testBackgroundColorAnimationHiddenDuringHideBoxFillAndRestored() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let pulse: [String: Any] = ["id": "pulse", "k": "backgroundColor", "s": 0.0, "dl": 0.0, "d": 1.0, "n": 100.0,
                                    "t": [0.0, 1.0], "v": [[30, 53, 69, 255], [12, 24, 36, 255]], "c": [], "fill": 3.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "pulseCard"],
             "style": ["object_fit": "cover", "background_color": [30, 53, 69, 255],
                       "border_radius_top_left": 16.0, "border_radius_top_right": 16.0,
                       "border_radius_bottom_right": 16.0, "border_radius_bottom_left": 16.0]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "animations", "id": 4, "specs": [pulse]],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let pulseCard = try XCTUnwrap(p.views[4])
        land(pulseCard, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertTrue(pulseCard.flightLook?.hideBoxFill == true)
        XCTAssertNil(pulseCard.layer.animation(forKey: "pulse"),
                     "backgroundColor CA animation stays suppressed while hideBoxFill is active")
        XCTAssertNil(pulseCard.boxFill?.animation(forKey: "pulse"))
        p.landFlight(try XCTUnwrap(p.flights[4]))
        XCTAssertTrue(pulseCard.layer.animation(forKey: "pulse") != nil || pulseCard.boxFill?.animation(forKey: "pulse") != nil,
                      "landing restores the backgroundColor CA animation")
    }

    func testMixedAndPartialCornerFlightsInterpolatePerCornerSmoothly() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        var top = Self.roundedCoverStyle
        top["border_radius_bottom_left"] = 0.0; top["border_radius_bottom_right"] = 0.0
        var bottom = Self.roundedCoverStyle
        bottom["border_radius_top_left"] = 0.0; bottom["border_radius_top_right"] = 0.0
        var unequal = Self.roundedCoverStyle
        unequal["border_radius_top_left"] = 4.0; unequal["border_radius_bottom_left"] = 4.0
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "src"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "top"], "style": top],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        land(try XCTUnwrap(p.views[4]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "bottom"], "style": bottom],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.499, "y": 0.0],
        ]))
        let mid = try XCTUnwrap(p.views[5])
        land(mid, "photo.png", fx.loader, fx.resolver)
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
            ["op": "create", "id": 6, "kind": "image", "props": ["testId": "uneven"], "style": unequal],
            ["op": "children", "id": 3, "ids": [6]],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 6, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let uneven = try XCTUnwrap(p.views[6])
        land(uneven, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 6, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertTrue(uneven.imageLayer?.mask is CAShapeLayer, "unequal [4,16,16,4] corners use shape mask at p=1")
        XCTAssertEqual(uneven.flightLook?.imageEdge.radii, FlightCornerRadii(4, 16, 16, 4))
        p.landFlight(try XCTUnwrap(p.flights[6]))
        XCTAssertNil(uneven.imageLayer?.mask)

        p.apply(wireBatch([
            ["op": "flight", "id": 7, "from": 6], ["op": "destroy", "id": 6],
            ["op": "create", "id": 7, "kind": "image", "props": ["testId": "square"], "style": ["object_fit": "cover"]],
            ["op": "children", "id": 3, "ids": [7]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 7, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let square = try XCTUnwrap(p.views[7])
        p.landFlight(try XCTUnwrap(p.flights[7]))
        XCTAssertEqual(square.layer.maskedCorners, NodeView.allFlightCorners,
                       "landing on a square box resets layer.maskedCorners")
    }

    func testInterruptedCoveredTranslucentFlightPreservesBlendedFillAlpha() throws {
        let fx = try makeImageFlightFixture(alpha: 0.5)
        defer { fx.teardown() }
        let p = fx.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "src"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "first"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.75, "y": 0.0],
        ]))
        let first = try XCTUnwrap(p.views[4])
        land(first, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.75, "y": 0.0]]))
        XCTAssertTrue(first.flightLook?.coversBox == true)
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "second"], "style": Self.roundedCoverStyle],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let second = try XCTUnwrap(p.views[5])
        land(second, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertTrue(second.flightLook?.hideBoxFill == true)
        XCTAssertNil(second.layer.backgroundColor)
        XCTAssertEqual(second.imageLayer?.backgroundColor?.alpha ?? -1, 0.75, accuracy: 0.02)
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testRoundedCoverToMatteAndAnimatedContainMattePreserveCornersAndMatte() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        let pulse: [String: Any] = ["id": "pulse", "k": "backgroundColor", "s": 0.0, "dl": 0.0, "d": 1.0, "n": 100.0,
                                    "t": [0.0, 1.0], "v": [[220, 0, 0, 255], [220, 0, 0, 255]], "c": [], "fill": 3.0]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "src"], "style": Self.roundedCoverStyle],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "matted"],
             "style": ["object_fit": "contain", "background_color": [255, 255, 255, 255]]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 500.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let matted = try XCTUnwrap(p.views[4])
        land(matted, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertFalse(matted.flightLook?.hideBoxFill ?? true, "white contain matte stays visible")
        XCTAssertEqual(try XCTUnwrap(matted.imageLayer).cornerRadius, 12.0, accuracy: 0.05,
                       "photo corners interpolate smoothly even while preserving a contain matte")
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "animMatte"], "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 500.0],
            ["op": "animations", "id": 5, "specs": [pulse]],
            ["op": "present", "id": 5, "property": "flight", "x": 1.0, "y": 0.0],
        ]))
        let animMatte = try XCTUnwrap(p.views[5])
        land(animMatte, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 1.0, "y": 0.0]]))
        XCTAssertFalse(animMatte.flightLook?.hideBoxFill ?? true,
                       "contain matte supplied by a backgroundColor animation stays un-suppressed")
        XCTAssertNotNil(animMatte.layer.animation(forKey: "pulse"))
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testInterruptedSquareFlightAndExitingHiddenFlightCleanup() throws {
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        var top = Self.roundedCoverStyle
        top["border_radius_bottom_left"] = 0.0; top["border_radius_bottom_right"] = 0.0
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "src"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "sq"], "style": ["object_fit": "cover"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        land(try XCTUnwrap(p.views[4]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "partial"], "style": top],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let partial = try XCTUnwrap(p.views[5])
        land(partial, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertEqual(partial.layer.maskedCorners, [.layerMinXMinYCorner, .layerMaxXMinYCorner],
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
        let fx = try makeImageFlightFixture()
        defer { fx.teardown() }
        let p = fx.presenter
        var borderedCover = Self.roundedCoverStyle
        borderedCover["border_width"] = 1.0
        borderedCover["border_color_top"] = [255, 255, 255, 80]
        borderedCover["border_color_right"] = [255, 255, 255, 80]
        borderedCover["border_color_bottom"] = [255, 255, 255, 80]
        borderedCover["border_color_left"] = [255, 255, 255, 80]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "viewer"], "style": ["object_fit": "contain"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 80.0, "w": 370.0, "h": 700.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "bordered"], "style": borderedCover],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "content", "id": 4, "x": 1.0, "y": 1.0, "w": 328.0, "h": 208.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let bordered = try XCTUnwrap(p.views[4])
        land(bordered, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.25, "y": 0.0]]))
        bordered.layer.displayIfNeeded()
        XCTAssertTrue(bordered.flightLook?.hideBoxFill == true, "hairline-bordered cover card suppresses placeholder letterbox bars")
        XCTAssertNil(bordered.layer.backgroundColor)
        p.landFlight(try XCTUnwrap(p.flights[4]))

        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "polaroid"], "style": borderedCover],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 30.0, "y": 320.0, "w": 330.0, "h": 210.0],
            ["op": "content", "id": 5, "x": 13.0, "y": 13.0, "w": 304.0, "h": 184.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0],
        ]))
        let polaroid = try XCTUnwrap(p.views[5])
        land(polaroid, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.25, "y": 0.0]]))
        XCTAssertFalse(polaroid.flightLook?.hideBoxFill ?? true, "padded Polaroid cover frame keeps its intentional matte")
        p.landFlight(try XCTUnwrap(p.flights[5]))
    }

    func testAuthoredMasksEllipticalPercentCornerShapeAndInterruptedGradientContinuity() throws {
        ExactGradients.install()
        let fx = try makeImageFlightFixture(alpha: 0.5)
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
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["testId": "clipSrc"], "style": clipStyle],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "stage"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        land(try XCTUnwrap(p.views[2]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 4, "from": 2], ["op": "destroy", "id": 2],
            ["op": "create", "id": 4, "kind": "image", "props": ["testId": "clipped"], "style": clipStyle],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let clipped = try XCTUnwrap(p.views[4])
        land(clipped, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 4, "property": "flight", "x": 0.5, "y": 0.0]]))
        XCTAssertEqual(clipped.layer.cornerRadius, 0, "authored clip-path delegates unequal corners to composed mask instead of maxRadius")
        XCTAssertNotNil(clipped.layer.mask)
        p.landFlight(try XCTUnwrap(p.flights[4]))

        clipStyle.removeValue(forKey: "clip_path")
        clipStyle["mask_image"] = opaqueMask
        p.apply(wireBatch([
            ["op": "flight", "id": 5, "from": 4], ["op": "destroy", "id": 4],
            ["op": "create", "id": 5, "kind": "image", "props": ["testId": "masked"], "style": clipStyle],
            ["op": "children", "id": 3, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let masked = try XCTUnwrap(p.views[5])
        land(masked, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 5, "property": "flight", "x": 0.5, "y": 0.0]]))
        XCTAssertEqual(masked.layer.cornerRadius, 0, "authored mask-image delegates unequal corners to composed mask")
        XCTAssertNotNil(masked.layer.mask)
        p.landFlight(try XCTUnwrap(p.flights[5]))

        let ellipseStyle: [String: Any] = ["object_fit": "cover", "border_radius": ["pct": 50.0]]
        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "image", "props": ["testId": "ellSrc"], "style": ellipseStyle],
            ["op": "children", "id": 3, "ids": [6]],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
        ]))
        land(try XCTUnwrap(p.views[6]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 7, "from": 6], ["op": "destroy", "id": 6],
            ["op": "create", "id": 7, "kind": "image", "props": ["testId": "ellDst"], "style": ellipseStyle],
            ["op": "children", "id": 3, "ids": [7]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "present", "id": 7, "property": "flight", "x": 0.5, "y": 0.0],
        ]))
        let ellDst = try XCTUnwrap(p.views[7])
        land(ellDst, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 7, "property": "flight", "x": 0.5, "y": 0.0]]))
        XCTAssertEqual(ellDst.flightLook?.boxRadii.topLeft, CGSize(width: 100, height: 50))
        XCTAssertTrue(ellDst.layer.mask is CAShapeLayer)
        p.landFlight(try XCTUnwrap(p.flights[7]))

        let bevelStyle: [String: Any] = ["object_fit": "cover", "border_radius": 32.0, "corner_shape": [0.0, 0.0, 0.0, 0.0]]
        let roundStyle: [String: Any] = ["object_fit": "cover", "border_radius": 32.0]
        p.apply(wireBatch([
            ["op": "create", "id": 8, "kind": "image", "props": ["testId": "bevelSrc"], "style": bevelStyle],
            ["op": "children", "id": 3, "ids": [8]],
            ["op": "frame", "id": 8, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
        ]))
        land(try XCTUnwrap(p.views[8]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 9, "from": 8], ["op": "destroy", "id": 8],
            ["op": "create", "id": 9, "kind": "image", "props": ["testId": "morph"], "style": roundStyle],
            ["op": "children", "id": 3, "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 200.0, "h": 200.0],
            ["op": "present", "id": 9, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let morph = try XCTUnwrap(p.views[9])
        land(morph, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 9, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertEqual(morph.flightLook?.cornerShape, CornerShape(BatchValue.array([.number(0), .number(0), .number(0), .number(0)])))
        XCTAssertTrue(morph.layer.mask is CAShapeLayer)
        p.landFlight(try XCTUnwrap(p.flights[9]))

        let gradCard: [String: Any] = [
            "object_fit": "cover",
            "background_image": ["linear": 180.0, "stops": [0.0, 255.0, 0.0, 0.0, 255.0, 1.0, 255.0, 0.0, 0.0, 255.0]],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "image", "props": ["testId": "gSrc"], "style": ["object_fit": "contain"]],
            ["op": "children", "id": 3, "ids": [10]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 400.0],
        ]))
        land(try XCTUnwrap(p.views[10]), "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([
            ["op": "flight", "id": 11, "from": 10], ["op": "destroy", "id": 10],
            ["op": "create", "id": 11, "kind": "image", "props": ["testId": "g1"], "style": gradCard],
            ["op": "children", "id": 3, "ids": [11]],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 11, "property": "flight", "x": 0.75, "y": 0.0],
        ]))
        let g1 = try XCTUnwrap(p.views[11])
        land(g1, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 11, "property": "flight", "x": 0.75, "y": 0.0]]))
        p.apply(wireBatch([
            ["op": "flight", "id": 12, "from": 11], ["op": "destroy", "id": 11],
            ["op": "create", "id": 12, "kind": "image", "props": ["testId": "g2"], "style": gradCard],
            ["op": "children", "id": 3, "ids": [12]],
            ["op": "frame", "id": 12, "x": 0.0, "y": 0.0, "w": 600.0, "h": 100.0],
            ["op": "present", "id": 12, "property": "flight", "x": 0.0, "y": 0.0],
        ]))
        let g2 = try XCTUnwrap(p.views[12])
        land(g2, "photo.png", fx.loader, fx.resolver)
        p.apply(wireBatch([["op": "present", "id": 12, "property": "flight", "x": 0.0, "y": 0.0]]))
        XCTAssertTrue(g2.flightLook?.hideBoxFill == true)
        XCTAssertNil(g2.boxGradient)
        p.landFlight(try XCTUnwrap(p.flights[12]))
        XCTAssertNotNil(g2.boxGradient)
    }
}
#endif
