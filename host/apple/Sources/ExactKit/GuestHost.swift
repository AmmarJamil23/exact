// The apps a page hosts: a node of the reserved module tag `exact-app_experimental` runs a compiled plan (its `plan`
// prop, in base64), with its TypeScript's bytecode and module receipt where it has them (`logic`, `receipt`), as a
// guest app, in a session of its own (`ExactApp.makeGuestSession`) shown by an embedded `ExactView` on the node's
// content box. A guest boots with no data, store or I/O (`ExactSession.bootGuest`): it runs in a sandbox, and LLP 1217
// states what that guarantees and what it does not. One with a `guestKey` is kept, paused, with its state, when its
// node leaves (a list's row scrolled away), and comes back when a node with the same key and plan shows; the newest
// few are kept, and none past a memory warning. iOS only: elsewhere the node stays empty.
//
// Guest apps are experimental, as their tag's name says: the tag, its props and what a guest can do may change or be
// removed.
import CExact
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif

package final class GuestHost {
    unowned let session: ExactSession

    init(session: ExactSession) {
        self.session = session
        #if os(iOS)
        memoryWarning = NotificationCenter.default.addObserver(forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.dropKept() }
        }
        #endif
    }

    deinit {
        #if os(iOS)
        memoryWarning.map(NotificationCenter.default.removeObserver)
        #endif
        activation.map(NotificationCenter.default.removeObserver)
    }

    /// Guests' capability calls made before the page's data source was active, run when it is
    private var waiting: [() -> Void] = []
    private var activation: NSObjectProtocol?

    /// Run `call` once the page's data source is active, which runs the `tools` a capability names
    func whenActive(_ call: @escaping () -> Void) {
        guard !session.dataActivated else { return call() }
        waiting.append(call)
        activation = activation ?? NotificationCenter.default.addObserver(forName: ExactSession.dataActivated, object: session, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let calls = self.waiting
                self.waiting = []
                calls.forEach { $0() }
            }
        }
    }

    /// The reserved module tag of an app a page hosts, whose name says that guest apps are experimental
    package static let tag = "exact-app_experimental"

    /// Whether `owner` is an app a page hosts: a module view of the reserved tag
    package static func hosts(_ owner: NodeView) -> Bool { owner.props["nativeViewModuleName"] == tag }

    #if os(iOS)
    private final class Guest {
        let session: ExactSession
        let view: ExactView
        let code: GuestCode
        let key: String
        let title: String
        var booted = false

        init(session: ExactSession, code: GuestCode, key: String, title: String) {
            self.session = session
            view = ExactView(session: session, embedded: true)
            self.code = code
            self.key = key
            self.title = title
        }
    }

    private var guests: [UInt32: Guest] = [:]
    /// The title shown in a node whose plan could not run, with what it was given, so a later prop leaves it be
    private var refused: [UInt32: (label: UILabel, code: GuestCode?, title: String)] = [:]
    /// Guests whose nodes left, newest last, by key
    private var kept: [Guest] = []
    private static let keptLimit = 6
    private var memoryWarning: NSObjectProtocol?

    package func owns(_ owner: NodeView) -> Bool { guests[owner.id] != nil || refused[owner.id] != nil }

    /// `owner`'s props are set: its guest boots, or a new one for a new plan or key, or a kept one comes back
    package func update(_ owner: NodeView) {
        let props = (try? JSONSerialization.jsonObject(with: Data((owner.props["nativeViewProps"] ?? "{}").utf8))) as? [String: Any] ?? [:]
        let title = props["appTitle"] as? String ?? "App"
        let key = props["guestKey"] as? String ?? ""
        // A guest hosts no guest
        let code = session.isGuest ? nil : GuestCode(props)
        // The page may pass, swap or withdraw a capability at any time, the guest running on
        let granted = GuestCapabilities(page: session, props: props, key: key, title: title)
        if let guest = guests[owner.id], guest.code == code, guest.key == key { guest.session.capabilities = granted; return }
        if let shown = refused[owner.id], shown.code == code, shown.title == title { return }
        // A key swapped on the same node keeps the guest it showed; a new plan for the same key replaces it
        remove(owner.id, keeping: guests[owner.id].map { $0.key != key } ?? false)
        guard let code else { return refuse(owner, code: nil, title: title) }
        if !key.isEmpty, let index = kept.firstIndex(where: { $0.key == key }) {
            let guest = kept.remove(at: index)
            guest.session.capabilities = granted
            if guest.code == code { return attach(guest, to: owner) }
            guest.session.destroy()
        }
        let guest = Guest(session: session.app.makeGuestSession(label: "\(session.label)/app-\(owner.id)"), code: code, key: key, title: title)
        guest.session.capabilities = granted
        attach(guest, to: owner)
        boot(guest, in: owner)
    }

    /// `owner`'s box changed: its guest fills the content box, and boots once that has a size
    package func laidOut(_ owner: NodeView) {
        refused[owner.id]?.label.frame = owner.contentBox()
        guard let guest = guests[owner.id] else { return }
        guest.view.frame = owner.contentBox()
        if guest.booted { guest.view.fit() } else { boot(guest, in: owner) }
    }

    /// The node `id` left: its guest is kept by its key, else ends
    package func destroy(id: UInt32) { remove(id, keeping: true) }

    /// The page ends or reloads: every guest ends with it
    package func destroyAll() {
        waiting.removeAll()
        for id in Array(guests.keys) { remove(id, keeping: false) }
        for shown in refused.values { shown.label.removeFromSuperview() }
        refused.removeAll()
        dropKept()
    }

    private func dropKept() {
        kept.forEach { $0.session.destroy() }
        kept.removeAll()
    }

    private func attach(_ guest: Guest, to owner: NodeView) {
        guests[owner.id] = guest
        guest.view.frame = owner.contentBox()
        (owner.clipBox ?? owner).addSubview(guest.view)
        guest.view.page = session.presenter
        if guest.booted { guest.view.fit() }
    }

    /// The guest boots once its view has a size, never inside the page's own batch: that waits for the next turn
    private func boot(_ guest: Guest, in owner: NodeView) {
        let size = guest.view.bounds.size
        guard !guest.booted, size.width > 0, size.height > 0 else { return }
        if session.presenter.applying {
            DispatchQueue.main.async { [weak self, weak owner] in
                guard let self, let owner, self.guests[owner.id] === guest else { return }
                self.boot(guest, in: owner)
            }
            return
        }
        guest.booted = true
        if guest.session.bootGuest(guest.code, size: size).error != nil {
            remove(owner.id, keeping: false)
            refuse(owner, code: guest.code, title: guest.title)
        }
    }

    private func remove(_ id: UInt32, keeping: Bool) {
        refused.removeValue(forKey: id)?.label.removeFromSuperview()
        guard let guest = guests.removeValue(forKey: id) else { return }
        guest.view.removeFromSuperview()
        guard keeping, guest.booted, !guest.key.isEmpty else { return guest.session.destroy() }
        kept.removeAll { other in
            guard other.key == guest.key else { return false }
            other.session.destroy()
            return true
        }
        kept.append(guest)
        while kept.count > Self.keptLimit { kept.removeFirst().session.destroy() }
    }

    /// A plan that cannot run here (missing, made by another Exact, or with TypeScript this app cannot run) shows the
    /// app's title in its place
    private func refuse(_ owner: NodeView, code: GuestCode?, title: String) {
        let label = UILabel()
        label.text = title
        label.textAlignment = .center
        label.textColor = .secondaryLabel
        label.font = .preferredFont(forTextStyle: .footnote)
        label.frame = owner.contentBox()
        (owner.clipBox ?? owner).addSubview(label)
        refused[owner.id] = (label, code, title)
    }
    #else
    package func owns(_ owner: NodeView) -> Bool { false }
    package func update(_ owner: NodeView) {}
    package func laidOut(_ owner: NodeView) {}
    package func destroy(id: UInt32) {}
    package func destroyAll() {}
    #endif
}

