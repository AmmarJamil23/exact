import AppKit
import Foundation

// NSData keeps a stable address for the lifetime of the bundle. A Data
// buffer borrowed through withUnsafeBytes alone ends with the closure.
private let bundledPlan: NSData? = {
  guard let planURL = Bundle.main.url(forResource: "plan", withExtension: "bin") else { return nil }
  guard let raw = try? NSData(contentsOf: planURL, options: .mappedIfSafe) else { return nil }
  return loadBundledPlan(raw)
}()

@_cdecl("exact_mac_bundled_plan")
public func exactMacBundledPlan(_ count: UnsafeMutablePointer<Int>) -> UnsafeRawPointer? {
  count.pointee = bundledPlan?.length ?? 0
  return bundledPlan?.bytes
}

let macLaunchAppearance: NSAppearance? = {
  let args = ProcessInfo.processInfo.arguments
  guard let i = args.firstIndex(of: "--exact-appearance"), i + 1 < args.count else { return nil }
  switch args[i + 1].lowercased() {
  case "dark": return NSAppearance(named: .darkAqua)
  case "light": return NSAppearance(named: .aqua)
  default: return nil
  }
}()

extension ExactWindow {
  struct Dimensions {
    let opening: NSRect
    let minimum: NSSize

    init(_ entry: [String: Any]) {
      opening = NSRect(
        x: 0, y: 0, width: entry["width"] as? Double ?? 900,
        height: entry["height"] as? Double ?? 640)
      minimum = NSSize(
        width: entry["minWidth"] as? Double ?? 320, height: entry["minHeight"] as? Double ?? 240)
    }
  }
  static let headless = ProcessInfo.processInfo.arguments.contains("--exact-background")
  static let options =
    Bundle.main.object(forInfoDictionaryKey: "ExactWindow") as? [String: Any] ?? [:]
  static let primary = Dimensions(options)

  convenience init(title: String, opening: NSRect, minimum: NSSize?, canMinimize: Bool = true) {
    var style: StyleMask = [.titled, .closable, .resizable]
    if canMinimize { style.insert(.miniaturizable) }
    self.init(contentRect: opening, styleMask: style, backing: .buffered, defer: Self.headless)
    self.title = title
    backgroundColor = .windowBackgroundColor
    if let minimum { contentMinSize = minimum }
    if let macLaunchAppearance { appearance = macLaunchAppearance }
    // Automatic restoration can stall scrolling on the window server.
    // ARC owns the window and the session builds its key-view loop on demand.
    (isRestorable, isReleasedWhenClosed, autorecalculatesKeyViewLoop) = (false, false, false)
    center()
  }
}

@main
final class ExactMacAppDelegate: NSObject, NSApplicationDelegate {
  private var window: ExactWindow?
  private var sessionView: SessionView?
  private(set) var started = false
  private var launchParts = MacLaunchParts()
  var retiringSessions: [ObjectIdentifier: SessionView] = [:]
  private var sigtermSource: DispatchSourceSignal?
  var windowRegistryStorage: AnyObject?
  var keptWindow = MacKeptWindow()
  var appHandle: UnsafeMutableRawPointer?
  var planData: Data = Data()
  var mainMenuControllerStorage: AnyObject?

  @MainActor static func main() {
    let app = NSApplication.shared
    let delegate = ExactMacAppDelegate()
    app.delegate = delegate
    app.setActivationPolicy(ExactWindow.headless || macAccessory ? .accessory : .regular)
    withExtendedLifetime(delegate) {
      if ExactWindow.headless {
        // Offscreen sessions use timers and the main queue. AppKit's event
        // loop can wait on the login session's text services before either.
        autoreleasepool { delegate.startIfNeeded() }
        RunLoop.main.run()
      } else {
        app.run()
      }
    }
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    startIfNeeded()
  }

