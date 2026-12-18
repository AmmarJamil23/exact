extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline { fatalError(label) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ key: String) {
      until("mount " + key) { view(key)?.window != nil && !host.routeSheets.transitioning }
      precondition(host.performAccessiblePress(find(key)!))
    }
    func resize(_ width: CGFloat, _ height: CGFloat = 700) {
      window.setContentSize(NSSize(width: width, height: height))
      window.layoutIfNeeded()
    }
    resize(1024)
    press("enter")
    press("inspect")
    func attached() -> Bool {
      guard let id = find("panel"), let panel = host.views[id], let detail = view("detail"),
        let entry = host.snapshot?.entries.first(where: { $0.node == id })
      else { return false }
      return entry.column == 3 && entry.modal_group == 0 && panel.window === window
        && host.routeSheets.front == nil && detail.window === window
        && detail.convert(detail.bounds, to: host).maxX
          <= panel.convert(panel.bounds, to: host).minX
        && !host.routeSheets.transitioning
    }
    until("expected an attached inspector beside detail", attached)
    let panel = view("panel")!
    let pane = panel.superview!
    let native = NSSplitViewItem(inspectorWithViewController: NSViewController())
    precondition(abs(pane.bounds.width - native.minimumThickness) < 1)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 13, left: 7, bottom: 17, right: 11)
    window.layoutIfNeeded()
    until("inspector used document edges") {
      let expected = pane.safeAreaLayoutGuide.frame
      return abs(panel.frame.minX - expected.minX) < 1 && abs(panel.frame.minY - expected.minY) < 1
        && abs(panel.bounds.width - expected.width) < 1
        && abs(panel.frame.maxY - pane.bounds.maxY) < 1
    }
    if checksChain {
      until("native chain disagreed with inspector safe area") {
        let values = [pane.safeAreaInsets.top, window.contentView!.safeAreaInsets.top]
        return host.snapshot?.text(find("reported")!)
          == values.map { String(Int($0.rounded())) }.joined(separator: ",")
      }
    }
    let choice = view("choose")!
    let point = choice.convert(
      CGPoint(x: choice.bounds.midX, y: choice.bounds.midY), to: host.superview)
    precondition(host.hitTest(point)?.isDescendant(of: choice) == true)
    press("choose")
    until("missing selection") { host.snapshot?.text(find("selection")!) == "Activities" }
    func checkSheet(_ page: NSView) {
      until("compact inspector did not move to a sheet") {
        guard let sheet = host.routeSheets.front else { return false }
        return sheet.sheetParent === window && page.window === sheet
          && !host.routeSheets.transitioning
      }
      until("sheet reused the old column width") {
        guard let sheet = host.routeSheets.front?.contentView else { return false }
        return abs(sheet.bounds.width - host.bounds.width) < 1
      }
    }
    func reader() -> SceneScrollView { view("reader") as! SceneScrollView }
    func move(_ offset: CGFloat) {
      let scroll = reader()
      let clip = scroll.contentView
      clip.scroll(to: CGPoint(x: 0, y: clip.scrollRange.minY + offset))
      scroll.reflectScrolledClipView(clip)
      precondition(abs(distance() - offset) < 1)
    }
    func distance() -> CGFloat {
      let clip = reader().contentView
      return clip.bounds.minY - clip.scrollRange.minY
    }
    func changeBottom(_ owner: NSView, depth: CGFloat, initial: CGFloat) {
      let list = reader()
      let clip = list.contentView
      let credit = padded ? min(depth, 20) : 0
      owner.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 0, bottom: depth, right: 0)
      owner.window!.layoutIfNeeded()
      until("incorrect inspector clearance at \(depth)") {
        let port = list.convert(list.bounds, to: owner)
        return abs(port.maxY - owner.bounds.maxY) < 1 && list.safeAreaInsets.bottom == depth
          && list.automaticallyAdjustsContentInsets == !padded
          && clip.contentInsets.bottom == depth - credit && list.scrollerInsets.bottom == credit
          && abs(clip.scrollRange.height - initial - depth) < 1
      }
    }
    func checkClearance(_ owner: NSView, at offset: CGFloat) {
      let list = reader()
      let clip = list.contentView
      let initial = clip.scrollRange.height
      move(offset)
      for depth: CGFloat in [34, 15, 0] {
        changeBottom(owner, depth: depth, initial: initial)
        guard abs(distance() - offset) < 1 else {
          fatalError("bottom inset \(depth) moved reader from \(offset) to \(distance())")
        }
        move(clip.scrollRange.height)
        let document = list.flippedDoc.convert(list.flippedDoc.bounds, to: owner)
        let end = owner.bounds.maxY - owner.safeAreaInsets.bottom + (padded ? min(depth, 20) : 0)
        guard abs(document.maxY - end) < 1 else {
          fatalError("document ended at \(document.maxY), expected \(end)")
        }
        move(offset)
      }
    }
    func compact() {
      resize(390, 430)
      checkSheet(panel)
      until("short sheet never settled") {
        reader().bounds.width > 300 && reader().contentView.scrollRange.height > 160
      }
    }
    func expand() {
      resize(1024)
      until("inspector did not return to the split", attached)
      until("expected a shorter range") {
        let range = reader().contentView.scrollRange
        return reader().bounds.width < 300 && range.height > 10 && range.height < 300
      }
    }
    compact()
    let list = reader()
    checkClearance(host.routeSheets.front!.contentView!, at: 69)
    resize(1024)
    until("whole list did not fit") { attached() && list.contentView.scrollRange.height == 0 }
    compact()
    until("lost position through a zero range") { abs(distance() - 69) < 1 }
    press("append")
    until("expected overflow in both presentations") { list.contentView.scrollRange.height > 350 }
    precondition(scriptAppScroll(host, find("reader")!, 320))
    expand()
    precondition(scriptAppScrollSettle(host, find("reader")!))
    let released = distance()
    compact()
    until("restored a position from a live scroll") { abs(distance() - released) < 1 }
    for offset in [0, 26, 320, list.contentView.scrollRange.height] {
      move(offset)
      expand()
      let expected = min(offset, list.contentView.scrollRange.height)
      precondition(abs(distance() - expected) < 1)
      if padded && offset == 320 {
        let owner = panel.superview!
        let initial = list.contentView.scrollRange.height
        for depth: CGFloat in [34, 15, 0, 34] {
          changeBottom(owner, depth: depth, initial: initial)
          until("last row left the safe area at \(depth)") {
            abs(distance() - (initial + depth)) < 1
          }
        }
      }
      compact()
      precondition(reader() === list)
      until("lost inspector position at \(offset)") { abs(distance() - offset) < 1 }
    }
    expand()
    checkClearance(panel.superview!, at: 7)
    compact()
    until("restored over a user scroll") { abs(distance() - 7) < 1 }
    move(320)
    expand()
    let limit = list.contentView.scrollRange.height
    press("append")
    until("missing new row") { list.contentView.scrollRange.height > limit + 30 }
    move(list.contentView.scrollRange.height)
    let end = distance()
    compact()
    until("restored across an append") { abs(distance() - end) < 1 }
    move(320)
    expand()
    precondition(view("panel") === panel && host.snapshot?.text(find("selection")!) == "Activities")
    let previous = panel.superview!
    resize(900)
    until("split failed to follow the resized column") {
      abs(previous.convert(previous.bounds, to: host).maxX - host.bounds.maxX) < 1
    }
    press("close-panel")
    until("detail lost on close") { view("panel") == nil && view("detail")?.window === window }
    press("inspect")
    until("could not reopen", attached)
    let reopened = view("panel")!
    resize(390, 430)
    checkSheet(reopened)
    until("another visit inherited the reader") {
      reader().contentView.scrollRange.height > 350 && abs(distance()) < 1
    }
    precondition(host.performNavigationBack())
    until("compact Back should leave the detail") {
      view("panel") == nil && host.routeSheets.front == nil && view("detail")?.window === window
    }
    resize(1024)
    until("detail did not expand") {
      guard let id = find("detail") else { return false }
      return host.snapshot?.entries.contains { $0.node == id && $0.column == 1 } == true
    }
    press("inspect")
    until("could not attach after compact Back", attached)
    precondition(host.performNavigationBack())
    until("Back did not close detail and its inspector") {
      view("detail") == nil && view("panel") == nil && view("home")?.window === window
    }
  }
}
