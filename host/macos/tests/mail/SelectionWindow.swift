extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("wrong session")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String? { find(name).flatMap { host.snapshot?.text($0) } }
    func until(_ label: String, _ ready: () -> Bool) {
      let limit = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > limit {
          fatalError(
            "waiting for \(label), result \(text("result") ?? "-"), selected \(text("selected") ?? "-")"
          )
        }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func press(_ id: String) { precondition(host.performAccessiblePress(find(id)!)) }
    until("mount") { find("draft") != nil }
    window.layoutIfNeeded()
    let field = host.views[find("line")!] as! SceneTextField
    let secure = host.views[find("secret")!] as! SceneSecureTextField
    let scroll = host.views[find("draft")!] as! SceneTextAreaScroll
    let area = scroll.textArea
    let reader = MacParagraph.reader(host.views[find("reader")!] as! SceneTextView)!
    let wave = NSRange(location: 1, length: 2)
    press("pick")
    until("field offsets and glyphs") {
      field.activeEditor?.selectedRange() == wave && text("result") == "backward"
        && text("selected") == "a🌊!"
    }
    press("mask")
    until("unfocused password") { secure.stringValue == "ax" }
    precondition(field.activeEditor?.selectedRange() == wave)
    precondition(window.makeFirstResponder(area))
    press("replace")
    until("replacement") {
      area.string == "aoéz" && area.editorUndo.canUndo && text("draft") == "aoéz"
    }
    precondition(area.selectedRange() == NSRange(location: 1, length: 1))
    area.undo(nil)
    until("undo") { area.string == "a🌊éz" && text("draft") == "a🌊éz" }
    area.setMarkedText("あ", selectedRange: NSRange(location: 1, length: 0), replacementRange: wave)
    let composing = area.string
    let marked = area.markedRange()
    guard let scene = host.snapshot, let id = find("draft"), let node = scene.node(id),
      area.hasMarkedText()
    else { fatalError("missing composition") }
    let revision = scene.header.revision
    host.applyMacHostCommands([
      (62, id), (63, node.generation), (64, UInt32(truncatingIfNeeded: revision)),
      (65, UInt32(revision >> 32)), (66, 0), (67, 1), (68, 120), (69, 4),
    ])
    precondition(area.hasMarkedText() && area.string == composing && area.markedRange() == marked)
    area.insertText("🌊", replacementRange: marked)
    precondition(area.string == "a🌊éz")
    reader.setSelectedRange(wave)
    until("read") { text("reading") == "🌊" }
    let caret = area.selectedRange()
    press("clear")
    until("clear") { reader.selectedRange().length == 0 && text("reading") == "" }
    precondition(area.selectedRange() == caret)
    press("toggle")
    until("removed") { find("draft") == nil }
    press("toggle")
    until("reused") { find("draft") != nil }
    let next = (host.views[find("draft")!] as! SceneTextAreaScroll).textArea
    precondition(next !== area && next.selectedRange().length == 0 && !next.editorUndo.canUndo)
  }
}