extension ExactApp {
    /// A guest app's session: kept out of the app's sessions, so neither the dev loop nor an update gives it the
    /// app's plan, and out of the app's pushes, host events and shared store
    package func makeGuestSession(label: String) -> ExactSession {
        ExactSession(app: self, label: label, isGuest: true)
    }
}

/// What a guest app runs: its plan, and its TypeScript's module receipt and bytecode, empty for a Contract app.
/// Nil for props without a plan, or with one or bytecode that is not base64.
package struct GuestCode: Equatable {
    let plan: Data, receipt: Data, logic: Data

    init?(_ props: [String: Any]) {
        guard let plan = (props["plan"] as? String).flatMap({ Data(base64Encoded: $0) }) else { return nil }
        let text = props["logic"] as? String ?? ""
        guard let logic = text.isEmpty ? Data() : Data(base64Encoded: text) else { return nil }
        (self.plan, self.logic) = (plan, logic)
        receipt = Data((props["receipt"] as? String ?? "").utf8)
    }
}

/// The capabilities a page passes a guest app (LLP 1217 D1): each the name of one of the page's
/// `tools`, which the host calls when the guest uses it. The guest never sees the name.
package struct GuestCapabilities {
    /// The props that pass a capability, by the capability they pass
    static let names = ["fetch"]
    weak var page: ExactSession?
    let handlers: [String: String]
    let key: String, title: String

    init(page: ExactSession, props: [String: Any], key: String, title: String) {
        self.page = page
        handlers = Self.names.reduce(into: [:]) { handlers, name in
            if let handler = props[name] as? String, !handler.isEmpty { handlers[name] = handler }
        }
        (self.key, self.title) = (key, title)
    }
}

