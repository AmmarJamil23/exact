@MainActor
private func checkInheritedStateThroughLayoutOnlyGroups() {
  let host = SessionView(frame: NSRect(x: 0, y: 0, width: 240, height: 100))
  var dummy = 1
  host.session = withUnsafeMutablePointer(to: &dummy) { UnsafeMutableRawPointer($0) }
  var revNum: UInt64 = 0
  try! host.apply(
    makeRevision(&revNum, whole: true, roots: [1]) { _, add in
      add(1, .box, 0, 0, 0, 240, 100, [2])
      add(2, .box, 0, 0, 0, 240, 100, [3])
      add(3, .scroll, SceneFlag.scrolls, 0, 0, 240, 100, [4, 5])
      add(4, .text, 0, 0, 0, 40, 20, [])
      add(5, .pressable, SceneFlag.pressable, 0, 30, 80, 30, [])
    })
  let scroller = host.views[3] as! SceneScrollView
  let label = host.views[4] as! SceneTextView
  let action = host.views[5] as! SceneBoxView
  precondition(host.views[2] == nil)
  for (blocked, reader) in [(true, false), (false, false), (true, true)] {
    if reader { label.addSubview(NSView()) }
    try! host.apply(
      makeRevision(&revNum, whole: false, roots: [1]) { _, add in
        add(1, .box, blocked ? SceneFlag.authoredInert : 0, 0, 0, 240, 100, [2])
      })
    precondition(
      scroller.isAccessibilityElement() != blocked && label.axHidden == blocked,
      "scroll or text visibility did not follow inertness")
    precondition(
      action.isDisabled == blocked && action.isAccessibilityEnabled() != blocked,
      "button enablement did not follow inertness")
    let placements = reader ? 1 : 0
    precondition(
      label.configurations == 1 + placements && host.lastApplyPlacementCount == placements,
      "inherited state caused \(host.lastApplyPlacementCount) placements")
  }
}

MainActor.assumeIsolated {
  checkInheritedStateThroughLayoutOnlyGroups()
}
