import XCTest

extension Observe {
  private struct Frame: Encodable {
    var name: String
    var receipt = ""
    var screen: [Double]
    var buttons: [String: [Double]] = [:]
    var labels: [String: String] = [:]
    var point: [Double] = []
  }

  private static func rect(_ r: CGRect) -> [Double] {
    [r.minX, r.minY, r.width, r.height].map { Double($0) }
  }

  private static func frame(_ app: XCUIApplication, _ name: String) throws -> Frame? {
    let root = try app.snapshot()
    var f = Frame(name: name, screen: rect(root.frame))
    let ids: Set<String> = ["save", "back", "favorite", "add", "mixed"]
    var ok = true
    func read(_ item: XCUIElementSnapshot) {
      let id = item.identifier
      if id == "receipt" && item.elementType == .staticText {
        if !f.receipt.isEmpty { ok = false }
        f.receipt = item.label
      }
      if ids.contains(id) && item.elementType == .button {
        if f.buttons[id] != nil || item.frame.isEmpty { ok = false }
        f.buttons[id] = rect(item.frame)
        f.labels[id] = item.label
      }
      for child in item.children { read(child) }
    }
    read(root)
    return ok && f.buttons.count == ids.count && !f.receipt.isEmpty ? f : nil
  }

  private func capture(_ app: XCUIApplication, _ f: Frame) throws -> Bool {
    guard app.state == .runningForeground, app.alerts.count == 0, app.sheets.count == 0
    else { return false }
    let a = XCTAttachment(screenshot: app.screenshot())
    a.name = "Press-" + f.name
    a.lifetime = .keepAlways
    add(a)
    print("PRESS FRAME " + String(decoding: try JSONEncoder().encode(f), as: UTF8.self))
    return true
  }

  private func observedFrame(
    _ app: XCUIApplication, _ name: String, until ready: @escaping (Frame) -> Bool
  ) -> Frame? {
    var value: Frame?
    let found = NSPredicate { _, _ in
      guard let f = try? Self.frame(app, name), ready(f) else { return false }
      value = f
      return true
    }
    let check = XCTNSPredicateExpectation(predicate: found, object: app)
    return XCTWaiter.wait(for: [check], timeout: Self.bound) == .completed ? value : nil
  }

  func pressColumn(_ app: XCUIApplication, _ rest: String) throws -> Bool {
    var complete = false
    defer {
      let system = ProcessInfo.processInfo
      let v = system.operatingSystemVersion
      let facts = [
        "phone": system.environment["SIMULATOR_UDID"] ?? "",
        "version": "\(v.majorVersion).\(v.minorVersion).\(v.patchVersion)",
        "system": system.operatingSystemVersionString
      ]
      if let data = try? JSONEncoder().encode(facts) {
        print("PRESS OS " + String(decoding: data, as: UTF8.self))
      }
    }
    defer {
      if !complete, app.state == .runningForeground, app.sheets.count == 0, app.alerts.count == 0 {
        let a = XCTAttachment(screenshot: app.screenshot())
        a.name = "Press-stopped"
        a.lifetime = .keepAlways
        add(a)
        if let root = try? app.snapshot() {
          var known: [[String: String]] = []
          func read(_ node: XCUIElementSnapshot) {
            let names = ["save", "back", "add", "favorite", "mixed", "receipt"]
            if names.contains(node.identifier) || node.label == "No taps yet" {
              known.append([
                "id": names.contains(node.identifier) ? node.identifier : "",
                "type": String(node.elementType.rawValue), "frame": String(describing: node.frame),
              ])
            }
            for item in node.children { read(item) }
          }
          read(root)
          if let data = try? JSONEncoder().encode(known) {
            print("PRESS STOP " + String(decoding: data, as: UTF8.self))
          }
        }
        print("PRESS PHOTO stopped")
      }
    }
    guard var before = observedFrame(app, "initial", until: { $0.receipt == "No taps yet" }),
      try capture(app, before)
    else { return false }
    guard let height = rest == "native" ? before.buttons["save"]?.last : Double(rest), height > 6
    else { return false }
    for (i, id) in ["save", "back", "favorite", "add", "mixed", "save"].enumerated() {
      let r = before.buttons[id]!
      let x = r[0] + r[2] / 2
      let y = r[1] + (i == 0 ? height - 6 : r[3] / 2)
      let rect = app.frame
      guard rect.contains(CGPoint(x: x, y: y)) else { return false }
      app.coordinate(withNormalizedOffset: .zero).withOffset(
        CGVector(dx: x - rect.minX, dy: y - rect.minY)
      ).tap()
      let step = i == 0 ? "edge" : id
      let previous = before.receipt
      let next = observedFrame(app, step, until: { $0.receipt != previous })
      guard var after = try (next ?? (i == 0 ? Self.frame(app, step) : nil)) else { return false }
      after.point = [x, y]
      guard try capture(app, after) else { return false }
      before = after
    }
    complete = true
    return true
  }
}
