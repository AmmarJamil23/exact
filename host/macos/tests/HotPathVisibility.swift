@MainActor
private func checkDisplayNoneOwnership() {
  let host = SessionView(frame: .zero)
  host.session = Unmanaged.passUnretained(host).toOpaque()
  var number: UInt64 = 0
  func update(_ state: UInt32) {
    host.snapshot?.authored = [
      1: ExactSceneAuthored(state: state), 2: ExactSceneAuthored(state: state),
    ]
    try! host.apply(
      makeRevision(&number, whole: number == 0, roots: [1, 2]) { _, add in
        add(1, .text, 0, 0, 0, 50, 20, [])
        add(2, .text, 0, 0, 20, 50, 20, [])
      })
  }
  update(0)
  let first = host.views[1]!
  let second = host.views[2]!
  second.isHidden = true
  update(macDisplayNoneMask)
  update(macDisplayNoneMask)
  precondition(first.isHidden && second.isHidden)
  update(0)
  precondition(!first.isHidden && second.isHidden)
}

@MainActor
private func checkRouteVisibility() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 240, height: 120))
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  host.snapshot!.shadows = [1, 2]
  var number: UInt64 = 0
  func update(_ order: [UInt32], display: UInt32? = nil, scale: Float? = nil) {
    let whole = number == 0
    let revision = makeRevision(&number, whole: whole, roots: [1, 2]) { rev, add in
      rev.entries = order.map { ExactSceneEntry(node: $0) }
      if let display {
        host.snapshot!.authored[1] = ExactSceneAuthored(state: display)
        rev.presented.append(1)
      }
      if let scale {
        rev.transforms = [ExactSceneTransform(node: 1, scale: scale)]
        rev.raising.append(1)
      }
      if whole {
        add(1, .box, 0, 0, 0, 240, 120, [])
        add(2, .box, 0, 0, 0, 240, 120, [])
      }
    }
    try! host.apply(revision)
  }
  func check(_ visible: UInt32?) {
    for id: UInt32 in [1, 2] {
      let view = host.views[id]!
      let mounted = appOuterShadowCarriers(host, id).filter { $0.superview === host }
      precondition(view.isHidden == (id != visible), "revision \(number), root \(id)")
      precondition(
        mounted.count == (id == visible ? 1 : 0), "shadow at revision \(number), root \(id)")
    }
  }
  update([2, 1], display: macDisplayNoneMask)
  check(nil)
  update([], display: 0)
  check(1)
  update([1, 2])
  check(2)
  update([], display: macDisplayNoneMask)
  check(2)
  update([2, 1])
  check(nil)
  update([], display: 0)
  check(1)
  update([], scale: 0)
  check(nil)
  update([], display: macDisplayNoneMask, scale: 1)
  check(nil)
  update([], display: 0)
  check(1)
}

