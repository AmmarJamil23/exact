// A custom invoker's activation (HTML's activation behaviour): the nearest
// button on a press's path owns activation after the press handler runs.

#if os(iOS) || os(tvOS)
import UIKit

/// A weak reference to one incarnation of a `NodeView` (LLP 1068 §4.9):
/// resolves to nil once the node pool parks (`incarnation == 0`) or rebinds
/// the view to another node.
@propertyWrapper
package struct NodeRef {
    private weak var node: NodeView?
    package private(set) var incarnation: UInt64
    package init(wrappedValue: NodeView? = nil) {
        node = wrappedValue
        incarnation = wrappedValue?.incarnation ?? 0
    }
    package var wrappedValue: NodeView? {
        get { node.flatMap { incarnation != 0 && $0.incarnation == incarnation ? $0 : nil } }
        set {
            node = newValue
            incarnation = newValue?.incarnation ?? 0
        }
    }
}

/// The transparent button `MenuHost` lays over an invoker, above its
/// children: a touch anywhere in the invoker opens its menu, as on a UIButton
/// whose subviews are its content. What the invoker's own hit test would
/// reach without it keeps the touch when it is interactive itself: a field,
/// a control, a link, a node with its own press or target, or a platform
/// view that takes touches (a module's or a hatch's, with a recognizer).
/// Its highlight is one holder of the invoker's press look, as a UIButton's
/// content dims while a finger holds it; a press contact is the other.
class InvokerButton: UIButton {
    /// Where the surface draws it, inside a placed canvas child (PlacedAccessibilityIOS.swift).
    override var accessibilityFrame: CGRect {
        get { placedAccessibilityFrame ?? super.accessibilityFrame }
        set { super.accessibilityFrame = newValue }
    }
    override var accessibilityActivationPoint: CGPoint {
        get { placedActivationPoint(from: super.accessibilityActivationPoint) ?? super.accessibilityActivationPoint }
        set { super.accessibilityActivationPoint = newValue }
    }
    @NodeRef var invoker: NodeView? = nil { didSet { if pressing !== invoker { releasePress() } } }
    /// The node this button's highlight pressed, until it lets go.
    @NodeRef private(set) var pressing: NodeView? = nil
    /// Inside the invoker's own hit test, which must not find this button.
    private var resolving = false
    override var isHighlighted: Bool {
        didSet {
            guard isHighlighted != oldValue else { return }
            releasePress()
            if isHighlighted, let invoker { pressing = invoker; invoker.pressed = true }
        }
    }
    func releasePress() {
        guard let node = pressing else { return }
        pressing = nil
        if !node.hasPressContact { node.pressed = false }
    }
    /// Click count and device for this touch lift (`MenuHost.openConfirmation`); none for VoiceOver or programmatic actions.
    private(set) var liftedInput: PressInput?
    func takeLiftedInput() -> PressInput? { defer { liftedInput = nil }; return liftedInput }
    #if os(iOS)
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        liftedInput = touches.first?.pressInput; defer { liftedInput = nil }
        super.touchesEnded(touches, with: event)
    }
    #endif
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        super.touchesCancelled(touches, with: event)
        releasePress()
    }
    override func didMoveToSuperview() {
        super.didMoveToSuperview()
        if superview == nil { releasePress() }
    }
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard !resolving, let hit = super.hitTest(point, with: event) else { return nil }
        guard let invoker, superview === invoker else { return hit }
        // No event: a touch's side effects (a paragraph's text interaction,
        // a swipe row's cell) belong to the real pass, not this question.
        resolving = true
        let target = invoker.hitTest(convert(point, to: invoker), with: nil)
        resolving = false
        // Nothing there takes touches (`pointer-events: none`): nor does this.
        guard let target else { return nil }
        var at: UIView? = target
        while let view = at, view !== invoker {
            if view !== invoker.scroll, Self.interactive(view) { return nil }
            at = view.superview
        }
        return hit
    }
    private static func interactive(_ view: UIView) -> Bool {
        guard let node = view as? NodeView else {
            #if os(iOS)
            if (view as? UITextView)?.isEditable == true { return true }
            #endif
            if (view as? UIControl)?.isEnabled == true { return true }
            return view.gestureRecognizers?.contains { $0.isEnabled } == true
        }
        if node.field != nil || node.textArea != nil || node.isSurfaceControl { return true }
        if node.kind == "button" || node.kind == "control" || node.handlers.contains("press") { return true }
        return ["href", "popovertarget", "commandfor"].contains { !(node.props[$0] ?? "").isEmpty }
    }
}