/// The page's answer to a capability call, carried from the owner thread to the main one
private final class CapabilityReply {
    let answered: (Data) -> Void
    init(_ answered: @escaping (Data) -> Void) { self.answered = answered }
}

private let capabilityReplied: ExactInvokeReply = { ctx, answer, length in
    guard let ctx else { return }
    let reply = Unmanaged<CapabilityReply>.fromOpaque(ctx).takeRetainedValue()
    let data = answer.map { Data(bytes: $0, count: Int(length)) } ?? Data()
    DispatchQueue.main.async { reply.answered(data) }
}

extension ExactSession {
    /// A guest's use of a capability (LLP 1217 D2): the page's handler runs with the whole request
    /// and what it returns is the guest's response. Never inside the guest's batch: on the next turn.
    func callCapability(_ op: [String: Any]) {
        guard let ticket = (op["ticket"] as? NSNumber)?.uint64Value else { return }
        let call = op["call"] as? [String: Any] ?? [:]
        DispatchQueue.main.async { [weak self] in self?.useCapability(ticket, call) }
    }

    /// The capability as the page passes it now, for a request the guest still waits on: a call made
    /// before the page's data source is active waits for it, then looks again (LLP 1217 G9)
    private func useCapability(_ ticket: UInt64, _ call: [String: Any]) {
        guard state != .destroyed, runtime.requestActive(ticket) else { return }
        let name = call["capability"] as? String ?? ""
        guard !pausedAsGuest, let granted = capabilities, let handler = granted.handlers[name], let page = granted.page,
              page.state != .destroyed else {
            return answerCapability(ticket, "its page passed this app no \(name) capability")
        }
        guard page.dataActivated else { return page.guests.whenActive { [weak self] in self?.useCapability(ticket, call) } }
        let args: [String: Any] = ["request": call["request"] ?? [:], "guest": ["key": granted.key, "title": granted.title]]
        let body: [String: Any] = ["extension": GuestHost.tag, "handle": granted.key, "handler": handler, "args": args]
        guard let text = try? JSONSerialization.data(withJSONObject: body) else {
            return answerCapability(ticket, "its page's \(name) capability could not be called")
        }
        let reply = CapabilityReply { [weak self] answer in self?.capabilityAnswered(ticket, call, answer) }
        page.runtime.invokeModule(String(decoding: text, as: UTF8.self), reply: capabilityReplied, ctx: Unmanaged.passRetained(reply).toOpaque())
    }

