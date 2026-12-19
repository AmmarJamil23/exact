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

MainActor.assumeIsolated {
  checkDisplayNoneOwnership()
  checkRouteVisibility()
}
