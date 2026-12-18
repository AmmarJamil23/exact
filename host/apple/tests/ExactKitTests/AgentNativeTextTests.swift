#if os(iOS) || os(macOS)
import XCTest
@testable import ExactKit
@testable import ExactNativeViews

#if os(iOS)
import UIKit
@testable import ExactDialogs
private typealias ProbeView = UIView

final class AgentNativeTextIOSTests: XCTestCase {
    private var session: ExactSession!
    private var window: UIWindow!
    private var owner: NodeView!
    private var editor: ProbeEditor!

    override func setUpWithError() throws {
        try super.setUpWithError()
        ExactDialogs.install()
        try TextProbe.install()
        session = ExactApp.shared.makeSession(label: "native-text")
        let p = session.presenter
        let scene = hostedWindowScene()
        window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        window.rootViewController!.view.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        try XCTUnwrap(session.nativeViews).install(module: UnsafeMutableRawPointer(bitPattern: 1)!)
        owner = NodeView(id: 10, kind: "native", presenter: p)
        owner.frame = CGRect(x: 12, y: 80, width: 290, height: 52)
        p.viewport.addSubview(owner)
        p.views[10] = owner
        session.natives.create(owner: owner)
        owner.props = ["nativeViewModuleName": "probe-editor", "nativeViewProps": "{}"]
        session.natives.update(owner)
        window.layoutIfNeeded()
        editor = try mountedEditor()
    }

    override func tearDown() {
        editor?.onFocus = nil
        session?.natives.destroy(id: 10)
        session?.destroy()
        session = nil
        owner = nil
        editor = nil
        window?.isHidden = true
        window = nil
        NativeViews.uninstallTable()
        super.tearDown()
    }

    private func mountedEditor() throws -> ProbeEditor {
        let root = try XCTUnwrap(session.nativeViews?.entries[owner.id]?.view as? ProbeRoot)
        return try XCTUnwrap(root.subviews.first as? ProbeEditor)
    }

    private func type(_ text: String) -> [String: Any] {
        Agent(session: session).type(["id": 10, "text": text])
    }

    func testTypingFocusesTheModulesOwnEditorAndDeliversTextOnce() {
        let text = "Café ☕️\n@src/App"
        let reply = type(text)
        XCTAssertEqual(reply["delivery"] as? String, "native-module", "\(reply)")
        XCTAssertEqual(reply["typed"] as? Int, 10)
        XCTAssertTrue(editor.isFirstResponder)
        XCTAssertEqual(editor.received, [text])
        XCTAssertNil(type("")["error"])
        XCTAssertEqual(editor.received, [text, ""])
    }

    func testUnreachableAndReadOnlyEditorsRefuseInput() {
        for key in ["disabled", "inert", "editable"] {
            owner.props[key] = key == "editable" ? "false" : "true"
            XCTAssertNotNil(type(key)["error"])
            owner.props[key] = nil
        }
        owner.isHidden = true
        XCTAssertEqual(type("hidden owner")["error"] as? String, "native view is unavailable, hidden, inert, disabled or replaced")
        owner.isHidden = false
        editor.isHidden = true
        XCTAssertNotNil(type("hidden field")["error"])
        editor.isHidden = false
        editor.isEnabled = false
        XCTAssertNotNil(type("disabled field")["error"])
        editor.isEnabled = true
        editor.removeFromSuperview()
        window.rootViewController!.view.addSubview(editor)
        XCTAssertNotNil(type("outside the module")["error"])
        XCTAssertTrue(editor.received.isEmpty)
    }

