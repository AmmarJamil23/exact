import XCTest

extension Observe {
  private struct Part: Codable, Equatable {
    var text: String
    var rect: [Double]
  }
  private struct Face: Codable, Equatable {
    var screen: [Double]
    var parts = [String: Part]()
    var beat: Int { Int(parts["elapsed"]?.text.dropFirst("Page ticks ".count) ?? "") ?? -1 }
    func shows(_ on: Bool) -> Bool { parts["page"]?.text == "Page switch " + (on ? "on" : "off") }
  }
  private struct Touch: Codable {
    var target: String
    var center: [Double]
    var sent, returned: Double
    var beatAfter: Int
  }
  private struct Reading: Codable {
    var name: String
    var first, last: Double
    var face: Face
    var tap: Touch?
  }
  private enum VisitError: Error {
    case missing(String)
    case moved
  }
  private func clockNow() -> Double { ProcessInfo.processInfo.systemUptime }

  private func visible(_ app: XCUIApplication, diagnose: Bool = false) throws -> Face? {
    let text: Set<String> = ["elapsed", "page", "A", "B"]
    let buttons: Set<String> = ["flip", "resetA", "resetB"]
    let signs: Set<String> = ["Clock A", "Clock B", "On", "Off"]
    func rect(_ r: CGRect) -> [Double] { [r.midX, r.midY, r.width, r.height].map { Double($0) } }
    let root = try app.snapshot()
    var face = Face(screen: rect(root.frame))
    var clear = app.state == .runningForeground
    func read(_ item: XCUIElementSnapshot) {
      var key: String?
      let name = item.identifier
      let kind = item.elementType
      if kind == .staticText && text.contains(name) { key = name }
      if kind == .staticText && signs.contains(item.label) { key = item.label }
      if kind == .button && buttons.contains(name) && item.isEnabled { key = name }
      if kind == .sheet || kind == .alert { clear = false }
      if let key {
        if face.parts[key] != nil || item.frame.isEmpty || !root.frame.contains(item.frame) {
          clear = false
        }
        face.parts[key] = Part(text: item.label, rect: rect(item.frame))
      }
      for child in item.children { read(child) }
    }
    read(root)
    let all = text.union(buttons).union(signs)
    if diagnose {
      print("PRESS STOP " + String(decoding: try JSONEncoder().encode(face), as: UTF8.self))
    }
    return clear && Set(face.parts.keys) == all && face.beat >= 0 ? face : nil
  }

  // Read the whole screen in one snapshot on each side of the photograph.
  private func read(
    _ app: XCUIApplication, _ name: String, on: Bool, beat: Int = 0, tap: Touch? = nil
  ) throws -> Face {
    let end = clockNow() + 25
    repeat {
      let first = clockNow()
      if let face = try visible(app), face.shows(on), face.beat >= beat {
        let photo = XCTAttachment(screenshot: app.screenshot())
        if try visible(app) == face {
          let row = Reading(name: name, first: first, last: clockNow(), face: face, tap: tap)
          photo.name = "Press-" + name
          photo.lifetime = .keepAlways
          add(photo)
          print("PRESS FRAME " + String(decoding: try JSONEncoder().encode(row), as: UTF8.self))
          return face
        }
      }
      Thread.sleep(forTimeInterval: 0.12)
    } while clockNow() < end
    throw VisitError.missing(name)
  }

  private func touch(_ app: XCUIApplication, _ target: String, from face: Face) throws -> Touch {
    guard let part = face.parts[target], try visible(app)?.parts[target] == part
    else { throw VisitError.moved }
    let start = clockNow()
    let x = part.rect[0]
    let y = part.rect[1]
    let frame = app.frame
    app.coordinate(withNormalizedOffset: .zero).withOffset(
      CGVector(dx: x - frame.minX, dy: y - frame.minY)
    ).tap()
    let end = clockNow()
    repeat {
      if let current = try visible(app) {
        return Touch(
          target: target, center: [x, y], sent: start, returned: end, beatAfter: current.beat)
      }
      Thread.sleep(forTimeInterval: 0.12)
    } while clockNow() < end + 5
    throw VisitError.missing(target)
  }

  // The shared tap driver passes the name of the column to exercise.
  func pressColumn(_ app: XCUIApplication, _ rest: String) throws -> Bool {
    guard rest == "clocks" else { return false }
    let os = ProcessInfo.processInfo
    let v = os.operatingSystemVersion
    let system = [
      "phone": os.environment["SIMULATOR_UDID"] ?? "",
      "version": "\(v.majorVersion).\(v.minorVersion).\(v.patchVersion)",
      "system": os.operatingSystemVersionString,
    ]
    print("PRESS OS " + String(decoding: try JSONEncoder().encode(system), as: UTF8.self))
    do {
      let initial = try read(app, "off", on: false)
      let off = try read(app, "off-later", on: false, beat: initial.beat + 3)
      let flip = try touch(app, "flip", from: off)
      let start = try read(app, "on", on: true, beat: flip.beatAfter + 1, tap: flip)
      let on = try read(app, "on-later", on: true, beat: start.beat + 6)
      let b = try touch(app, "resetB", from: on)
      let reset = try read(app, "reset-b", on: true, beat: b.beatAfter + 1, tap: b)
      let again = try read(app, "after-b", on: true, beat: reset.beat + 3)
      let a = try touch(app, "resetA", from: again)
      let got = try read(app, "reset-a", on: true, beat: a.beatAfter + 1, tap: a)
      let turnOff = try touch(app, "flip", from: got)
      let end = try read(app, "off-again", on: false, beat: turnOff.beatAfter + 1, tap: turnOff)
      _ = try read(app, "off-at-end", on: false, beat: end.beat + 3)
      return true
    } catch {
      print(
        "PRESS STOP "
          + String(
            decoding: try JSONEncoder().encode(["error": String(describing: error)]),
            as: UTF8.self))
      _ = try? visible(app, diagnose: true)
      if app.state == .runningForeground {
        let image = XCTAttachment(screenshot: app.screenshot())
        image.name = "Press-stopped"
        image.lifetime = .keepAlways
        add(image)
        print("PRESS PHOTO stopped")
      }
      return false
    }
  }
}
