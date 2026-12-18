extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing worker window")
    }
    func require(_ ok: Bool, _ reason: String = "split", line: Int = #line) {
      if !ok { fatalError("\(reason) failed on line \(line)") }
    }
    func id(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func wait(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        guard Date() < deadline else { fatalError("waiting for \(label): \(host.sessionError())") }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func resize(_ width: CGFloat) {
      window.setContentSize(NSSize(width: width, height: 540))
      window.layoutIfNeeded()
    }
    resize(640)
    wait("compact home") { id("open") != nil && host.bounds.width < 800 }
    require(host.performAccessiblePress(id("open")!))
    wait("covered list") { id("rows") != nil }
    let node = id("rows")!
    let list = host.views[node] as! SceneScrollView
    let clip = list.contentView
    host.flushMacScrollReports()
    let snapshot = host.snapshot!
    let visits = snapshot.entries.map(\.visit)
    require(snapshot.entries.map(\.column) == [0, 0])
    require(snapshot.inert(node) && list.deferredWrite != nil)
    require(clip.scrollPosition.y == 0 && clip.scrollRange.height == 8640)
    require(id("row-0") == nil)
    guard let row = id("row-50").flatMap({ host.views[$0] }) else { fatalError("no row 50") }
    let frame = list.frame
    require(!row.convert(row.bounds, to: list.flippedDoc).intersects(clip.documentVisibleRect))
    let before = host.scrollReports.postedCount
    resize(1000)
    wait("uncovered list") { !host.snapshot!.inert(node) }
    host.flushMacScrollReports()
    let reports = host.scrollReports.postedCount - before
    require(snapshot.entries.map(\.visit) == visits && snapshot.entries.map(\.column) == [0, 1])
    require(host.views[node] === list && list.frame == frame && host.views[id("row-50")!] === row)
    require(
      clip.scrollPosition.y == 4500 && list.deferredWrite == nil && reports == 1,
      "activation at \(clip.scrollPosition.y), pending \(list.deferredWrite != nil), reports \(reports)"
    )
    require(row.convert(row.bounds, to: list.flippedDoc).intersects(clip.documentVisibleRect))
  }
}