    func testAClippedBlurForwardsToTheEnabledEditorOnly() throws {
        let p = session.presenter
        let blur = NodeView(id: 11, kind: "view", presenter: p)
        p.views[11] = blur
        blur.frame = p.viewport.bounds
        p.viewport.addSubview(blur)
        blur.style["overflow_x"] = .string("hidden")
        blur.style["overflow_y"] = .string("hidden")
        blur.updateMaterial("material")
        blur.container.addSubview(owner)
        window.layoutIfNeeded()
        let effect = try XCTUnwrap(blur.materialView)
        XCTAssertTrue(owner.isDescendant(of: effect.contentView))
        XCTAssertFalse(effect.isUserInteractionEnabled)
        let facts = Agent(session: session).visibility(of: owner, region: owner.bounds, box: owner.frame).facts
        XCTAssertEqual((facts["visible"] as? [String: Any])?["inert"] as? Bool, false)
        editor.isEnabled = false
        XCTAssertNotNil(type("disabled")["error"])
        editor.isEnabled = true
        XCTAssertNil(type("forwarded")["error"])
        XCTAssertEqual(editor.received, ["forwarded"])
    }

    func testACanvasOverlayKeepsItsEditorReachableWhileComposited() throws {
        let p = session.presenter
        let canvas = NodeView(id: 11, kind: "canvas", presenter: p)
        p.views[11] = canvas
        canvas.frame = p.viewport.bounds
        p.viewport.addSubview(canvas)
        canvas.container.addSubview(owner)
        window.layoutIfNeeded()
        let overlay = try XCTUnwrap(canvas.overlay)
        XCTAssertTrue(overlay.canvasOverlayOwner === canvas)
        overlay.alpha = 0
        XCTAssertTrue(Agent(session: session).visibility(of: owner, region: owner.bounds, box: owner.frame).canvas === canvas)
        overlay.isHidden = true
        XCTAssertNotNil(type("hidden")["error"])
        overlay.isHidden = false
        overlay.isUserInteractionEnabled = false
        XCTAssertNotNil(type("disabled")["error"])
        overlay.isUserInteractionEnabled = true
        editor.alpha = 0
        XCTAssertNotNil(type("transparent")["error"])
        editor.alpha = 1
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertNil(type("composited")["error"])
        XCTAssertEqual(editor.received, ["composited"])
    }

    func testNativeEditorAlphaFollowsUIKitHitTesting() {
        let point = CGPoint(x: editor.bounds.midX, y: editor.bounds.midY)
        XCTAssertNotNil(editor.hitTest(point, with: nil))
        for alpha: CGFloat in [0, 0.005, 0.01, 0.02] {
            editor.alpha = alpha
            let hits = editor.hitTest(point, with: nil) != nil
            XCTAssertEqual(type("edge")["error"] == nil, hits, "alpha \(alpha) stored as \(editor.alpha)")
        }
    }

