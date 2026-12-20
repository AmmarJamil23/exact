// AppKit keeps a file's controller while the user hides the app, minimizes or switches tabs.
@MainActor func hasMacFileWindow() -> Bool {
  NSDocumentController.shared.documents.contains {
    $0 is ExactTextDocument && !$0.windowControllers.isEmpty
  }
}

extension ExactTextDocument {
  override func addWindowController(_ controller: NSWindowController) {
    super.addWindowController(controller)
    refreshMacDock()
  }

  override func removeWindowController(_ controller: NSWindowController) {
    super.removeWindowController(controller)
    refreshMacDock()
  }
}
