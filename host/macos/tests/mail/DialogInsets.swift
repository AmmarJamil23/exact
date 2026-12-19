extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    let dialogs = MacDialogHost(background: false)
    dialogs.host = host
    host.dialogHostStorage = dialogs
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "waiting for \(label), body \(String(describing: find("body").flatMap { host.snapshot?.node($0)?.frame })) review \(String(describing: view("review")?.frame))"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      until(name) { view(name)?.window != nil }
      precondition(host.performAccessiblePress(find(name)!))
    }
    func open() -> NSView {
      press("ask")
      until("sheet") { view("review")?.window?.sheetParent === window }
      return view("review")!.window!.contentView!
    }
    func check(_ pane: NSView, top: CGFloat, left: CGFloat) {
      let expected = CGRect(
        x: left, y: top, width: pane.bounds.width - 24, height: pane.bounds.height - 26)
      until("safe content \(expected)") {
        guard let body = find("body"), let root = view("review"), root.window === pane.window,
          let local = find("local")
        else {
          return false
        }
        return root.convert(root.bounds, to: pane) == expected
          && host.snapshot?.node(body)?.frame.size == expected.size
          && host.snapshot?.node(local)?.height == 0
      }
    }
    let old = open()
    old.additionalSafeAreaInsets = NSEdgeInsets(top: 17, left: 11, bottom: 9, right: 13)
    check(old, top: 17, left: 11)
    old.additionalSafeAreaInsets = NSEdgeInsets(top: 9, left: 13, bottom: 17, right: 11)
    check(old, top: 9, left: 13)
    press("done")
    until("closed") { window.attachedSheet == nil }
    let pane = open()
    precondition(pane !== old)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 20, left: 4, bottom: 6, right: 20)
    old.additionalSafeAreaInsets = .init()
    old.layoutSubtreeIfNeeded()
    check(pane, top: 20, left: 4)
    press("done")
    until("closed again") { window.attachedSheet == nil }
  }
}
