import AppKit
import Foundation

let macAccessory = false
let macosUsesOrigin = false
let macosHasMultiWindow = false
let macOpensStore = false
let readsWindowContent = false
let readsScreen = false
let readsNativeChain = false

private var bootEvents: [String] = []
private var schemeReports: [Bool] = []
private var commit0Dark: Bool?
private var openings = 0

private enum FirstLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    atexit { flushBootLog() }
    bootEvents.append("launch1.start")
    return { bootEvents.append("launch1.stop") }
  }
}

private enum SecondLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    bootEvents.append("launch2.start")
    if ProcessInfo.processInfo.arguments.contains("--fail-launch2") {
      throw CocoaError(.userCancelled)
    }
    return { bootEvents.append("launch2.stop") }
  }
}

let macLaunchParts: [ExactLaunchPart.Type] = [FirstLaunch.self, SecondLaunch.self]

struct ExactSafeAreaInsets: Equatable {
  let top, right, bottom, left: Float
}
struct ExactWindowRect {
  let x, y, width, height: Float
}
struct ExactWindowFrames {
  let session, content, display: ExactWindowRect
  let content_safe: ExactSafeAreaInsets
}
struct Revision {
  var header = Header()
  struct Header { var whole = 0 }
  var viewports: [Int] = []
  var removals: [Removal] = []
  struct Removal { var table = 0 }
}
enum SceneTable: Int { case viewportfit }
struct MacKeptWindow { var active: Bool { false } }
func loadBundledPlan(_ raw: NSData) -> NSData? { raw }
struct MacPageZoom {
  var factor: CGFloat { 1 }
  func insets(_ safe: NSEdgeInsets) -> NSEdgeInsets { safe }
}

final class ExactWindow: NSWindow {
  weak var sessionView: SessionView?
}

@MainActor func openingViewportCover(_ raw: UnsafeMutableRawPointer) -> Bool { false }
@MainActor func exact_session_viewport_cover(_ raw: UnsafeMutableRawPointer) -> Bool { false }
@MainActor func refreshNavigationInsets(_ view: SessionView) {}
@MainActor func installMacDocumentCommands() {}
@MainActor func addMacPlainPaste(to menu: NSMenu) {}
@MainActor func closeMacUpdates(_ app: ExactMacAppDelegate) {}
@MainActor func reviewMacQuit() -> NSApplication.TerminateReply { .terminateNow }
@MainActor func clearMacReopen(_ window: ExactWindow) {}
@MainActor func registerAppWindow(
  _ app: ExactMacAppDelegate, _ win: ExactWindow, sessionId: UInt64 = 1
) {}
@MainActor func installMacWorkspace(_ win: ExactWindow, _ view: SessionView) {}
@MainActor func closeAuxiliarySessions(_ app: ExactMacAppDelegate) {}
@MainActor func createMacExactApp(_ plan: Data) -> UnsafeMutableRawPointer? { nil }
@MainActor func destroyMacExactApp(_ app: UnsafeMutableRawPointer) {}
@MainActor func startMacCalls(_ view: SessionView, _ plan: Data) -> Bool { true }

@MainActor func macDeliveryRefused() {
  bootEvents.append("delivery.refused")
  flushBootLog()
}

@MainActor func loadMacLaunchPlan(_ app: ExactMacAppDelegate, embedded: Data) -> Data {
  bootEvents.append("plan.load")
  return embedded
}

@MainActor func reportWindowInsets(
  _ raw: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
  _ insets: ExactSafeAreaInsets, _ hasContent: Bool, _ content: ExactSafeAreaInsets,
  _ hasScreen: Bool, _ screen: ExactSafeAreaInsets, _ frames: UnsafePointer<ExactWindowFrames>?,
  _ hasScheme: Bool, _ dark: Bool
) -> Int32 {
  if hasScheme { schemeReports.append(dark) }
  return 1
}

private func flushBootLog() {
  let args = ProcessInfo.processInfo.arguments
  guard let i = args.firstIndex(of: "--boot-log"), i + 1 < args.count else { return }
  try? (bootEvents.joined(separator: "\n") + "\n").write(
    toFile: args[i + 1], atomically: true, encoding: .utf8)
}

