#if os(iOS)
import UIKit

extension ExactView {
    /// Keep a responder only for authored keyboard input. A field, controller
    /// or native menu retains ownership of the window's input.
    func syncKeyboardFocus(afterMenu: Bool = false) {
        guard !embedded else { return } // a guest's page holds the focus
        let p = session.presenter
        guard session.state != .destroyed else { return }
        guard canBecomeFirstResponder else {
            if isFirstResponder { _ = resignFirstResponder() }
            return
        }
        guard !isFirstResponder, let window, window.isKeyWindow, !p.menus.focus.suspended,
              !p.navigation.defersFocus, !p.modals.defersFocus, p.pendingFocusNode == nil else { return }
        if let responder = FirstResponder.current, responder !== self,
           !(afterMenu && FirstResponder.standsInForAMenu(responder)) { return }
        func occupied(_ view: UIView) -> Bool {
            if view !== self, view.isFirstResponder { return true }
            if ViewPresentation.controllers(for: view, layout: true).contains(where: { $0.isFirstResponder }) { return true }
            return view.subviews.contains(where: occupied)
        }
        guard !occupied(window) else { return }
        _ = becomeFirstResponder()
    }
}
#endif