    /// The handler's answer, `{"text"}` with what it returned or `{"error", "message"}`: the page logs
    /// why it failed, and the guest learns only that it did
    private func capabilityAnswered(_ ticket: UInt64, _ call: [String: Any], _ answer: Data) {
        guard state != .destroyed, runtime.requestActive(ticket) else { return }
        let reply = (try? JSONSerialization.jsonObject(with: answer)) as? [String: Any] ?? [:]
        // A page busy with a call from the main thread takes this one on the next turn
        if reply["error"] as? String == "InvalidStateError", (reply["message"] as? String)?.hasSuffix("busy") == true {
            return DispatchQueue.main.async { [weak self] in self?.useCapability(ticket, call) }
        }
        guard let text = reply["text"] as? String else {
            return answerCapability(ticket, "its page's \(call["capability"] as? String ?? "") capability failed")
        }
        apply(runtime.fulfillSurface(ticket, kind: 9, body: Data(text.utf8), now: now()))
    }

    private func answerCapability(_ ticket: UInt64, _ refusal: String) {
        guard state != .destroyed, runtime.requestActive(ticket) else { return }
        apply(runtime.fulfillSurface(ticket, kind: 2, body: Data(refusal.utf8), now: now()))
    }
}

extension ExactSession {
    /// Boot a guest app from its code at `size`: the runtime's guest boot, with no store or I/O (`Runtime.bootPlan`),
    /// and none of the app's start location, dev generation, share claim or profile resolver
    @discardableResult
    package func bootGuest(_ code: GuestCode, size: CGSize) -> Batch {
        let started = CACurrentMediaTime()
        primePreferences()
        primeTime()
        let checkpoint = text.checkpoint()
        let batch = runtime.bootPlan(code.plan, width: size.width, height: size.height, guest: (code.receipt, code.logic))
        if batch.error == nil { committedViewportSize = size } else { text.restore(checkpoint) }
        return finishBoot(batch, started: started)
    }

    /// Whether a guest app keeps command `name`: its page's own (dialogs, popovers, focus and selection in its fields,
    /// scrolling inside it, haptics), never the app's (a reload, pickers, sharing, files, permissions, the window's)
    static func guestKeeps(_ name: String, _ args: [Any]) -> Bool {
        switch name {
        case "haptic", "blur", "selectText", "setSelectionRange", "setRangeText", "removeAllRanges", "cancelReorder", "showPopover",
             "hidePopover", "togglePopover", "showModal", "scrollIntoView", "scrollToFragment", "format", "postMessage": true
        case "focus": !args.isEmpty
        case "close": args.first is String
        case "scrollBy": args.count == 3 && args.first is String
        default: false
        }
    }

    /// A kept guest away from its node (`GuestHost`): its clock, timers and frames wait until it shows again
    package var pausedAsGuest: Bool {
        #if os(iOS) || os(tvOS)
        isGuest && view?.window == nil
        #else
        false
        #endif
    }
}

#if os(iOS) || os(tvOS)
extension Presenter {
    /// The presenter that keeps a field above the keys: a guest's page's, whose scrollers hold the guest, else this one
    var revealOwner: Presenter? { session?.isGuest == true ? session?.view?.page : self }

    /// A press's end of editing, `endEditing(pressed:)`: in a guest whose own editing it ends none of, its page's, as
    /// a press on the page would end it. A guest's `blur` command stays its own.
    @discardableResult
    package func endEditingForPress(_ view: UIView?) -> Bool {
        if endEditing(pressed: view) { return true }
        guard let page = revealOwner, page !== self else { return false }
        return page.endEditing(pressed: view)
    }
}

extension NodeView {
    /// Whether a guest app's view lies between `view` and `top`, its ancestor: a touch or a long press there is the
    /// guest's. A `view` outside `top`, such as one in a guest's own popover, is not.
    package static func inGuest(_ view: UIView?, below top: UIView) -> Bool {
        var guest = false, at = view
        while let current = at {
            if current === top { return guest }
            if let page = current as? ExactView, page.embedded { guest = true }
            at = current.superview
        }
        return false
    }
}
#endif
