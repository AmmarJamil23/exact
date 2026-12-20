@MainActor private let followsOpenWindows =
  macAccessory && Bundle.main.object(forInfoDictionaryKey: "ExactDockWhenOpen") as? Bool == true

@MainActor func refreshMacDock() {
  guard followsOpenWindows, !ExactWindow.headless, let app = NSApp.delegate as? ExactMacAppDelegate
  else { return }
  let sessions = registeredMacWindowCount(app) ?? (app.window == nil ? 0 : 1)
  let open = sessions > (app.keptWindow.active ? 1 : 0) || hasMacFileWindow()
  let policy: NSApplication.ActivationPolicy = open ? .regular : .accessory
  if NSApp.activationPolicy() != policy && !NSApp.setActivationPolicy(policy) {
    NSLog("AppKit refused the Dock policy change")
  }
}
