// Log only state that AppKit already holds. Do not load a lazy window to inspect it.
@MainActor func record(_ step: String, _ subject: NSDocument? = nil) {
  let ordered = Set(NSApp.orderedWindows.map(\.windowNumber))
  let windows = Set(NSApp.windows.map(\.windowNumber))
  func state(_ controller: NSWindowController) -> [String: Any] {
    guard controller.isWindowLoaded, let w = controller.window else { return ["lazy": true] }
    return [
      "window": w.windowNumber, "onList": windows.contains(w.windowNumber),
      "ordered": ordered.contains(w.windowNumber), "visible": w.isVisible,
      "minimized": w.isMiniaturized, "tabCount": w.tabbedWindows?.count ?? 0,
      "key": w.isKeyWindow, "hasRestorer": w.restorationClass != nil,
    ]
  }
  func document(_ doc: NSDocument) -> [String: Any] {
    ["file": doc.fileURL?.lastPathComponent ?? "new", "windows": doc.windowControllers.map(state)]
  }
  let row: [String: Any] = [
    "step": step, "hidden": NSApp.isHidden, "policy": NSApp.activationPolicy().rawValue,
    "subject": subject.map(document) ?? [:],
    "docs": NSDocumentController.shared.documents.map(document),
  ]
  let bytes = try! JSONSerialization.data(withJSONObject: row, options: .sortedKeys)
  print(String(decoding: bytes, as: UTF8.self))
  fflush(stdout)
}

@MainActor func settle(_ condition: (() -> Bool)? = nil) async {
  let start = ProcessInfo.processInfo.systemUptime
  repeat {
    try? await Task.sleep(nanoseconds: 200_000_000)
  } while condition?() == false && ProcessInfo.processInfo.systemUptime < start + 4
}

@MainActor final class Visit: NSObject, NSApplicationDelegate {
  func applicationShouldOpenUntitledFile(_ sender: NSApplication) -> Bool { false }
  func applicationDidFinishLaunching(_ notification: Notification) {
    NSLog("Received applicationDidFinishLaunching")
    Task {
      do {
        try await visit()
        record("finished")
        exit(0)
      } catch {
        NSLog("Could not open the file: %@", error.localizedDescription)
        exit(1)
      }
    }
  }

  private func read(_ name: String, display: Bool = true) async throws -> ExactTextDocument {
    let url = URL(fileURLWithPath: ProcessInfo.processInfo.environment["FILE_WINDOW_VISIT"]!).appendingPathComponent(name + ".txt")
    let doc: ExactTextDocument = try await withCheckedThrowingContinuation { resume in
      NSDocumentController.shared.openDocument(withContentsOf: url, display: display) {
        document, wasOpen, error in
        if let error {
          resume.resume(throwing: error)
        } else if !wasOpen, let file = document as? ExactTextDocument {
          resume.resume(returning: file)
        } else {
          preconditionFailure("Expected a distinct native text document")
        }
      }
    }
    let bytes = try doc.data(ofType: "public.plain-text")
    precondition(doc.fileURL?.resolvingSymlinksInPath() == url.resolvingSymlinksInPath() && bytes == Data((name + "\n").utf8))
    record("open returned", doc)
    return doc
  }

  private func window(_ doc: NSDocument) -> NSWindow {
    precondition(doc.windowControllers.count == 1)
    return doc.windowControllers[0].window!
  }

  private func visit() async throws {
    for (name, stage) in [(NSWindow.willCloseNotification, "will close"),
                          (NSWindow.didMiniaturizeNotification, "did minimize"),
                          (NSWindow.didBecomeKeyNotification, "became key")] {
      _ = NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
        event in
        MainActor.assumeIsolated {
          let w = event.object as? NSWindow
          record(stage, w?.windowController?.document as? NSDocument)
        }
      }
    }
    NSWindow.allowsAutomaticWindowTabbing = false
    let panel = NSPanel(contentRect: NSRect(x: 50, y: 50, width: 200, height: 90),
                        styleMask: [.titled, .utilityWindow], backing: .buffered, defer: false)
    panel.orderFront(nil)
    record("only a panel")
    let unseen = try await read("Unseen", display: false)
    await settle()
    record("read without display", unseen)
    unseen.close()

    let solo = try await read("Solo")
    let w = window(solo)
    await settle { w.isVisible }
    record("first displayed file", solo)

    // Measure the minimized and hidden states with a Dock tile available.
    precondition(NSApp.setActivationPolicy(.regular))
    NSApp.activate(ignoringOtherApps: true)
    NSApp.hide(nil)
    await settle { NSApp.isHidden }
    record("after Hide App", solo)
    NSApp.unhide(nil)
    await settle { w.isVisible }
    w.miniaturize(nil)
    await settle { w.isMiniaturized }
    record("after minimize", solo)
    w.performClose(nil)
    await settle { NSDocumentController.shared.documents.isEmpty }
    record("closed minimized file", solo)
    precondition(NSDocumentController.shared.documents.isEmpty)

    let left = try await read("Left")
    let right = try await read("Right")
    let front = window(left), back = window(right)
    front.addTabbedWindow(back, ordered: .below)
    front.makeKeyAndOrderFront(nil)
    await settle { front.tabbedWindows?.count == 2 && front.isKeyWindow }
    record("two tabs")
    front.performClose(nil)
    await settle { NSDocumentController.shared.documents.count == 1 }
    record("closed the selected tab", left)
    precondition(NSDocumentController.shared.documents.count == 1)
    right.close()
    await settle { NSDocumentController.shared.documents.isEmpty }
    record("closed the last tab", right)

    let staged = try await read("Solo", display: false)
    if staged.windowControllers.isEmpty { staged.makeWindowControllers() }
    record("made a window without ordering it", staged)
    staged.windowControllers[0].showWindow(nil)
    await settle { self.window(staged).isVisible }
    record("ordered via the window controller", staged)
    staged.close()
    panel.orderOut(nil)
    await settle()
    record("all closed")
    precondition(NSDocumentController.shared.documents.isEmpty)
  }
}

MainActor.assumeIsolated {
  let app = NSApplication.shared, delegate = Visit()
  app.delegate = delegate
  NSLog("Ready to open files")
  withExtendedLifetime(delegate) { app.run() }
}
