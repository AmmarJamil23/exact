  override func showWindows() {
    record("showWindows", self)
    super.showWindows()
    record("showWindows returned", self)
  }

  override func close() {
    record("close", self)
    super.close()
    record("close returned", self)
  }

  override func removeWindowController(_ windowController: NSWindowController) {
    record("remove controller", self)
    super.removeWindowController(windowController)
    record("removed controller", self)
  }
}