  @MainActor func startIfNeeded(at incoming: String? = nil) {
    guard !started else { return }
    started = true
    installSigtermHandler()
    guard launchParts.start() else {
      macDeliveryRefused()
      exit(EXIT_FAILURE)
    }
    if !macAccessory {
      installStandardMenuBar()
      installMacDocumentCommands()
    }
    if !macosUsesOrigin {
      guard let bundledPlan else {
        launchParts.stop()
        fputs("exact-macos: cannot read Resources/plan.bin. Rebuild the app.\n", stderr)
        exit(EXIT_FAILURE)
      }
      planData = loadMacLaunchPlan(self, embedded: Data(referencing: bundledPlan))
    }
    if macosHasMultiWindow && !macosUsesOrigin {
      guard let handle = createMacExactApp(planData) else {
        NSLog("Could not create the shared window application")
        NSApp.terminate(nil)
        return
      }
      self.appHandle = handle
    }
    let info = Bundle.main.infoDictionary ?? [:]
    let title =
      (info["CFBundleDisplayName"] as? String) ?? (info["CFBundleName"] as? String) ?? "Exact"
    let startURL = incoming ?? macLaunchLocation(self, (info["ExactStartURL"] as? String) ?? "/")
    let size = ExactWindow.primary
    func makeView() -> SessionView {
      SessionView(
        planData: planData, startURL: startURL, frame: size.opening,
        appHandle: appHandle, sessionId: 1, isPrimary: true, rooted: true)
    }
    // The store can open while AppKit builds the window. The engine needs
    // the attached view's backing scale and safe area before it can open.
    let earlyView = macOpensStore ? makeView() : nil
    if let earlyView, !startMacCalls(earlyView, planData) {
      NSApp.terminate(nil)
      return
    }
    let win = ExactWindow(title: title, opening: size.opening, minimum: size.minimum)
    let view = earlyView ?? makeView()
    view.autoresizingMask = [.width, .height]
    if let explicitAppearance = win.appearance {
      view.appearance = explicitAppearance
    }
    (win.contentView, win.sessionView, win.initialFirstResponder) = (view, view, view)
    (self.window, self.sessionView) = (win, view)
    registerAppWindow(self, win, sessionId: 1)
    installMacWorkspace(win, view)

    view.bootIfNeeded()
    if !macosHasMultiWindow { planData = Data() }
    if ExactWindow.headless || macAccessory || keptWindow.active {
      // Ordering even a background window can clamp its size to the screen.
      win.layoutIfNeeded()
    } else {
      win.makeKeyAndOrderFront(nil)
      NSApp.activate(ignoringOtherApps: true)
    }
  }

  @MainActor var sessionWindowCount: Int {
    registeredMacWindowCount(self) ?? (window == nil ? 0 : 1)
  }

  func releasePrimaryWindow(_ closed: NSWindow) {
    guard window === closed else { return }
    sessionView = nil
    window = nil
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    !keptWindow.active
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let review = reviewMacQuit()
    guard review == .terminateNow else { return review }
    for sheet in window?.sheets ?? [] { window?.endSheet(sheet) }
    return .terminateNow
  }

  func applicationWillTerminate(_ notification: Notification) {
    // `NSApp.terminate(nil)` exits without running `SessionView.deinit`; stop background hosts
    // and unlink `--exact-control-socket` explicitly here (`Wave 5d Bug #2`).
    sessionView?.teardownForTermination()
    closeAuxiliarySessions(self)
    // A closing window can leave the registry before its queued teardown runs.
    while let (_, view) = retiringSessions.popFirst() { view.teardownForTermination() }
    closeMacUpdates(self)
    if let app = appHandle {
      destroyMacExactApp(app)
      appHandle = nil
    }
    launchParts.stop()
  }

  /// Intercept `SIGTERM` cleanly via `DispatchSource` so teardown finishes instead of leaving
  /// half-closed sessions or sockets (`Exact2 Trap 34`).
  private func installSigtermHandler() {
    signal(SIGTERM, SIG_IGN)
    let src = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
    src.setEventHandler { NSApp.terminate(nil) }
    src.resume()
    sigtermSource = src
  }

  @MainActor private func installStandardMenuBar() {
    let mainMenu = NSMenu()
    func add(_ menu: NSMenu, _ entries: [(String, Selector, String)]) {
      for (t, a, k) in entries { menu.addItem(withTitle: t, action: a, keyEquivalent: k) }
      let item = NSMenuItem()
      item.submenu = menu
      mainMenu.addItem(item)
    }
    add(
      NSMenu(),
      [("Quit \(ProcessInfo.processInfo.processName)", #selector(NSApplication.terminate(_:)), "q")]
    )
    let editMenu = NSMenu(title: "Edit")
    for (t, a, k) in [("Undo", Selector(("undo:")), "z"), ("Redo", Selector(("redo:")), "Z")] {
      editMenu.addItem(withTitle: t, action: a, keyEquivalent: k)
    }
    editMenu.addItem(.separator())
    for (t, a, k) in [
      ("Cut", #selector(NSText.cut(_:)), "x"), ("Copy", #selector(NSText.copy(_:)), "c"),
      ("Paste", #selector(NSText.paste(_:)), "v"),
    ] { editMenu.addItem(withTitle: t, action: a, keyEquivalent: k) }
    addMacPlainPaste(to: editMenu)
    add(editMenu, [("Select All", #selector(NSText.selectAll(_:)), "a")])
    let windowMenu = NSMenu(title: "Window")
    add(
      windowMenu,
      [
        ("Close", #selector(NSWindow.performClose(_:)), "w"),
        ("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
      ])
    (NSApp.mainMenu, NSApp.windowsMenu) = (mainMenu, windowMenu)
  }
}

@MainActor func showMacWindow(_ window: ExactWindow, activate: Bool = true) {
  clearMacReopen(window)
  guard !ExactWindow.headless else { return }
  if window.isMiniaturized { window.deminiaturize(nil) }
  window.makeKeyAndOrderFront(nil)
  guard activate else { return }
  if #available(macOS 14, *) { NSApp.activate() } else { NSApp.activate(ignoringOtherApps: true) }
}

@inline(__always) private func macLaunchLocation<T: NSObject>(_ app: T, _ raw: String) -> String {
  raw
}

extension ExactMacAppDelegate {
  func replacePrimarySession(_ view: SessionView) { sessionView = view }
}