    func testAnEditorOutsideItsSessionCannotTakeFocusOrInput() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        window.rootViewController!.view.addSubview(owner)
        XCTAssertTrue(owner.window === window)
        XCTAssertNil(session.presenter.surface(containing: owner, includingRetiring: false))
        XCTAssertNotNil(type("outside")["error"])
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertEqual(root.attempts, 0)
    }

    func testMovingTheOwnerOutsideItsSessionDuringFocusPreventsDelivery() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        editor.onFocus = { [unowned self] in window.rootViewController!.view.addSubview(owner) }
        XCTAssertNotNil(type("moved")["error"])
        XCTAssertTrue(owner.window === window)
        XCTAssertNil(session.presenter.surface(containing: owner, includingRetiring: false))
        XCTAssertEqual(root.attempts, 0)
    }

    func testHiddenOwnerDoesNotReceiveTextOrTakeFocus() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        for visibility in ["hidden", "collapse"] {
            owner.style["visibility"] = .string(visibility)
            XCTAssertNotNil(type("hidden")["error"])
            XCTAssertFalse(editor.isFirstResponder)
            XCTAssertEqual(root.attempts, 0)
        }
        owner.style["visibility"] = .string("visible")
        XCTAssertNil(type("visible")["error"])
        XCTAssertEqual(editor.received, ["visible"])
    }

    func testHidingTheOwnerDuringFocusPreventsInput() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        editor.onFocus = { [weak self] in self?.owner.style["visibility"] = .string("hidden") }
        XCTAssertNotNil(type("stale")["error"])
        XCTAssertTrue(owner.cssVisibilityHidden)
        XCTAssertEqual(root.attempts, 0)
    }

    func testModalKeepsItsFocusAndBlocksInputToTheBackgroundEditor() throws {
        guard window.windowScene != nil else { throw missing("scene", "presenting a modal dialog with a focused text field") }
        let p = session.presenter
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        let painted: [String: Any] = ["background_color": [255, 255, 255, 255], "written": ["background_color"]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "prompt", "semanticTag": "dialog"], "style": painted],
            ["op": "create", "id": 21, "kind": "input", "props": ["id": "answer"], "handlers": ["input"]],
            ["op": "create", "id": 22, "kind": "view", "style": painted],
            ["op": "children", "id": 22, "ids": [21]],
            ["op": "children", "id": 20, "ids": [22]],
            ["op": "children", "id": 1, "ids": [10, 20]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 320, "h": 560],
            ["op": "frame", "id": 22, "x": 0, "y": 0, "w": 320, "h": 240],
            ["op": "frame", "id": 10, "x": 12, "y": 80, "w": 290, "h": 52],
            ["op": "frame", "id": 20, "x": 0, "y": 0, "w": 320, "h": 240],
            ["op": "frame", "id": 21, "x": 20, "y": 80, "w": 260, "h": 52]
        ]))
        p.viewport.layoutIfNeeded()
        let dialog = try XCTUnwrap(p.views[20])
        XCTAssertTrue(dialog.wrote("background_color"))
        p.dialogCommand("showModal", "prompt")
        waitFor("modal presented") { p.dialogs.topDialog === dialog && !p.menus.inTransition }
        defer {
            p.dialogCommand("close", "prompt")
            waitFor("modal closed") { p.dialogs.topDialog == nil && !p.menus.inTransition }
        }
        XCTAssertTrue(p.dialogs.topDialog === dialog)
        let field = try XCTUnwrap(p.views[21]?.field)
        XCTAssertNotNil(field.window)
        XCTAssertTrue(field.becomeFirstResponder())
        XCTAssertTrue(p.inertUnderModalDialog(owner))
        XCTAssertNotNil(owner.window)
        XCTAssertNotNil(type("background")["error"])
        XCTAssertTrue(field.isFirstResponder)
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertEqual(root.attempts, 0)
        XCTAssertTrue(editor.received.isEmpty)
    }

    func testChangingEditabilityDuringFocusRefusesDelivery() {
        editor.onFocus = { [weak self] in self?.owner.props["editable"] = "false" }
        XCTAssertNotNil(type("stale")["error"])
        XCTAssertEqual(owner.props["editable"], "false")
        XCTAssertTrue(editor.received.isEmpty)
    }

    func testRedirectingFocusDoesNotRetargetTheRequest() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        let other = ProbeEditor(frame: editor.frame)
        editor.onFocus = { [weak root] in root?.insertSubview(other, at: 0) }
        XCTAssertNotNil(type("stale")["error"])
        XCTAssertTrue(root.subviews.first === other)
        XCTAssertEqual(root.attempts, 0)
    }

    func testLosingInteractionDuringFocusPreventsInput() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        editor.onFocus = { [weak root] in root?.isUserInteractionEnabled = false }
        XCTAssertNotNil(type("disabled")["error"])
        XCTAssertFalse(root.isUserInteractionEnabled)
        XCTAssertEqual(root.attempts, 0)
    }

    func testASelectableReadOnlyTextViewDoesNotTakeFocusOrInput() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        let text = UITextView(frame: editor.frame)
        text.isSelectable = true
        text.isEditable = false
        root.insertSubview(text, at: 0)
        XCTAssertNotNil(type("read only")["error"])
        XCTAssertFalse(text.isFirstResponder)
        XCTAssertEqual(root.attempts, 0)
    }

    func testMissingHooksRefuseBeforeFocus() throws {
        let table = try XCTUnwrap(NativeProcess.table).get()
        let input = table.agentInput
        table.agentInput = nil
        XCTAssertEqual(type("no input")["error"] as? String, "native view does not support agent input")
        XCTAssertFalse(editor.isFirstResponder)
        table.agentInput = input
        table.focusTarget = nil
        XCTAssertEqual(type("no target")["error"] as? String, "native view does not support agent input")
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertTrue(editor.received.isEmpty)
    }

    func testAModuleRefusalDoesNotFallBackToTypingInTheField() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        root.reject = true
        let result = type("refused")
        XCTAssertEqual(result["error"] as? String, "native view refused agent input")
        XCTAssertNil(result["typed"])
        XCTAssertEqual(root.attempts, 1)
        XCTAssertTrue(editor.received.isEmpty)
        XCTAssertTrue(editor.text?.isEmpty != false)
    }

    func testReplacingTheModuleWhileResolvingItsTargetRefusesBeforeFocus() throws {
        let root = try XCTUnwrap(editor.superview as? ProbeRoot)
        root.onLookup = { [unowned self] in
            session.natives.destroy(id: 10)
            session.natives.create(owner: owner)
            session.natives.update(owner)
        }
        XCTAssertNotNil(type("stale")["error"])
        let replacement = try mountedEditor()
        XCTAssertFalse(editor === replacement)
        XCTAssertFalse(editor.isFirstResponder)
        XCTAssertFalse(replacement.isFirstResponder)
        XCTAssertEqual(root.attempts, 0)
        XCTAssertTrue(replacement.received.isEmpty)
    }

    func testReplacingAModuleDuringFocusDoesNotDeliverToEitherEditor() throws {
        editor.onFocus = { [unowned self] in
            session.natives.destroy(id: 10)
            session.natives.create(owner: owner)
            session.natives.update(owner)
        }
        XCTAssertNotNil(type("stale")["error"])
        let replacement = try mountedEditor()
        XCTAssertFalse(editor === replacement)
        XCTAssertTrue(editor.received.isEmpty)
        XCTAssertTrue(replacement.received.isEmpty)
    }
}

