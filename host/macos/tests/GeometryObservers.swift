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

final class Snapshot {
  struct Authority { let raw = 1 }
  let authority: Authority? = Authority()
  var header = Header()
  var site = ExactSceneSite()
  var mount: UInt32 = 1
  var present = true
  var hidden = false
  var scroll = true
  var worker = true
  var refusals = 0
  var afterDeferral: (() -> Void)?
  var extra: [ExactSceneSite] = []
  var failing: UInt32?
  var attempts: [UInt32] = []
  var error = ""
  var reported: [String] = []
  var events: [String] = []
  func node(_ id: UInt32) -> ExactSceneTarget? {
    if id == 2 && !present { return nil }
    return ExactSceneTarget(revision: header.revision, node: id, generation: id == 2 ? mount : 1)
  }
  func parent(_ id: UInt32) -> Int { id == 2 && scroll ? 1 : -1 }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    guard present && table == .site else { return nil }
    return (id == 2 ? site : extra.first { $0.node == id }) as? T
  }
  func hiddenByAuthor(_ id: UInt32) -> Bool { hidden }
}

@MainActor func geometryCanDefer(_ scene: Snapshot) -> Bool { scene.worker }

func exact_session_native(
  _ session: UnsafeMutableRawPointer, _ target: inout ExactSceneTarget, _ authority: Int,
  _ kind: UInt32, _ request: UInt64, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
  _ queued: inout Bool
) -> Bool {
  let snapshot = Unmanaged<Snapshot>.fromOpaque(session).takeUnretainedValue()
  precondition(target.generation == snapshot.mount && target.revision == snapshot.header.revision)
  snapshot.attempts.append(target.node)
  if snapshot.worker && target.node == snapshot.failing {
    snapshot.error = "CommitRefused"
    return false
  }
  if snapshot.refusals > 0 {
    snapshot.refusals -= 1
    if let action = snapshot.afterDeferral {
      snapshot.afterDeferral = nil
      DispatchQueue.main.async { action() }
    }
    return false
  }
  queued = true
  if target.node != snapshot.failing {
    let value = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    snapshot.events.append(kind == EXACT_GEOMETRY_RESIZE ? "size" : value)
  }
  return true
}

func exact_session_run_shown(_ session: UnsafeMutableRawPointer, _ ran: inout Bool) -> Bool {
  let scene = Unmanaged<Snapshot>.fromOpaque(session).takeUnretainedValue()
  guard !scene.worker else { return true }
  ran = true
  // Each successful run clears any unread refusal from the previous callback.
  scene.error = scene.attempts.last == scene.failing ? "CommitRefused" : ""
  return scene.error.isEmpty
}

class Flipped: NSView {
  override var isFlipped: Bool { true }
}

final class SessionView: SessionViewBase {
  override var isFlipped: Bool { true }
  var observers: MacGeometryObservers { geometryObservers }
  var markerY: CGFloat = 80
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(scene).toOpaque() }
  let scene = Snapshot()
  var snapshot: Snapshot? { scene }
  var views = [UInt32: NSView]()
  var retired = false
  let port = NSScrollView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
  let document = Flipped(frame: CGRect(x: 0, y: 0, width: 100, height: 800))
  var samples = 0
  var takes = 0
  func sessionError() -> String {
    defer { scene.error = "" }
    return scene.error
  }
  func presentRefusal(_ message: String) { scene.reported.append(message) }
  func take() {
    takes += 1
    if !scene.error.isEmpty { presentRefusal(sessionError()) }
  }
  func placement(_ id: UInt32, in snapshot: Snapshot) -> (NSView, CGRect, CGPoint) {
    samples += 1
    return (scene.scroll ? document : self, CGRect(x: 0, y: markerY, width: 80, height: 40), .zero)
  }
  func apply(_ publishSite: Bool = false, accepted: Bool = true) {
    scene.header.revision += 1
    let change = Revision(
      header: scene.header, sites: publishSite ? [scene.site] + scene.extra : [])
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

@MainActor func exerciseCapturedResize() {
  let host = SessionView(frame: .zero)
  let scene = host.scene
  scene.worker = false
  scene.site.intersect = 0
  scene.extra = [ExactSceneSite(node: 3, intersect: 0)]
  scene.failing = 2
  host.apply(true)
  host.expect(["size"])
  precondition(host.takes == 1 && scene.attempts == [2, 3] && scene.reported == ["CommitRefused"])
  // Other native events still report admission when the run refuses.
  precondition(postAppNativeEvent(host.session!, scene.node(2)!, 8, "", scene))
  precondition(host.sessionError() == "CommitRefused")
}

@MainActor func exerciseRefusal() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 150))
  let scene = host.scene
  scene.scroll = false
  scene.site.resize = 0
  scene.worker = false
  scene.failing = 2
  scene.extra = (3...7).map { ExactSceneSite(node: $0, resize: 0) }
  host.apply(true)
  host.expect(Array(repeating: "1,1.0", count: 5))
  precondition(scene.reported == ["CommitRefused"] && scene.attempts == Array(2...7))
  host.apply()
  host.expect([])
  precondition(scene.attempts.count == 6)
  precondition(host.takes == 2)
  scene.failing = nil
  host.setFrameSize(CGSize(width: 100, height: 70))
  host.expect(Array(repeating: "0,0.0", count: 6))
  scene.worker = true
  scene.failing = 2
  host.setFrameSize(CGSize(width: 100, height: 150))
  host.expect(Array(repeating: "1,1.0", count: 5))
  precondition(scene.reported == ["CommitRefused", "CommitRefused"])
  // A deferred crossing can disappear before the worker accepts another reading.
  scene.failing = nil
  scene.refusals = 1
  scene.afterDeferral = { host.setFrameSize(CGSize(width: 100, height: 150)) }
  let attempts = scene.attempts.count
  host.setFrameSize(CGSize(width: 100, height: 70))
  host.expect([])
  precondition(scene.attempts.count == attempts + 1)
}

@MainActor func exerciseBackpressure() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 100, height: 150))
  let scene = host.scene
  scene.scroll = false
  scene.site.resize = 0
  host.apply(true)
  host.expect(["1,1.0"])
  // A press fails between two refusals of the same crossing.
  scene.refusals = 2
  scene.afterDeferral = { scene.error = "worker input QueueFull" }
  let before = scene.attempts.count
  host.setFrameSize(CGSize(width: 100, height: 70))
  host.expect(["0,0.0"])
  precondition(scene.attempts.dropFirst(before).elementsEqual([2, 2, 2]))
  precondition(scene.reported == ["worker input QueueFull"])
  host.apply()
  host.expect([])
  precondition(scene.attempts.count == before + 3)
  scene.error = "Earlier failure"
  scene.failing = 2
  host.setFrameSize(CGSize(width: 100, height: 150))
  host.expect([])
  precondition(scene.reported == ["worker input QueueFull", "Earlier failure", "CommitRefused"])
  precondition(scene.attempts.count == before + 4)
}

MainActor.assumeIsolated {
  exerciseBackpressure()
  exerciseCapturedResize()
  exerciseRefusal()
  exerciseViewport()
  exercise()
}
