extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView,
      let registry = windowRegistryStorage as? MacWindowRegistry
    else { fatalError("missing primary") }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while !ready() {
        guard Date() < deadline else { fatalError("waiting for \(label)") }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func check(_ label: String, _ open: Int, hidden: Bool) {
      NSLog("Checking %@", label)
      let count = open + (hidden ? 1 : 0)
      let regular = expectRegular && open > 0
      until(label) {
        registry.liveCount == count && self.keptWindow.active == hidden
          && NSApp.activationPolicy() == (regular ? .regular : .accessory)
      }
    }
    func find(_ name: String) -> UInt32 {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else { fatalError(name) }
      return id
    }
    func show() {
      guard let menu = host.menuHostStorage as? MacMenuHost,
        let status = menu.statusStorage as? MacStatusItems,
        let button = status.items[find("show")]?.button
      else { fatalError("missing primary status item") }
      button.performClick(nil)
      until("primary restored") { window.isVisible && !self.keptWindow.active }
    }
    func open(_ target: String, _ id: UInt64) -> ExactWindow {
      guard let view = host.views[find(target)] else { fatalError(target) }
      let center = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
      for type in [NSEvent.EventType.leftMouseDown, NSEvent.EventType.leftMouseUp] {
        let event = NSEvent.mouseEvent(
          with: type, location: center, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!
        if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
      }
      until(target) { registry.findWindow(sessionId: id, targetId: nil)?.isVisible == true }
      return registry.findWindow(sessionId: id, targetId: nil)!
    }
    until("initial frame") { host.firstFrameTime != nil && hasMacStatusItems(host) }
    check("menu only", 0, hidden: true)
    show()
    check("main", 1, hidden: false)
    let settings = open("settings", 2)
    check("main and settings", 2, hidden: false)
    if expectNamed {
      precondition(settings.contentMinSize == NSSize(width: 540, height: 520))
      precondition(settings.contentView?.bounds.size == NSSize(width: 540, height: 560))
    } else {
      precondition(settings.contentMinSize == NSSize(width: 820, height: 540))
    }
    settings.setContentSize(NSSize(width: 900, height: 580))
    // Keep the whole saved frame onscreen so AppKit need not move it on reopen.
    settings.setFrameOrigin(NSPoint(x: 60, y: 70))
    let saved = settings.frame
    NSLog("Checking saved frame %@", NSStringFromRect(saved))
    window.performClose(nil)
    check("settings only", 1, hidden: true)
    let panel = NSPanel(
      contentRect: NSRect(x: 100, y: 100, width: 200, height: 120),
      styleMask: [.titled, .utilityWindow], backing: .buffered, defer: false)
    panel.hidesOnDeactivate = false
    panel.orderFront(nil)
    until("visible panel") { panel.isVisible }
    settings.close()
    check("panel only", 0, hidden: true)
    precondition(panel.isVisible)
    panel.orderOut(nil)
    show()
    let reopened = open("settings", 3)
    NSLog("Checking restored frame %@", NSStringFromRect(reopened.frame))
    guard reopened.frame == saved else {
      fatalError("Settings restored \(reopened.frame), expected \(saved)")
    }
    window.makeKeyAndOrderFront(nil)
    let document = open("compose", 4)
    check("all three", 3, hidden: false)
    window.performClose(nil)
    check("two secondary windows", 2, hidden: true)
    reopened.close()
    check("only the document", 1, hidden: true)
    if expectRegular {
      document.miniaturize(nil)
      until("minimized") { document.isMiniaturized }
      check("only a minimized document", 1, hidden: true)
      document.deminiaturize(nil)
      until("restored") { document.isVisible && !document.isMiniaturized }
    }
    document.close()
    check("last document closed", 0, hidden: true)
    // Return to AppKit for the change to accessory and the status item relayout.
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
      guard let menus = host.menuHostStorage as? MacMenuHost,
        let status = menus.statusStorage as? MacStatusItems,
        let item = status.items[find("tray")], item.menu == nil, let button = item.button,
        let dialogs = host.dialogHostStorage as? MacDialogHost
      else { fatalError("missing status popover") }
      until("status button layout") {
        guard let owner = button.window, owner.isVisible, let screen = owner.screen else {
          return false
        }
        return owner.frame.minX > screen.frame.minX && owner.frame.maxX < screen.frame.maxX
          && owner.frame.maxY == screen.frame.maxY && !button.visibleRect.isEmpty
      }
      let id = find("panel")
      NSLog(
        "Checking status button enabled %d, app active %d", button.isEnabled ? 1 : 0,
        NSApp.isActive ? 1 : 0)
      button.performClick(nil)
      NSLog("Checking dialog opened %d", dialogs.openDialogIds.contains(id) ? 1 : 0)
      until("status popover") {
        guard let owner = host.views[id]?.window else { return false }
        return owner !== window && owner.isVisible
      }
      check("popover only", 0, hidden: true)
      precondition(dialogs.openDialogIds.contains(id) && !window.isVisible)
      precondition(FileManager.default.createFile(atPath: "checked", contents: nil))
      exit(EXIT_SUCCESS)
    }
  }
}
