extension ScrollPositionWrites {
  @MainActor func apply(_ host: SessionView, _ revision: Revision) {
    for row in writes {
      guard let scroll = host.views[row.node] as? SceneScrollView,
        let generation = host.snapshot?.node(row.node)?.generation
      else { continue }
      let pending = scroll.deferredWrite.flatMap { $0.generation == generation ? $0.axes : nil }
      scroll.deferredWrite = (generation, row.axes | (pending ?? 0), Self.move)
      scroll.applyDeferredWrite(resuming: pending != nil)
      if macosHasRouter && scroll.deferredWrite != nil {
        let reports = host.scrollReports
        if reports.deferredPositions == nil { reports.deferredPositions = .weakObjects() }
        reports.deferredPositions?.add(scroll)
      }
    }
    // A split can uncover a retained list without placing it or changing its request.
    guard let pending = (host.scrollReportsStorage as? MacScrollReports)?.deferredPositions,
      pending.count > 0,
      !revision.entries.isEmpty
        || revision.removals.contains(where: { $0.table == SceneTable.entry.rawValue })
    else { return }
    for scroll in pending.allObjects { scroll.applyDeferredWrite() }
  }

  @MainActor private static func move(_ scroll: SceneScrollView, _ axes: UInt32) {
    guard let host = scroll.host,
      var row: ExactSceneScrollPosition = host.snapshot?.row(scroll.nodeId, .scrollposition)
    else { return }
    row.axes &= axes
    let clip = scroll.contentView
    let range = clip.scrollRange
    var next = row.target(from: clip.bounds.origin, in: range)
    if row.axes & 2 != 0 { next.y = scroll.authoredListTop(next.y, in: range) }
    guard next != clip.bounds.origin else { return }
    clip.scroll(to: next)
    scroll.reflectScrolledClipView(clip)
    host.scrollReports.needsFlushAfterDrain = true
  }
}