private func resolvedLuminance(_ color: NSColor, under appearance: NSAppearance) -> CGFloat {
  var value: CGFloat = -1
  appearance.performAsCurrentDrawingAppearance {
    if let srgb = color.usingColorSpace(.sRGB) {
      value = (srgb.redComponent + srgb.greenComponent + srgb.blueComponent) / 3.0
    }
  }
  return value
}

final class SessionView: NSView {
  let viewport = AppViewport()
  var pageZoom = MacPageZoom()
  func updateWindowTextScale() {}
  var routeSheets: SessionView { self }
  func fitChanged() {}
  private var booted = false

  init(
    planData: Data, startURL: String, frame: NSRect, appHandle: UnsafeMutableRawPointer?,
    sessionId: UInt64, isPrimary: Bool, rooted: Bool
  ) {
    super.init(frame: frame)
    wantsLayer = true
  }

  required init?(coder: NSCoder) { fatalError() }

  private var raw: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }

  private var isDark: Bool {
    let ap = window?.appearance ?? appearance ?? effectiveAppearance
    return ap.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
  }

  func bootIfNeeded() {
    guard !booted else { return }
    booted = true
    viewport.start(self, raw)
    _ = viewport.resize(self, raw)
  }

  override func layout() {
    super.layout()
    if booted { _ = viewport.resize(self, raw) }
  }

  func finishBoot(_ session: UnsafeMutableRawPointer) {
    precondition(session == raw)
    openings += 1
    // Commit 0: verify scheme was already delivered before open.
    precondition(
      schemeReports.count == 1, "expected exactly 1 pre-open scheme report: \(schemeReports)")
    commit0Dark = schemeReports[0]
    let dark = isDark
    layer?.backgroundColor =
      NSColor(
        srgbRed: dark ? 0.06 : 0.97, green: dark ? 0.09 : 0.98, blue: dark ? 0.16 : 0.99, alpha: 1
      )
      .cgColor
    DispatchQueue.main.async { [weak self] in
      self?.verifyAndExit()
    }
  }

  private func verifyAndExit() {
    guard let win = window else { fatalError("missing window") }
    win.layoutIfNeeded()
    let args = ProcessInfo.processInfo.arguments
    let expectedDark: Bool
    if let i = args.firstIndex(of: "--exact-appearance"), i + 1 < args.count {
      expectedDark = args[i + 1].lowercased() == "dark"
    } else {
      expectedDark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }
    precondition(
      bootEvents == ["launch1.start", "launch2.start", "plan.load"],
      "unexpected startup order: \(bootEvents)")
    precondition(openings == 1, "expected 1 opening, got \(openings)")
    precondition(
      commit0Dark == expectedDark,
      "commit 0 scheme \(String(describing: commit0Dark)) != expected \(expectedDark)")
    precondition(
      schemeReports == [expectedDark],
      "unexpected redundant appearance reports: \(schemeReports)")
    precondition(isDark == expectedDark, "view isDark \(isDark) != expected \(expectedDark)")
    precondition(
      win.backgroundColor == .windowBackgroundColor,
      "window background must remain adaptive windowBackgroundColor")
    let lum = resolvedLuminance(win.backgroundColor, under: win.effectiveAppearance)
    precondition(
      expectedDark ? lum < 0.35 : lum > 0.75,
      "window background luminance \(lum) mismatched dark=\(expectedDark)")
    if args.contains("--verify-toggle") {
      let toggled = !expectedDark
      let next = NSAppearance(named: toggled ? .darkAqua : .aqua)
      win.appearance = next
      appearance = next
      precondition(isDark == toggled, "toggle to dark=\(toggled) failed")
      let toggledLum = resolvedLuminance(win.backgroundColor, under: win.effectiveAppearance)
      precondition(
        toggled ? toggledLum < 0.35 : toggledLum > 0.75,
        "toggled window background luminance \(toggledLum) mismatched dark=\(toggled)")
      let restored = NSAppearance(named: expectedDark ? .darkAqua : .aqua)
      win.appearance = restored
      appearance = restored
      precondition(isDark == expectedDark, "restore to dark=\(expectedDark) failed")
    }
    NSApp.terminate(nil)
  }

  func teardownForTermination() {
    viewport.stop()
  }
}