extension MenuHost {
    /// The node a touch on `source` presses, as a touch resolves it: its own
    /// handler, else the nearest ancestor's, out of a presentation, none past
    /// a disabled or inert node; and whether the press bubbled to it.
    func pressTarget(of source: NodeView) -> (node: NodeView, bubbled: Bool)? {
        guard let presenter, !source.inert else { return nil }
        var at: UIView? = source
        while let view = at, !(view is ExactView) {
            if let node = view as? NodeView {
                if node.disabled || node.authoredInert { return nil }
                let box = presenter.pressBox(of: node, from: source)
                if node.takesPress(bubbled: box !== node) { return (node, box !== node) }
            }
            at = presenter.listenerParent(of: view) ?? view.superview
        }
        return nil
    }
    /// Dispatches that press, then runs what `source` invokes unless it
    /// opens something: the caller presents that. The press itself invokes
    /// nothing, as `source`, the innermost button, owns activation; so a
    /// handler that retargets it to hide or close an open popover hides it.
    func pressAsTouched(_ source: NodeView, input: PressInput? = nil) {
        guard let (node, bubbled) = pressTarget(of: source) else { return }
        let token = source.incarnation
        presenting(source) {
            withoutInvocation(of: node) { presenter?.press(node.id, input: input, bubbled: bubbled) }
            guard source.incarnation == token, presenter?.views[source.id] === source else { return }
            invoke(source, bubbled: presenter?.pressBox(of: source, from: source) !== source)
        }
    }
    /// Another path owns activation; dispatch this node's handler alone.
    func withoutInvocation(of source: NodeView?, _ press: () -> Void) {
        let previous = invocationOwner
        invocationOwner = source
        defer { invocationOwner = previous }
        press()
    }
    /// The caller presents what `source` opens; its press runs the rest.
    func presenting(_ source: NodeView, _ press: () -> Void) {
        let previous = presentationOwner
        presentationOwner = source
        defer { presentationOwner = previous }
        press()
    }

    /// The innermost button owns activation, even when it names no target.
    func invoker(from touched: NodeView) -> NodeView? {
        guard let node = presenter?.activationButton(from: touched),
              !(node.props["popovertarget"] ?? "").isEmpty || !(node.props["commandfor"] ?? "").isEmpty else { return nil }
        return node
    }

    /// Activation belongs to the button, while its press can reach another listener.
    /// A native control that took the touch (`consumed`) consumes it: only its own press runs.
    @discardableResult
    func activating(from touched: NodeView, pressing target: NodeView?, consumed: Bool = false, _ press: () -> Void) -> NodeView? {
        #if os(iOS)
        if !consumed {
            let source = presenter?.activationButton(from: touched)
            if source !== target {
                let token = source?.incarnation
                let bubbled = source.map { presenter?.pressBox(of: $0, from: touched) !== $0 } ?? false
                withoutInvocation(of: target, press)
                guard let source, source.incarnation == token, live(source), eligible(source) else { return nil }
                invoke(source, bubbled: bubbled)
                return source
            }
        }
        #endif
        press()
        return nil
    }

    /// The overlay kept over `v`, if it was made for the same kind: a menu's
    /// presents its menu as its primary action, a confirmation's runs the
    /// action that opens the alert. An invoker whose target changes kind
    /// gets a new one, as `ControlHost.control(for:)` remakes a control.
    func overlay(of v: NodeView, menu: Bool) -> UIButton? {
        guard let kept = overlays[v.id] else { return nil }
        if kept.showsMenuAsPrimaryAction == menu { return kept }
        dropOverlay(v.id)
        return nil
    }
    func dropOverlay(_ id: UInt32) {
        guard let b = overlays.removeValue(forKey: id) else { return }
        #if os(iOS)
        (b as? MenuButton)?.dismissMenu()
        #endif
        b.removeFromSuperview()
        (b as? InvokerButton)?.invoker = nil
        #if os(iOS)
        if let menu = b as? MenuButton {
            menu.menus = nil
            menu.popover = nil
            menu.toggled = nil
            menu.focus = nil
            menu.menu = nil
        }
        #endif
        menuShapes[id] = nil
    }

    #if os(iOS)
    /// Invokers whose `MenuButton` UIKit or the app ever touched (monotonic, so dropping and
    /// recreating the overlay never re-enables parking for that row).
    func noteTouchedMenuInvoker(_ node: NodeView?) {
        if let node { touchedMenuInvokers.add(node) }
    }
    func isTouchedMenuInvoker(_ node: NodeView) -> Bool {
        touchedMenuInvokers.anyObject != nil && touchedMenuInvokers.contains(node)
    }
    /// Toggle callback bound to one incarnation of `pop`, so a parked or rebound
    /// popover never receives events from an earlier row's menu.
    func menuToggle(for pop: NodeView) -> (Bool) -> Void {
        let popID = pop.id, popRef = NodeRef(wrappedValue: pop)
        return { [weak self, weak presenter] open in
            if !open, self?.presentedMenu[popID] == popRef.incarnation { self?.presentedMenu = [:] }
            guard let pop = popRef.wrappedValue else { return }
            presenter?.popoverEvents.changed(pop, open: open)
        }
    }
    /// A custom menu overlay that UIKit has never asked for anything and that is at rest.
    func parkableOverlay(of node: NodeView) -> UIView? {
        guard let b = overlays[node.id] as? MenuButton, b.invoker === node, b.superview === node,
              b.canPark else { return nil }
        return b
    }
    /// Drop and strip an untouched overlay when its row parks; `sync()` creates a fresh one for the next row.
    func parkOverlay(of node: NodeView) {
        guard let b = overlays.removeValue(forKey: node.id) as? MenuButton else { return }
        assert(b.canPark && !isTouchedMenuInvoker(node), "only an untouched overlay at rest parks")
        b.menu = nil
        b.popover = nil
        b.toggled = nil
        b.focus = nil
        b.menus = nil
        b.invoker = nil
        b.showsMenuAsPrimaryAction = false
        b.accessibilityLabel = nil
        b.accessibilityIdentifier = nil
        b.removeFromSuperview()
        menuShapes[node.id] = nil
    }
    #endif
}
#endif
