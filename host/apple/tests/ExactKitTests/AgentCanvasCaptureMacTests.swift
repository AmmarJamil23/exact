#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactSurfaces

// Exercise either reported occlusion state on a locked Mac, where AppKit reports
// every window as covered. CGWindowListCreateImage still supplies the frame.
private final class CanvasCaptureWindow: NSWindow {
    var covered = false
    override var occlusionState: NSWindow.OcclusionState { covered ? [] : [.visible] }
}

final class AgentCanvasCaptureMacTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() }

    func testViewportCaptureComposesCanvasReadbacksWithTheirChildren() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "viewport-canvas")
        defer { session.destroy() }
        let p = session.presenter
        p.viewport.frame = NSRect(x: 0, y: 0, width: 100, height: 100)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "canvas"],
            ["op": "create", "id": 2, "kind": "view", "style": ["background_color": [255, 0, 0, 128]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 2, "x": 0, "y": 40, "w": 100, "h": 20],
        ]))
        let entry = CanvasesHost.Entry(view: try XCTUnwrap(p.views[1]), name: "viewport-pixels", values: Data("[]".utf8))
        entry.id = 1; entry.module = module()
        session.surfaceHost.entries[1] = entry
        window.orderFrontRegardless(); window.displayIfNeeded(); CATransaction.flush()
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("viewport-canvas-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: path) }
        let reply = session.agentInstance.screenshot(["path": path.path])
        XCTAssertNil(reply["error"], "\(reply)")
        let rep = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: path)))
        func pixel(_ y: Int) -> [UInt] {
            var components = [UInt](repeating: 0, count: rep.samplesPerPixel)
            rep.getPixel(&components, atX: rep.pixelsWide / 2, y: y * rep.pixelsHigh / 100)
            return components
        }
        XCTAssertEqual(pixel(10), [255, 0, 0, 255], "the readback's top stripe stays upright")
        XCTAssertEqual(pixel(80), [0, 255, 0, 255], "Metal supplies the pixels")
        XCTAssertEqual(pixel(50), [128, 127, 0, 255], "the child composites once in sRGB")
        XCTAssertEqual(rep.pixelsWide, Int(100 * window.backingScaleFactor))
        XCTAssertEqual(rep.colorSpace, .sRGB)
    }

    func testGlassFallbackComposesATranslucentCanvasReadbackOnce() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "glass-canvas-fallback")
        defer { session.destroy() }
        let p = session.presenter
        p.viewport.frame = NSRect(x: 0, y: 0, width: 100, height: 100)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = p.viewport
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": 2, "kind": "canvas"],
            ["op": "create", "id": 3, "kind": "view", "props": ["backgroundMaterial": "glass"]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 3, "x": 80, "y": 0, "w": 20, "h": 20],
        ]))
        let entry = CanvasesHost.Entry(view: try XCTUnwrap(p.views[2]), name: "glass-fallback-pixels", values: Data("[]".utf8))
        entry.id = 3; entry.module = module()
        session.surfaceHost.entries[2] = entry
        window.orderFrontRegardless(); window.displayIfNeeded(); CATransaction.flush()

        let glass = try XCTUnwrap(p.views[3])
        XCTAssertTrue(Capture.hasGlass(in: p.viewport))
        glass.isHidden = true
        let expected = try XCTUnwrap(Capture.picture(of: p.viewport))
        glass.isHidden = false
        Capture.windowImageOverride = { _ in nil }
        defer { Capture.windowImageOverride = nil }
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("glass-canvas-fallback-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: path) }
        let full = session.agentInstance.screenshot(["path": path.path, "window": true])
        let error = try XCTUnwrap(full["error"] as? String)
        XCTAssertTrue(error.contains("window \(window.windowNumber)"))
        XCTAssertTrue(error.contains("omit 'window'"))
        XCTAssertFalse(FileManager.default.fileExists(atPath: path.path))
        let reply = session.agentInstance.screenshot(["path": path.path])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertTrue((reply["note"] as? String)?.contains("glass was not composited") == true, "\(reply)")
        let actual = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: path)))
        let reference = expected
        for point in [NSPoint(x: 50, y: 20), NSPoint(x: 50, y: 80)] {
            let x = Int(point.x * CGFloat(actual.pixelsWide) / 100)
            let y = Int(point.y * CGFloat(actual.pixelsHigh) / 100)
            let got = try XCTUnwrap(actual.paintedColorAt(x: x, y: y))
            let want = try XCTUnwrap(reference.paintedColorAt(x: x, y: y))
            XCTAssertEqual(got.redComponent, want.redComponent, accuracy: 0.02, "\(point)")
            XCTAssertEqual(got.greenComponent, want.greenComponent, accuracy: 0.02, "\(point)")
            XCTAssertEqual(got.blueComponent, want.blueComponent, accuracy: 0.02, "\(point)")
        }
    }

    func testWindowCaptureKeepsCanvasPixelsForEitherOcclusionState() throws {
        _ = NSApplication.shared
        let sessions = (0..<2).map { ExactApp.shared.makeSession(label: "window-canvas-\($0)") }
        defer { sessions.forEach { $0.destroy() } }
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 240, height: 160))
        content.wantsLayer = true
        let window = CanvasCaptureWindow(contentRect: NSRect(x: 160, y: 160, width: 240, height: 160),
                              styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false; window.contentView = content
        defer { window.close() }
        for (index, session) in sessions.enumerated() {
            let p = session.presenter
            p.viewport.frame = NSRect(x: index * 120, y: 0, width: 120, height: 160)
            content.addSubview(p.viewport)
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
                ["op": "create", "id": 2, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden"]],
                ["op": "create", "id": 3, "kind": "canvas"],
                ["op": "create", "id": 4, "kind": "view", "style": ["background_color": [255, 0, 0, 128]]],
                ["op": "create", "id": 5, "kind": "view", "style": ["backdrop_filter": [["blur": 6.0]]]],
                ["op": "create", "id": 6, "kind": "view", "style": ["background_color": index == 0 ? [0, 255, 0, 255] : [0, 0, 255, 255]]],
                ["op": "create", "id": 7, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
                ["op": "children", "id": 1, "ids": [2]], ["op": "children", "id": 2, "ids": [3, 6, 7, 4, 5]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 120, "h": 160],
                ["op": "frame", "id": 2, "x": 10, "y": 20, "w": 80, "h": 100],
                ["op": "frame", "id": 3, "x": 0, "y": 0, "w": 100, "h": 100],
                ["op": "frame", "id": 4, "x": 0, "y": 40, "w": 80, "h": 20],
                ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 80, "h": 40],
                ["op": "frame", "id": 6, "x": 60, "y": 0, "w": 20, "h": 100],
                ["op": "frame", "id": 7, "x": 60, "y": 0, "w": 20, "h": 20],
            ]))
            let canvas = try XCTUnwrap(p.views[3])
            let entry = CanvasesHost.Entry(view: canvas, name: "window-pixels", values: Data("[]".utf8))
            entry.id = UInt32(index + 1); entry.module = module()
            session.surfaceHost.entries[3] = entry
        }
        let child = NSWindow(contentRect: NSRect(x: window.frame.minX + 100, y: window.frame.minY + 20, width: 20, height: 20),
                             styleMask: [.borderless], backing: .buffered, defer: false)
        child.isReleasedWhenClosed = false; child.backgroundColor = .yellow
        defer { child.close() }
        window.orderFrontRegardless(); window.displayIfNeeded(); CATransaction.flush()
        guard Agent.ownWindowImage(window.windowNumber) != nil else {
            throw XCTSkip("the window server gave no picture (the screen is locked or the display is asleep)")
        }
        window.addChildWindow(child, ordered: .above)
        child.orderFrontRegardless()
        let backing = try sessions.map { session -> (CALayer, Bool, [CALayer]) in
            let metal = try XCTUnwrap(session.presenter.views[3]?.metal?.layer)
            return (metal, metal.isHidden, metal.superlayer?.sublayers ?? [])
        }
        let path = FileManager.default.temporaryDirectory.appendingPathComponent("window-canvas-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: path) }
        for covered in [false, true, false] {
            window.covered = covered
            CATransaction.flush()
            let reply = sessions[0].agentInstance.screenshot(["path": path.path, "window": true])
            XCTAssertNil(reply["error"], "\(reply)")
            XCTAssertEqual(reply["content"] as? String, "painted", "covered=\(covered)")
            let rep = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: path)))
            let scale = CGFloat(rep.pixelsWide) / window.frame.width
            func pixel(_ x: CGFloat, _ y: CGFloat) throws -> NSColor {
                let point = content.convert(NSPoint(x: x, y: content.bounds.height - y), to: nil)
                return try XCTUnwrap(rep.paintedColorAt(x: Int(point.x * scale), y: Int((window.frame.height - point.y) * scale)))
            }
            for (index, x) in [CGFloat(30), 150].enumerated() {
                let top = try pixel(x, 23), bottom = try pixel(x, 105), overlay = try pixel(x, 70)
                XCTAssertGreaterThan(top.redComponent, 0.95, "the readback's top stripe is upright")
                XCTAssertLessThan(top.greenComponent, 0.2)
                XCTAssertLessThan(bottom.redComponent, 0.05, "GPU pixels, covered=\(covered), session=\(index)")
                XCTAssertGreaterThan(index == 0 ? bottom.greenComponent : bottom.blueComponent, 0.95)
                let reference = try pixel(x + 50, 70)
                XCTAssertEqual(overlay.redComponent, reference.redComponent, accuracy: 0.02, "the overlay blends as it does over ordinary paint")
                XCTAssertEqual(overlay.greenComponent, reference.greenComponent, accuracy: 0.02)
                XCTAssertEqual(overlay.blueComponent, reference.blueComponent, accuracy: 0.02)
                let blurred = try pixel(x, 38)
                XCTAssertGreaterThan(blurred.redComponent, 0.2, "the panel blurs the GPU stripe")
                XCTAssertGreaterThan(index == 0 ? blurred.greenComponent : blurred.blueComponent, 0.2, "the window server keeps backdrop filters")
                let referenceBlur = try pixel(x + 50, 38)
                XCTAssertGreaterThan(referenceBlur.redComponent, 0.2)
                XCTAssertGreaterThan(index == 0 ? referenceBlur.greenComponent : referenceBlur.blueComponent, 0.2, "blur over ordinary paint in a window with a canvas")
                let clipped = try pixel(x + 70, 105)
                XCTAssertGreaterThan(clipped.redComponent, 0.95, "the canvas stays clipped to its parent")
                XCTAssertGreaterThan(clipped.greenComponent, 0.95)
                XCTAssertGreaterThan(clipped.blueComponent, 0.95)
            }
            let attached = try pixel(110, 130)
            XCTAssertGreaterThan(attached.redComponent, 0.95, "the attached window stays above the painted content")
            XCTAssertGreaterThan(attached.greenComponent, 0.95)
            XCTAssertLessThan(attached.blueComponent, 0.05)
            for (metal, hidden, layers) in backing {
                XCTAssertEqual(metal.isHidden, hidden, "capture restores the Metal layer")
                XCTAssertEqual(metal.superlayer?.sublayers, layers, "capture removes its temporary layer")
            }
        }
        let original = try XCTUnwrap(Agent.ownWindowImage(window.windowNumber))
        let before = NSBitmapImageRep(cgImage: original)
        let after = try XCTUnwrap(NSBitmapImageRep(data: Data(contentsOf: path)))
        XCTAssertEqual(after.pixelsWide, original.width); XCTAssertEqual(after.pixelsHigh, original.height)
        XCTAssertEqual(after.colorSpace, .sRGB)
        // At 2x the rounded corners' outermost pixels too; on a 1x display (a headless Mac's virtual one) a corner's single
        // antialiased pixel varies by a few 255ths from capture to capture, so the top edge's middle alone.
        let points = window.backingScaleFactor >= 2 ? [(0, 0), (original.width / 2, 5), (original.width - 1, 0)] : [(original.width / 2, 5)]
        for (x, y) in points {
            let actual = try XCTUnwrap(after.sRGBColorAt(x: x, y: y))
            let expected = try XCTUnwrap(before.sRGBColorAt(x: x, y: y))
            let actualInside = actual.alphaComponent >= 0.5
            let expectedInside = expected.alphaComponent >= 0.5
            XCTAssertEqual(actualInside, expectedInside, "window shape")
            if actualInside && expectedInside {
                XCTAssertEqual(actual.redComponent, expected.redComponent, accuracy: 0.02, "title bar")
            }
        }
    }

    func testAttachedWindowsUseTheParentCaptureScale() throws {
        func solid(_ color: NSColor, size: CGSize, scale: CGFloat) throws -> CGImage {
            let layer = CALayer()
            layer.bounds = CGRect(origin: .zero, size: size)
            layer.backgroundColor = color.cgColor
            return try XCTUnwrap(Capture.picture(of: layer, size: size, scale: scale))
        }
        let frame = CGRect(x: 40, y: 80, width: 100, height: 100)
        let clipped = CGRect(x: 100, y: 140, width: 50, height: 50)
        let inside = CGRect(x: 60, y: 100, width: 20, height: 20)
        for (parentScale, childScale) in [(CGFloat(2), CGFloat(1)), (1, 2)] {
            let parent = try solid(.white, size: frame.size, scale: parentScale)
            let children = [(clipped, try solid(.yellow, size: clipped.size, scale: childScale)),
                            (inside, try solid(.blue, size: inside.size, scale: childScale))]
            let image = Agent.drawingWindows(children, over: parent, in: frame)
            let rep = NSBitmapImageRep(cgImage: image)
            func pixel(_ x: CGFloat, _ y: CGFloat) throws -> NSColor {
                try XCTUnwrap(rep.sRGBColorAt(x: Int(x * parentScale), y: Int(y * parentScale)))
            }
            let yellow = try pixel(95, 5), blue = try pixel(30, 70), white = try pixel(45, 55)
            XCTAssertGreaterThan(yellow.redComponent, 0.95)
            XCTAssertGreaterThan(yellow.greenComponent, 0.95)
            XCTAssertLessThan(yellow.blueComponent, 0.05, "the child is scaled to points and clipped to the parent")
            XCTAssertLessThan(blue.redComponent, 0.05)
            XCTAssertGreaterThan(blue.blueComponent, 0.95)
            XCTAssertGreaterThan(white.redComponent, 0.95, "a higher resolution child keeps its point size")
        }
    }

    // The module boundary returns asymmetric RGBA pixels. Metal's layer has
    // no such pixels for the window server to copy.
    private func module() -> GpuModule {
        GpuModule(create: { _, _, _, _, _ in 1 }, bind: { _, _, _ in 0 },
            render: { _, _, _, _, _ in 0 }, dirty: { _ in 0 }, destroy: { _ in },
            texture: { _, _, _, _, _ in 0 }, textureMetal: nil, sync: nil,
            childrenMode: { _ in 0 }, readback: { id, _, height, scale, _, bytes, length in
                guard let bytes else { return 1 }
                let row = length / Int((height * scale).rounded())
                for offset in stride(from: 0, to: length, by: 4) {
                    let top = offset < row * Int((20 * scale).rounded())
                    bytes[offset] = top ? 255 : 0
                    bytes[offset + 1] = !top && id == 1 ? 255 : 0
                    bytes[offset + 2] = !top && id == 2 ? 255 : 0
                    bytes[offset + 3] = id == 3 ? 128 : 255
                }
                return 0
            }, child: { _, _, _, _, _, _, _, _, _, _, _, _ in 0 }, childrenCount: { _, _ in 0 }, placement: { _, _, _, _ in 0 },
            shader: nil, validateShader: nil, clearShaders: nil, errorLen: { 0 }, errorPtr: { nil },
            wantsInput: nil, input: nil, messages: nil, published: nil, agent: nil, outPtr: nil)
    }
}
#endif
