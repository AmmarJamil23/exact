"""Start the visible status-window exercise after NSApplication's real launch."""
from divider_fixture import once

EARLY = '''    precondition(NSApp.activationPolicy() == .accessory)
    if !ExactWindow.headless { NSApp.finishLaunching() }
'''
LAST = '''    window.performClose(nil)
    guard host.retired, applicationShouldTerminateAfterLastWindowClosed(NSApp)
    else { fatalError("kept an accessory with no way back") }
    sample("retired")
    precondition(FileManager.default.createFile(atPath: "last-close", contents: nil))'''
QUIT = '''    let check = { @MainActor [unowned self] in
      guard host.retired, self.applicationShouldTerminateAfterLastWindowClosed(NSApp)
      else { fatalError("kept an accessory with no way back") }
      sample("retired")
      precondition(FileManager.default.createFile(atPath: "last-close", contents: nil))
    }
    if !ExactWindow.headless { expectLastClose = check }
    window.performClose(nil)
    if ExactWindow.headless { check() }'''
LOOP = r'''            .replace("app.run()", "precondition(app.activationPolicy() == .accessory)\n        app.run()")
            .replace(
                "func applicationDidFinishLaunching(_ notification: Notification) {",
                r#"func applicationDidFinishLaunching(_ notification: Notification) {
    if !ExactWindow.headless {
      RunLoop.main.perform { MainActor.assumeIsolated { self.exerciseWindow() } }
    }"#,
            )
            .replace(
                "func applicationWillTerminate(_ notification: Notification) {",
                r#"private var expectLastClose: (@MainActor () -> Void)?
  func applicationWillTerminate(_ notification: Notification) {
    expectLastClose?()"#,
            )'''


def launch_test(swift, harness):
    swift = once(swift, EARLY, "")
    swift = once(swift, LAST, QUIT)
    harness = once(harness, '            .replace("app.run()", exercise)', LOOP)
    return swift, harness
