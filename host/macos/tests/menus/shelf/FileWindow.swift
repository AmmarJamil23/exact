extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    NSWindow.allowsAutomaticWindowTabbing = false
    Task {
      try! await visitShelf()
      NSApp.terminate(nil)
    }
    NSApp.run()
  }

  @MainActor private func visitShelf() async throws {
    var trace = ""
    func record(_ label: String) {
      let h = sessionView
      func view(_ name: String) -> String {
        guard let h, let i = h.testIds.first(where: { $0.value == name })?.key
        else { return "no node" }
        let item: NSView? = name == "status" ? macStatusButton(h, i) : h.views[i]
        guard let v = item else { return "no view" }
        let w = v.window
        return "bounds=\(v.bounds), hidden=\(v.isHiddenOrHasHiddenAncestor), window=\(w != nil), shown=\(w?.isVisible ?? false)"
      }
      let policy = NSApp.activationPolicy().rawValue
      let status = view("status")
      let tray = view("tray")
      let windows = NSApp.windows.filter { $0.isVisible }.map { "\(type(of: $0)) \($0.title)" }
      trace += "\(ProcessInfo.processInfo.systemUptime) \(label), policy=\(policy), front=\(NSApp.isActive), kept=\(keptWindow.active), primary=\(window?.isVisible ?? false), status{\(status)}, tray{\(tray)}, visible=\(windows)\n"
      try! trace.write(toFile: "report.json", atomically: true, encoding: .utf8)
    }
    let mode = ProcessInfo.processInfo.environment["SHELF_VISIT"] ?? "quick"
    record("begin " + mode)
    func until(_ step: String, _ ready: () -> Bool) async {
      record("wait " + step)
      defer { record("done " + step) }
      let end = ProcessInfo.processInfo.systemUptime + 5
      while !ready() {
        if ProcessInfo.processInfo.systemUptime > end {
          record("timed out " + step)
          fatalError(step)
        }
        try! await Task.sleep(nanoseconds: 10_000_000)
      }
    }
    await until("boot the status item") { sessionView?.firstFrameTime != nil && keptWindow.active }
    let primary = window!
    let host = sessionView!
    func parked(_ policy: NSApplication.ActivationPolicy) -> Bool {
      keptWindow.active && !primary.isVisible && NSApp.activationPolicy() == policy
    }
    func id(_ name: String) -> UInt32 { host.testIds.first { $0.value == name }!.key }
    func choose(_ name: String) async {
      if mode == "at-reading-speed" { try! await Task.sleep(nanoseconds: 750_000_000) }
      record("choose " + name)
      macStatusButton(host, id("status"))!.performClick(nil)
      await until("keep the status popover out of the Dock") {
        host.views[id("tray")]?.window?.isVisible == true && parked(.accessory)
      }
      if !host.performAccessiblePress(id(name)) { fatalError(name) }
    }
    precondition(parked(.accessory))
    func visitLibrary() async {
      await choose("open")
      await until("show the library in the Dock") {
        primary.isVisible && !keptWindow.active && NSApp.activationPolicy() == .regular
      }
      primary.performClose(nil)
      await until("park the library") { parked(.accessory) }
    }
    if mode != "file-first" { await visitLibrary() }

    await choose("settings")
    var settings: ExactWindow? {
      NSApp.windows.compactMap { $0 as? ExactWindow }.first {
        $0.isVisible && $0.sessionView?.testIds.values.contains("format") == true
      }
    }
    await until("show Settings on its own") { settings != nil && parked(.regular) }
    let docs = NSDocumentController.shared
    let url = URL(fileURLWithPath: "Train.txt")
    try Data("Last train".utf8).write(to: url)
    var file: NSWindow? { docs.document(for: url)?.windowControllers.first?.window }
    let panel = NSPanel(
      contentRect: primary.frame.insetBy(dx: 80, dy: 80),
      styleMask: [.titled, .utilityWindow], backing: .buffered, defer: false)
    panel.isFloatingPanel = true
    panel.hidesOnDeactivate = false
    panel.orderFront(nil)
    // First close Settings behind the file. Then open the file from the status-only state.
    for _ in 0..<2 {
      docs.openDocument(withContentsOf: url, display: true) { _, _, error in
        if let error { fatalError(error.localizedDescription) }
      }
      await until("show the file") { file?.isVisible == true && parked(.regular) }
      settings?.performClose(nil)
      await until("keep the last file in the Dock") { settings == nil && parked(.regular) }
      file!.miniaturize(nil)
      await until("count a minimized file") { file?.isMiniaturized == true && parked(.regular) }
      file!.performClose(nil)
      await until("leave only a panel") { panel.isVisible && file == nil && parked(.accessory) }
    }
    if mode == "file-first" { await visitLibrary() }
    record("finished")
    try Data().write(to: URL(fileURLWithPath: "closed-last-file"))
  }
}
