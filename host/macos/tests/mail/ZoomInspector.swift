extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ ready: () -> Bool, _ error: @autoclosure () -> String) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline { fatalError(error()) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      until({ view(name)?.window != nil && !host.routeSheets.transitioning }, name)
      precondition(host.performAccessiblePress(find(name)!))
    }
    window.setContentSize(NSSize(width: 1440, height: 780))
    window.layoutIfNeeded()
    press("enter")
    press("inspect")
    until(
      {
        view("panel")?.window === window && view("panel")?.superview is AppRoutePane
          && !host.routeSheets.transitioning
      }, "missing column")
    let panel = view("panel")!
    let pane = panel.superview as! AppRoutePane
    let port = view("items") as! SceneScrollView
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 7, bottom: 17, right: 11)
    func verify(_ factor: CGFloat) {
      var observed = ""
      until(
        {
          let top = window.frame.height - window.contentLayoutRect.maxY
          let row = window.frame.height - port.flippedDoc.convert(CGPoint.zero, to: nil).y
          let clip = port.contentView.contentInsets
          let raw = find("reported").flatMap { host.snapshot?.text($0) } ?? ""
          let local = find("local").flatMap { host.snapshot?.node($0)?.height } ?? -1
          let native = [pane.safeAreaInsets.top, top].map {
            String(Int($0.rounded()))
          }.joined(separator: ",")
          let expected = top / factor + pane.additionalSafeAreaInsets.top
          let frame = pane.convert(pane.bounds, to: host)
          let split = pane.split?.frame ?? .zero
          observed =
            "zoom \(host.pageZoom.factor) bar \(top) row \(row) clip \(clip) local \(local) expected \(expected) raw \(raw) native \(native) panel \(panel.frame) pane \(frame) split \(split) host \(host.bounds)"
          return host.pageZoom.factor == factor && top > 0 && port.window === window
            && abs(row - expected * factor) < 1 && abs(CGFloat(local) - expected) < 1
            && port.automaticallyAdjustsContentInsets && abs(clip.top - expected) < 0.01
            && abs(pane.safeAreaInsets.top - expected) < 0.01
            && raw == native && abs(frame.maxX - host.bounds.maxX) < 1
            && clip.left == pane.additionalSafeAreaInsets.left
            && clip.right == pane.additionalSafeAreaInsets.right
            && clip.bottom == pane.additionalSafeAreaInsets.bottom
        }, observed)
    }
    verify(1)
    press("larger")
    verify(1.25)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 20, left: 3, bottom: 6, right: 8)
    verify(1.25)
    press("smaller")
    verify(0.5)
    press("reset")
    verify(1)
  }
}