private final class ProbeEditor: UITextField {
    var received: [String] = []
    var onFocus: (() -> Void)?
    override func becomeFirstResponder() -> Bool {
        let didFocus = super.becomeFirstResponder()
        if didFocus { onFocus?() }
        return didFocus
    }
}

#elseif os(macOS)
import AppKit
private typealias ProbeView = NSView

final class AgentNativeTextMacTests: XCTestCase {
    func testAppKitStillDeliversTheModulesTextAndKeyPayloads() throws {
        _ = NSApplication.shared
        try TextProbe.install()
        defer { NativeViews.uninstallTable() }
        let p = Presenter()
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 340, height: 140),
                              styleMask: .titled, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let owner = NodeView(id: 10, kind: "native", presenter: p)
        owner.frame = CGRect(x: 12, y: 20, width: 290, height: 52)
        try XCTUnwrap(window.contentView).addSubview(owner)
        let natives = NativeViews()
        natives.install(module: UnsafeMutableRawPointer(bitPattern: 1)!)
        natives.firstFrameTags = ["probe-editor"]
        natives.create(owner: owner)
        defer { natives.destroy(id: owner.id) }
        owner.props = ["nativeViewModuleName": "probe-editor", "nativeViewProps": "{}"]
        natives.update(owner)
        let root = try XCTUnwrap(natives.entries[owner.id]?.view as? ProbeRoot)
        let editor = try XCTUnwrap(root.subviews.first as? ProbeEditor)
        let token = try XCTUnwrap(natives.inputToken(owner))
        for payload in [["text": "Café ☕️"], ["key": "Enter", "phase": "down"], ["key": "Enter", "phase": "up"]] {
            let reply = natives.input(owner, request: payload, token: payload["phase"] == "up" ? token : nil)
            XCTAssertEqual(reply["delivery"] as? String, "native-module", "\(reply)")
            XCTAssertTrue(editor.isFirstResponder)
        }
        XCTAssertEqual(editor.received, ["Café ☕️"])
        XCTAssertEqual(root.keys, ["Enter down", "Enter up"])
        owner.isHidden = true
        XCTAssertNotNil(natives.input(owner, request: ["text": "hidden"])["error"])
        XCTAssertEqual(root.attempts, 3)
    }
}