@MainActor
private func checkLiveRecycleAndRetiredSubtreeLeaves() {
  let win = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 320, height: 240),
    styleMask: [.titled], backing: .buffered, defer: false)
  win.appearance = NSAppearance(named: .aqua)
  let host = SessionView(frame: NSRect(x: 0, y: 0, width: 320, height: 240))
  host.wantsLayer = true
  win.contentView = host
  win.orderBack(nil)
  var dummy = 1
  host.session = withUnsafeMutablePointer(to: &dummy) { UnsafeMutableRawPointer($0) }

  let rowPaint = ExactScenePaint(
    background_light: 0xFFFF_FFFF, background_dark: 0x1E29_3BFF,
    bottom: 1, bottom_light: 0xE2E8_F0FF, bottom_dark: 0x3341_55FF)
  let cardPaint = ExactScenePaint(
    background_light: 0xE0F2_FEFF, background_dark: 0x0C4A_6EFF,
    top: 1, right: 1, bottom: 1, left: 1,
    top_light: 0x7DD3_FCFF, right_light: 0x7DD3_FCFF, bottom_light: 0x7DD3_FCFF,
    left_light: 0x7DD3_FCFF,
    top_dark: 0x0284_C7FF, right_dark: 0x0284_C7FF, bottom_dark: 0x0284_C7FF,
    left_dark: 0x0284_C7FF,
    top_left_x: 6, top_left_y: 6, top_right_x: 6, top_right_y: 6,
    bottom_right_x: 6, bottom_right_y: 6, bottom_left_x: 6, bottom_left_y: 6)

  // 1. Live recycle preserves layers on identical paint and resets AX/state on change.
  let box = SceneBoxView(nodeId: 10, frame: NSRect(x: 0, y: 0, width: 120, height: 40))
  box.paint = rowPaint
  box.needsDisplay = true
  host.addSubview(box)
  let beforeSame = captureRGBA(box)
  let borderLayerBefore = box.layer?.sublayers?.first
  precondition(borderLayerBefore != nil)
  box.setAccessibilityIdentifier("old-row")
  box.isDisabled = true
  box.listensHover = true
  box.resetForLiveRecycle(newId: 11)
  precondition(box.nodeId == 11 && !box.isDisabled && !box.listensHover && box.axIdentifier.isEmpty)
  box.paint = rowPaint
  box.needsDisplay = true
  let afterSame = captureRGBA(box)
  precondition(beforeSame == afterSame, "live recycle changed pixels for identical paint")
  precondition(
    box.layer?.sublayers?.first === borderLayerBefore, "live recycle rebuilt unchanged border")
  box.resetForLiveRecycle(newId: 12)
  box.paint = cardPaint
  box.needsDisplay = true
  let afterChanged = captureRGBA(box)
  precondition(afterChanged != beforeSame, "live recycle failed to repaint changed paint")
  box.removeFromSuperview()

  let ctrl = SceneControlView(nodeId: 20, frame: NSRect(x: 0, y: 0, width: 80, height: 30))
  ctrl.paint = cardPaint
  host.addSubview(ctrl)
  _ = captureRGBA(ctrl)
  ctrl.onPress = { _ in }
  ctrl.setAccessibilitySelected(true)
  ctrl.resetForLiveRecycle(newId: 21)
  precondition(
    ctrl.nodeId == 21 && ctrl.onPress == nil && !ctrl.choiceSelected && ctrl.isPressable
      && ctrl.isFocusableNode)
  ctrl.removeFromSuperview()

  // 2. Closing a nested drawer pools clean descendant leaves and recursive cachedPlacement matches.
  var revNum: UInt64 = 0
  func mountDrawer(open: Bool, gen: UInt32, whole: Bool) {
    let base: UInt32 = 500 + gen * 20
    try! host.apply(
      makeRevision(&revNum, whole: whole, roots: [1]) { rev, add in
        add(1, .box, 0, 0, 0, 320, 240, open ? [2] : [])
        if open {
          // Multi-level layout-only wrapper chain (2 -> 3 -> 4) -> visible drawer 5 -> leaves.
          add(2, .box, 0, 10, 12, 300, 200, [3])
          add(3, .box, 0, 8, 6, 280, 180, [4])
          add(4, .box, 0, 4, 2, 260, 160, [base, base + 1, base + 2])
          rev.paints[4] = cardPaint
          add(base, .box, 0, 0, 0, 100, 24, [])
          rev.paints[base] = rowPaint
          add(base + 1, .text, 0, 0, 30, 100, 20, [])
          add(base + 2, .box, SceneFlag.focusable, 0, 60, 100, 24, [])
          rev.paints[base + 2] = rowPaint
        } else {
          let prevBase: UInt32 = 500 + (gen - 1) * 20
          for id in [2, 3, 4, prevBase, prevBase + 1, prevBase + 2] {
            rev.removals.append(ExactSceneRemoval(table: SceneTable.node.rawValue, key: UInt64(id)))
          }
        }
      })
  }
  mountDrawer(open: true, gen: 1, whole: true)
  // Verify multi-level layout-only wrapper placement parity: 10+8+4=22, 12+6+2=20.
  let drawerView = host.views[4]!
  precondition(drawerView.frame.origin == CGPoint(x: 22, y: 20), "recursive cachedPlacement drift")
  let leafBox = host.views[520]!
  let leafText = host.views[521]!
  let focusableLeaf = host.views[522]!
  mountDrawer(open: false, gen: 2, whole: false)
  precondition(!host.retiredViews.isEmpty, "clean nested drawer leaves must enter retiredViews")
  mountDrawer(open: true, gen: 2, whole: false)
  let reopenedBoxes = [host.views[4], host.views[540], host.views[542]]
  precondition(
    reopenedBoxes.contains { $0 === leafBox },
    "clean retired leaf box must be reused on drawer reopen")
  precondition(
    host.views[541] === leafText, "clean retired leaf text must be reused on drawer reopen")
  precondition(
    !reopenedBoxes.contains { $0 === focusableLeaf }, "focusable leaf must never be pooled")
}

MainActor.assumeIsolated {
  checkDisplayNoneOwnership()
  checkRouteVisibility()
  checkLiveRecycleAndRetiredSubtreeLeaves()
}
