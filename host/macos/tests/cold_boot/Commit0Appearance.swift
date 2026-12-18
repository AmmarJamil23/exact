extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    startIfNeeded()
    guard let win = window, let host = sessionView else { fatalError("missing boot window") }
    let deadline = Date().addingTimeInterval(10)
    while host.snapshot == nil {
      precondition(Date() < deadline, "timed out waiting for commit 0")
      RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
    }
    let commit0Revision = host.snapshot!.header.revision
    let commit0Texts = host.snapshot!.all.compactMap { id -> String? in
      let t = host.snapshot!.text(id)
      return t.isEmpty ? nil : t
    }
    win.layoutIfNeeded()
    host.layoutSubtreeIfNeeded()
    host.displayIfNeeded()
    for view in host.views.values where view is SceneBoxView { view.updateLayer() }
    RunLoop.main.run(mode: .default, before: Date())
    let settledRevision = host.snapshot!.header.revision
    let args = ProcessInfo.processInfo.arguments
    let expectedDark: Bool
    if let i = args.firstIndex(of: "--exact-appearance"), i + 1 < args.count {
      expectedDark = args[i + 1].lowercased() == "dark"
    } else {
      expectedDark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }
    let expectedScheme = expectedDark ? "dark" : "light"
    precondition(
      commit0Texts.contains(expectedScheme),
      "commit 0 texts \(commit0Texts) missing \(expectedScheme)")
    precondition(
      settledRevision == commit0Revision,
      "redundant appearance revision after commit 0: \(commit0Revision) -> \(settledRevision)")
    precondition(
      host.isDarkAppearance == expectedDark,
      "host.isDarkAppearance \(host.isDarkAppearance) != \(expectedDark)")
    precondition(win.backgroundColor == .windowBackgroundColor, "non-adaptive window background")
    let rootId = host.testIds.first(where: { $0.value == "root" })!.key
    let rootView = host.views[rootId] as! SceneBoxView
    let darkBg = packedCGColor(0x0F17_2AFF)
    let lightBg = packedCGColor(0xF8FA_FCFF)
    precondition(
      rootView.layer?.backgroundColor == (expectedDark ? darkBg : lightBg),
      "commit 0 root bg \(String(describing: rootView.layer?.backgroundColor)) wrong for dark=\(expectedDark)"
    )
    // Runtime dark <-> light toggle still updates painted light-dark() colors cleanly.
    var reveal = MacReveal()
    host.applyMacHostCommand(1, expectedDark ? 1 : 2, &reveal)
    rootView.updateLayer()
    precondition(
      rootView.layer?.backgroundColor == (expectedDark ? lightBg : darkBg),
      "runtime toggled root bg wrong")
    host.applyMacHostCommand(1, expectedDark ? 2 : 1, &reveal)
    rootView.updateLayer()
    precondition(
      rootView.layer?.backgroundColor == (expectedDark ? darkBg : lightBg),
      "runtime restored root bg wrong")
    NSApp.terminate(nil)
  }
}
