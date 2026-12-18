let EXACT_GEOMETRY_RESIZE: UInt32 = 40
let EXACT_GEOMETRY_INTERSECT: UInt32 = 41

struct ExactSceneTarget {
  let revision: UInt64
  let node, generation: UInt32
}
struct Header {
  var session: UInt64 = 1
  var generation: UInt32 = 1
  var revision: UInt64 = 0
}
struct ExactSceneSite {
  var node: UInt32 = 2
  var resize: UInt32 = 1
  var intersect: UInt32 = 1
  var observer_root: UInt32 = 0
  var margin_percent: UInt32 = 0
  var margin: (Float, Float, Float, Float) = (0, 0, 0, 0)
  var content_width: Float = 80
  var content_height: Float = 40
}
struct ExactSceneClipRect {
  let x, y, width, height: Float
}
enum SceneTable: UInt32 { case node, site, cliprect }
struct Revision {
  let header: Header
  let sites: [ExactSceneSite]
  var removals: [(table: UInt32, key: UInt64)] = []
}

@MainActor final class Snapshot {
  var header = Header()
  var site = ExactSceneSite()
  var mount: UInt32 = 1
  var present = true
  var hidden = false
  var scroll = true
  var refusals = 0
  var events: [String] = []
  func node(_ id: UInt32) -> ExactSceneTarget? {
    if id == 2 && !present { return nil }
    return ExactSceneTarget(revision: header.revision, node: id, generation: id == 2 ? mount : 1)
  }
  func parent(_ id: UInt32) -> Int { id == 2 && scroll ? 1 : -1 }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    id == 2 && present && table == .site ? site as? T : nil
  }
  func hiddenByAuthor(_ id: UInt32) -> Bool { hidden }
}

@MainActor func postAppNativeEvent(
  _ session: Int, _ target: ExactSceneTarget, _ kind: UInt32, _ value: String, _ snapshot: Snapshot
) -> Bool {
  precondition(target.generation == snapshot.mount && target.revision == snapshot.header.revision)
  if snapshot.refusals > 0 {
    snapshot.refusals -= 1
    return false
  }
  snapshot.events.append(kind == EXACT_GEOMETRY_RESIZE ? "size" : value)
  return true
}

class Flipped: NSView {
  override var isFlipped: Bool { true }
}

final class SessionView: SessionViewBase {
  override var isFlipped: Bool { true }
  var observers: MacGeometryObservers { geometryObservers }
  var markerY: CGFloat = 80
  let session: Int? = 1
  let scene = Snapshot()
  var snapshot: Snapshot? { scene }
  var views = [UInt32: NSView]()
  var retired = false
  let port = NSScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
  let document = Flipped(frame: CGRect(x: 0, y: 0, width: 100, height: 800))
  var samples = 0
  var takes = 0
  func take() { takes += 1 }
  func placement(_ id: UInt32, in snapshot: Snapshot) -> (NSView, CGRect, CGPoint) {
    samples += 1
    return (scene.scroll ? document : self, CGRect(x: 0, y: markerY, width: 80, height: 40), .zero)
  }
  func apply(_ publishSite: Bool = false, accepted: Bool = true) {
    scene.header.revision += 1
    let change = Revision(header: scene.header, sites: publishSite ? [scene.site] : [])
    observers.applied(self, change, accepted)
  }
  func move(_ offset: CGFloat) {
    port.contentView.scroll(to: CGPoint(x: 0, y: offset))
    observers.moved(self, 1)
  }
  func expect(_ expected: [String], line: UInt = #line) {
    let deadline = Date().addingTimeInterval(2)
    while observers.scheduled && Date() < deadline {
      RunLoop.main.run(mode: .default, before: deadline)
    }
    precondition(
      !observers.scheduled && scene.events == expected, "line \(line) got \(scene.events)")
    scene.events.removeAll()
  }
}

@MainActor func exercise() {
  _ = NSApplication.shared
  let a = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
  let b = SessionView(frame: a.frame)
  for host in [a, b] {
    host.addSubview(host.port)
    host.port.documentView = host.document
    host.views[1] = host.port
    host.move(0)
    host.apply(true)
  }
  a.expect(["size", "1,0.5"])
  b.expect(["size", "1,0.5"])
  precondition(a.takes == 1 && b.takes == 1)
  a.apply(true)
  a.expect([])
  let samples = a.samples
  a.observers.moved(a, 9)
  precondition(!a.observers.scheduled && a.samples == samples)
  a.move(30)
  a.expect([])
  a.move(121)
  a.expect(["0,0.0"])
  a.move(180)
  a.expect([])
  a.move(120)
  a.expect(["1,0.0"])
  a.scene.hidden = true
  a.apply()
  a.expect([])
  a.document.isHidden = true
  a.apply()
  a.expect(["0,0.0"])
  a.scene.hidden = false
  a.document.isHidden = false
  a.scene.mount += 1
  a.apply()
  a.expect(["size", "1,0.0"])
  a.move(160)
  a.scene.mount += 1
  a.expect([])
  a.apply()
  a.expect(["size", "0,0.0"])
  a.move(20)
  a.scene.present = false
  a.apply()
  a.expect([])
  a.move(140)
  precondition(!a.observers.scheduled)
  a.scene.present = true
  a.scene.site.margin.0 = 25
  a.apply(true)
  a.expect(["size", "1,0.125"])
  // A refused post keeps the old reading, so a later pass repeats it.
  a.scene.refusals = 2
  a.scene.site.content_width = 70
  a.apply(true)
  a.expect(["size"])
  a.scene.refusals = 1
  a.move(160)
  a.expect(["0,0.0"])
  a.move(140)
  a.expect(["1,0.125"])
  a.scene.site.content_width = 60
  a.apply(true, accepted: false)
  a.expect([])
  a.apply(true)
  a.expect(["size"])
  b.expect([])
  b.scene.scroll = false
  b.setFrameSize(CGSize(width: 90, height: 60))
  b.scene.site.content_width = 70
  b.apply(true)
  b.expect(["size", "0,0.0"])
  b.setFrameSize(CGSize(width: 90, height: 130))
  b.expect(["1,1.0"])
  b.scene.site.content_height = 60
  b.apply(true)
  b.retired = true
  b.expect([])
}

@MainActor func exerciseViewport() {
  _ = NSApplication.shared
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 350))
  host.scene.scroll = false
  host.markerY = 400
  host.apply(true)
  host.expect(["size", "0,0.0"])
  host.setFrameSize(CGSize(width: 100, height: 450))
  host.expect(["1,1.0"])
  host.setFrameSize(CGSize(width: 100, height: 460))
  host.expect([])
  host.frame.size = CGSize(width: 100, height: 350)
  host.expect(["0,0.0"])
  precondition(host.scene.header.revision == 1)
}
MainActor.assumeIsolated {
  exerciseViewport()
  exercise()
}
