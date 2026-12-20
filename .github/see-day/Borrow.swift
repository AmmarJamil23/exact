import XCTest

extension Observe {
  private struct LoanElement: Encodable {
    let id: String
    let type: UInt
    let text: String
    let value: String
    let enabled: Bool
    let rect: [Double]

    init(_ s: XCUIElementSnapshot) {
      id = s.identifier
      type = UInt(s.elementType.rawValue)
      text = s.label
      value = s.value as? String ?? ""
      enabled = s.isEnabled
      let f = s.frame
      rect = [f.minX, f.minY, f.width, f.height].map { Double($0) }
    }
    var center: CGPoint {
      CGPoint(x: rect[0] + rect[2] / 2, y: rect[1] + rect[3] / 2)
    }
  }

  private struct LoanScreen: Encodable {
    var name: String
    var read: Double
    var image = 0.0
    var end = 0.0
    var items: [LoanElement]

    func unique(_ test: (LoanElement) -> Bool) -> LoanElement? {
      let found = items.filter(test)
      return found.count == 1 ? found[0] : nil
    }
    func item(_ id: String) -> LoanElement? { unique { $0.id == id } }

    var cancel: LoanElement? {
      unique { $0.type == UInt(XCUIElement.ElementType.button.rawValue) && $0.text == "Cancel" }
    }

    func day(_ n: String) -> LoanElement? {
      guard cancel != nil else { return nil }
      let may = items.contains { LoanDay.showsMonth($0.text) }
      let ranked = items.map { e in
        (e, LoanDay.strength(e.text, forDay: n, mayIsVisible: may))
      }.filter { $0.1 > 0 }
      let best = ranked.map { $0.1 }.max()
      let options = ranked.filter { $0.1 == best }.map { $0.0 }
      guard let target = options.first,
        options.allSatisfy({
          hypot($0.center.x - target.center.x, $0.center.y - target.center.y) < 0.5
        })
      else { return nil }
      return target
    }
  }

  private func loanScreen(_ app: XCUIApplication, _ name: String) throws -> LoanScreen {
    let now = ProcessInfo.processInfo.systemUptime
    let root = try app.snapshot()
    var items: [LoanElement] = []
    func walk(_ s: XCUIElementSnapshot, _ clip: CGRect) {
      let middle = CGPoint(x: s.frame.midX, y: s.frame.midY)
      if !s.frame.isEmpty && clip.contains(middle) { items.append(LoanElement(s)) }
      var visible = clip
      switch s.elementType {
      case .scrollView, .collectionView, .table: visible = clip.intersection(s.frame)
      default: break
      }
      for child in s.children { walk(child, visible) }
    }
    walk(root, root.frame)
    return LoanScreen(name: name, read: now, items: items)
  }

  private struct MissedLoanStep: Error, CustomStringConvertible {
    var description: String
  }

  func visitLoans(_ app: XCUIApplication, _ token: String) throws -> Bool {
    var reachedEnd = false
    func timestamp() -> Double { ProcessInfo.processInfo.systemUptime }
    func require(_ okay: Bool, _ what: String) throws {
      if !okay { throw MissedLoanStep(description: what) }
    }
    func front() throws {
      try require(app.state == .runningForeground && app.alerts.count == 0, "Loans at the front")
    }
    func photo(_ name: String, when ready: @escaping (LoanScreen) -> Bool) throws -> LoanScreen {
      try front()
      var frame: LoanScreen?
      let found = NSPredicate { _, _ in
        guard let f = try? self.loanScreen(app, name), ready(f) else { return false }
        frame = f
        return true
      }
      let check = XCTNSPredicateExpectation(predicate: found, object: app)
      guard XCTWaiter.wait(for: [check], timeout: Self.bound) == .completed, var f = frame
      else { throw MissedLoanStep(description: name) }
      try front()
      f.image = timestamp()
      let a = XCTAttachment(screenshot: app.screenshot())
      f.end = timestamp()
      a.name = "Loan-" + name
      a.lifetime = .keepAlways
      add(a)
      let tree = XCTAttachment(
        data: try JSONEncoder().encode(f), uniformTypeIdentifier: "public.json")
      tree.name = "Tree-" + name
      tree.lifetime = .keepAlways
      add(tree)
      print("LOAN SCREEN " + name)
      return f
    }
    defer {
      if !reachedEnd { _ = try? photo("stopped") { _ in true } }
      XCTAssertTrue(markLastScreen())
    }
    let info = ProcessInfo.processInfo
    let visit = [
      "phone": info.environment["SIMULATOR_UDID"] ?? "",
      "system": info.operatingSystemVersionString, "token": token,
    ]
    print("LOAN PHONE " + String(decoding: try JSONEncoder().encode(visit), as: UTF8.self))

    func tap(_ f: LoanScreen, _ target: LoanElement?) throws {
      try front()
      guard let target, let root = f.items.first else {
        throw MissedLoanStep(description: "no tap target at " + f.name)
      }
      let start = timestamp()
      let p = target.center
      app.coordinate(withNormalizedOffset: .zero).withOffset(
        CGVector(dx: Double(p.x) - root.rect[0], dy: Double(p.y) - root.rect[1])
      ).tap()
      struct Touch: Encodable {
        let from: String
        let start, end: Double
        let target: LoanElement
      }
      let touch = Touch(from: f.name, start: start, end: timestamp(), target: target)
      print("LOAN TAP " + String(decoding: try JSONEncoder().encode(touch), as: UTF8.self))
    }

    func face(
      _ stage: String, _ caption: String, short: Bool, narrow: Bool,
      picked: Bool = false
    ) throws -> LoanScreen {
      try photo(stage) {
        $0.cancel == nil && $0.item("return-date")?.text == "Return by"
          && $0.item("return-date")?.value == caption
          && $0.item("limit")?.text == (short ? "Last day · May 5" : "Last day · Dec 31")
          && $0.item("picked")?.text == (picked ? "Picked 2027-05-04" : "No day picked yet")
          && $0.item("resize")?.text == (narrow ? "Wider field" : "Narrower field")
      }
    }
    var f = try face("borrowed", "Sep 22, 2027", short: false, narrow: false)
    try tap(f, f.item("resize"))
    f = try face("narrow", "Sep 22, 2027", short: false, narrow: true)
    try tap(f, f.item("change-limit"))
    f = try face("short-loan", "May 5, 2027", short: true, narrow: true)
    try tap(f, f.item("return-date"))
    f = try photo("may") { $0.day("4") != nil && $0.day("5") != nil }
    try tap(f, f.day("4"))
    f = try face("may-fourth", "May 4, 2027", short: true, narrow: true, picked: true)
    try tap(f, f.item("clear"))
    f = try face("empty", "", short: true, narrow: true)
    try tap(f, f.item("resize"))
    f = try face("empty-wide", "", short: true, narrow: false)
    try tap(f, f.item("return-date"))
    f = try photo("no-selection") { $0.cancel != nil }
    try tap(f, f.cancel)
    _ = try face("cancelled", "", short: true, narrow: false)
    reachedEnd = true
    return true
  }
}
