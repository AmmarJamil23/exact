import Darwin

// Extra commands for the repo's signed-app test. A single snapshot gives
// each row count and the current value of the text field at the same instant.
extension Observe {
  func recordTestPhone() throws {
    let p = ProcessInfo.processInfo
    let v = p.operatingSystemVersion
    let os = [
      "phone": try XCTUnwrap(p.environment["SIMULATOR_UDID"]), "system": p.operatingSystemVersionString,
      "version": "\(v.majorVersion).\(v.minorVersion).\(v.patchVersion)",
    ]
    print("NOTES PHONE", String(decoding: try JSONEncoder().encode(os), as: UTF8.self))
  }

  private struct Check: Codable, Equatable {
    let name: String
    var rows: [String: Int]
    var fields: [String: String]
  }

  func savedStep(_ app: XCUIApplication, _ verb: String, _ rest: String) throws -> Bool {
    switch verb {
    case "quit":
      return app.state == .runningForeground && markLastScreen()
    case "finish":
      let editor = NSPredicate(format: "identifier == 'done' AND label == 'Done'")
      let name = NSPredicate(format: "label == 'Done' OR identifier == 'Done'")
      let count = app.buttons.matching(editor).count
      let all = app.buttons.matching(name).count
      let keyboard = app.keyboards.buttons.matching(name).count
      print("NOTES DONE \(all) \(keyboard) \(count)")
      guard count == 1 else { return false }
      app.buttons.matching(editor).element.tap()
    case "open":
      let first = app.buttons.matching(NSPredicate(format: "label == %@", rest)).firstMatch
      guard first.waitForExistence(timeout: Self.bound) else { return false }
      first.tap()
    case "append":
      let (label, text) = Self.split(rest, at: "=")
      let field = app.textFields[label]
      guard field.waitForExistence(timeout: Self.bound) else { return false }
      field.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5)).tap()
      field.typeText(text)
    case "book":
      let goal = try JSONDecoder().decode(Check.self, from: Data(rest.utf8))
      var actual: Check?
      let reads = NSPredicate { _, _ in
        guard let ax = try? app.snapshot() else { return false }
        actual = Self.read(ax, goal)
        return actual == goal
      }
      let ready = XCTNSPredicateExpectation(predicate: reads, object: app)
      let result = XCTWaiter.wait(for: [ready], timeout: Self.bound)
      print("NOTES AX " + String(decoding: try JSONEncoder().encode(actual), as: UTF8.self))
      guard result == .completed, app.state == .runningForeground,
        app.sheets.count == 0, app.alerts.count == 0
      else { return false }
      let image = XCTAttachment(screenshot: app.screenshot())
      image.name = "Notes-" + goal.name
      image.lifetime = .keepAlways
      add(image)
    default: return false
    }
    return true
  }

  private static func read(_ root: XCUIElementSnapshot, _ goal: Check) -> Check {
    var page = Check(name: goal.name, rows: goal.rows.mapValues { _ in 0 }, fields: [:])
    func count(_ element: XCUIElementSnapshot) {
      let title = element.label
      if !root.frame.intersection(element.frame).isEmpty {
        if element.elementType == .button { page.rows[title]? += 1 }
        if element.elementType == .textField, let want = goal.fields[title] {
          if let value = element.value as? String, value == want, page.fields[title] == nil {
            page.fields[title] = value
          } else {
            page.fields[title] = "(missing, duplicate or different)"
          }
        }
      }
      for child in element.children { count(child) }
    }
    count(root)
    return page
  }
  private func markLastScreen() -> Bool {
    let env = ProcessInfo.processInfo.environment
    guard let port = env["LAST_PORT"].flatMap(UInt16.init), let stamp = env["LAST_SCREEN"] else {
      return false
    }
    let server = socket(AF_INET, SOCK_STREAM, 0)
    guard server >= 0 else { return false }
    defer { close(server) }
    var limit = timeval(tv_sec: 240, tv_usec: 0)
    for option in [SO_SNDTIMEO, SO_RCVTIMEO] {
      if setsockopt(server, SOL_SOCKET, option, &limit, socklen_t(MemoryLayout<timeval>.size)) != 0
      {
        return false
      }
    }
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    address.sin_port = port.bigEndian
    address.sin_addr.s_addr = inet_addr("127.0.0.1")
    let connected = withUnsafePointer(to: &address) { source in
      source.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        connect(server, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
      }
    }
    guard connected == 0 else { return false }
    let bytes = Array(stamp.utf8)
    let sent = bytes.withUnsafeBytes { send(server, $0.baseAddress, $0.count, 0) }
    var reply: UInt8 = 0
    return sent == bytes.count && recv(server, &reply, 1, 0) == 1 && reply == UInt8(ascii: "1")
  }
}