private final class ProbeEditor: NSView {
    var received: [String] = []
    override var acceptsFirstResponder: Bool { true }
    var isFirstResponder: Bool { window?.firstResponder === self }
}
#endif

private final class ProbeRoot: ProbeView {
    var attempts = 0
    var onLookup: (() -> Void)?
    var reject = false
    var keys: [String] = []
}

private enum TextProbe {
    static func install() throws {
        // Version 5 modules expose agentInput at byte 64 and focusTarget at byte 112.
        let focusOffset = 112
        var bytes = [UInt8](repeating: 0, count: max(Int(NativeTable.size), focusOffset + MemoryLayout<NativeTable.ViewFn>.size))
        func put<T>(_ value: T, _ offset: Int) {
            withUnsafeBytes(of: value) { for (i, byte) in $0.enumerated() { bytes[offset + i] = byte } }
        }
        let create: NativeTable.CreateFn = { _, _, _, _, _, _, _, _, _, _, _ in
            let root = ProbeRoot()
            let editor = ProbeEditor(frame: CGRect(x: 0, y: 0, width: 290, height: 52))
            root.addSubview(editor)
            return Unmanaged.passRetained(root).toOpaque()
        }
        let view: NativeTable.ViewFn = { $0 }
        let focus: NativeTable.ViewFn = { raw in
            let root = Unmanaged<ProbeRoot>.fromOpaque(raw!).takeUnretainedValue()
            let target = root.subviews.first
            root.onLookup?()
            return target.map { Unmanaged.passUnretained($0).toOpaque() }
        }
        let set: NativeTable.SetFn = { _, _, _, _, _ in 0 }
        let input: NativeTable.SetFn = { raw, json, length, _, _ in
            let root = Unmanaged<ProbeRoot>.fromOpaque(raw!).takeUnretainedValue()
            root.attempts += 1
            guard !root.reject, let field = root.subviews.first as? ProbeEditor, field.isFirstResponder,
                  let json, let values = try? JSONDecoder().decode([String: String].self, from: Data(bytes: json, count: Int(length))) else { return 1 }
            if let text = values["text"] { field.received.append(text) }
            else if let key = values["key"], let phase = values["phase"] { root.keys.append("\(key) \(phase)") }
            else { return 1 }
            return 0
        }
        let destroy: NativeTable.DestroyFn = { Unmanaged<ProbeRoot>.fromOpaque($0!).release() }
        let module: NativeTable.ModuleCreateFn = { _, _, _, _, _, _, _ in nil }
        let none: NativeTable.ModuleDestroyFn = { _ in }
        let call: NativeTable.ModuleLaterFn = { _, _, _, _, _ in }
        put(NativeViews.tableMajor, 0)
        put(UInt32(bytes.count), 4)
        put(create, 16)
        put(view, 24)
        put(set, 32)
        put(destroy, 48)
        put(input, 64)
        put(module, 72)
        put(none, 80)
        put(call, 88)
        put(call, 96)
        put(focus, focusOffset)
        #"{"probe-editor":{"snapshot":false}}"#.withCString { roster in
            put(UnsafeRawPointer(roster), 8)
            bytes.withUnsafeBytes { NativeViews.install(table: $0.baseAddress!) }
        }
        let table = try XCTUnwrap(NativeProcess.table).get()
        XCTAssertNotNil(table.agentInput)
        XCTAssertNotNil(table.focusTarget)
    }
}
#endif
