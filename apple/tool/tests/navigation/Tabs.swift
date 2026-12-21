import UIKit

// The reference owns three independent UIKit stacks and loads only the selected view.
final class TabPage: UIViewController {
  var labels: [String]
  let buttonRows: Bool
  init(_ labels: [String], buttonRows: Bool = false) {
    self.labels = labels
    self.buttonRows = buttonRows
    super.init(nibName: nil, bundle: nil)
  }
  required init?(coder: NSCoder) { fatalError("create a page with labels") }
  override func loadView() {
    view = UIView()
    view.backgroundColor = .white
    for (i, name) in labels.enumerated() {
      let frame = CGRect(x: 20, y: 20 + i * 60, width: 250, height: 60)
      if buttonRows {
        let button = UIButton(type: .system)
        button.frame = frame
        button.setTitle(name, for: .normal)
        view.addSubview(button)
      } else {
        let label = UILabel(frame: frame)
        label.text = name
        view.addSubview(label)
      }
    }
  }
  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    for (i, child) in view.subviews.enumerated() {
      child.frame = CGRect(
        x: 20, y: view.safeAreaInsets.top + 20 + CGFloat(i) * 60, width: 250, height: 60)
    }
  }
}
final class TabReference {
  let tabs = UITabBarController()
  let stacks = (0..<3).map { _ in UINavigationController() }
  let window: UIWindow
  let cover = UIButton(type: .system)
  init(_ scene: UIWindowScene) {
    window = UIWindow(windowScene: scene)
    window.frame = scene.screen.bounds
    for (i, name) in ["Products", "Search products", "Saved products"].enumerated() {
      let root = TabPage([name], buttonRows: i == 0)
      if i == 0 {
        (root.view.subviews[0] as! UIButton).addAction(
          UIAction { [weak self] _ in self?.detail() }, for: .touchUpInside)
      }
      stacks[i].tabBarItem.title = ["Home", "Search", "Saved"][i]
      stacks[i].setViewControllers([root], animated: false)
      stacks[i].setNavigationBarHidden(true, animated: false)
    }
    tabs.setViewControllers(stacks, animated: false)
    window.rootViewController = tabs
    window.windowLevel = .init(-1)
    window.isHidden = false
    window.layoutIfNeeded()
    cover.setTitle("Cover", for: .normal)
    cover.frame = CGRect(x: 300, y: 300, width: 80, height: 44)
    tabs.view.addSubview(cover)
    cover.layoutIfNeeded()
  }
  func screenTexts() -> [String] {
    var visible = texts()
    if !tabs.tabBar.isHidden, tabs.tabBar.window != nil {
      visible += (tabs.tabBar.items ?? []).compactMap { $0.title }
    }
    if !cover.isHidden, cover.window != nil, let title = cover.titleLabel?.text {
      visible.append(title)
    }
    return visible.sorted()
  }
  func detail() {
    let c = TabPage(["Product detail"])
    stacks[0].pushViewController(c, animated: false)
  }
  func reply() {
    let root = stacks[0].viewControllers[0].view!
    for (i, name) in ["Canvas tote", "Desk lamp"].enumerated() {
      let button = UIButton(type: .system)
      button.frame = CGRect(
        x: 20, y: root.safeAreaInsets.top + 80 + CGFloat(i) * 60, width: 250, height: 60)
      button.setTitle(name, for: .normal)
      button.addAction(UIAction { [weak self] _ in self?.detail() }, for: .touchUpInside)
      root.addSubview(button)
    }
  }
  func rowHits() -> [(String, Bool)] {
    window.layoutIfNeeded()
    return stacks[tabs.selectedIndex].topViewController!.view.subviews.compactMap {
      $0 as? UIButton
    }.map { button in
      let r = button.convert(button.bounds, to: window)
      return (
        button.title(for: .normal) ?? "",
        window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil) === button
      )
    }
  }
  func press(_ title: String) -> Bool {
    guard
      let button = stacks[tabs.selectedIndex].topViewController!.view.subviews.compactMap({
        $0 as? UIButton
      }).first(where: { $0.title(for: .normal) == title }),
      rowHits().first(where: { $0.0 == title })?.1 == true
    else { return false }
    button.sendActions(for: .touchUpInside)
    return true
  }
  func texts() -> [String] {
    window.layoutIfNeeded()
    func labels(_ v: UIView) -> [String] {
      guard !v.isHidden, v.alpha > 0, v.window != nil else { return [] }
      if let l = v as? UILabel { return [l.text ?? ""] }
      return v.subviews.flatMap(labels)
    }
    return labels(stacks[tabs.selectedIndex].topViewController!.view).sorted()
  }
}
final class TabChecks {
  weak var host: SessionView?
  var reference: TabReference?
  var stage = 0, comparisons = 0, ticks = 0
  var failures: [String] = [], readings: [[String: Any]] = [], workReadings: [[String: Any]] = []
  init(_ h: SessionView) {
    host = h
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { self.next() }
  }
  func check(_ ok: Bool, _ name: String) {
    comparisons += 1
    if !ok { failures.append("stage \(stage): \(name)") }
  }
  func drive(_ step: [String: Any]) {
    let data = try! JSONSerialization.data(withJSONObject: step)
    let text = data.withUnsafeBytes { b in
      stringBytes {
        exact_session_drive(host!.session!, b.bindMemory(to: UInt8.self).baseAddress, b.count, $0)
      }
    }
    check(!(text.contains("\"error\"")), "drive \(text)")
    host!.take()
  }
  func press(_ name: String) {
    guard let h = host,
      let c = h.views.values.compactMap { $0 as? UIControl }.first(where: {
        $0.accessibilityLabel == name
      }), let w = h.window
    else {
      check(false, "control \(name)")
      return
    }
    let r = c.convert(c.bounds, to: w)
    check(w.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil) === c, "window hit test \(name)")
    do { try pointPress(c, in: w) } catch { check(false, "press \(name): \(error)") }
  }
  func costChecks() {
    guard let h = host, let window = h.window else {
      check(false, "cost window")
      return
    }
    func layers(_ layer: CALayer) -> Int {
      1 + (layer.sublayers ?? []).reduce(0) { $0 + layers($1) }
    }
    for count in [1, 8, 64] {
      let board = UIView(frame: CGRect(x: 0, y: 100, width: 400, height: 400))
      board.backgroundColor = .white
      board.alpha = 0.9
      board.clipsToBounds = true
      window.addSubview(board)
      for i in 0..<count {
        let label = UILabel(frame: CGRect(x: (i % 8) * 48, y: (i / 8) * 44, width: 48, height: 44))
        label.text = "Cost \(i)"
        label.font = .systemFont(ofSize: 10)
        board.addSubview(label)
      }
      let n = layers(window.layer) + h.snapshot!.all.count + h.snapshot!.entries.count
      let expected = reference!.screenTexts()
      let t = count + expected.count
      let logarithm = Int(ceil(log2(Double(n + 1))))
      let bound = 64 + 4 * n + t * (8 * n * (logarithm + 1) + 32)
      let root = h.snapshot!.all.first { h.snapshot!.parent($0) < 0 }!
      for repeats in count == 1 ? [1, 4096] : [1] {
        let work = VisibilityWork()
        let start = CACurrentMediaTime()
        var accepted: [String] = []
        for _ in 0..<repeats {
          do {
            let scoped = try h.observedTexts(root, "root", work: work)
            if scoped.sorted() != expected {
              check(false, "scoped cost inputs accepted \(scoped.sorted()), expected \(expected)")
            }
          } catch { check(false, "scoped cost read: \(error)") }
          accepted = platformTexts(board, h, work: work)
        }
        let ms = (CACurrentMediaTime() - start) * 1000
        check(accepted.count == count, "cost inputs accepted \(accepted.count) of \(count)")
        check(
          repeats == 1 ? work.steps <= bound : work.steps > bound,
          "work \(work.steps) bound \(bound), labels \(count), repeats \(repeats)")
        workReadings.append([
          "labels": count, "state": n, "steps": work.steps, "samples": work.samples, "bound": bound,
          "repeats": repeats, "ms": ms,
        ])
      }
      board.removeFromSuperview()
    }
  }
  func visibilityChecks() {
    guard let h = host, let w = h.window,
      let control = h.views.values.compactMap({ $0 as? UIControl }).first(where: {
        $0.accessibilityLabel == "Products"
      }), let parent = control.superview
    else {
      check(false, "visibility control")
      return
    }
    let frame = control.frame
    let clipped = parent.clipsToBounds
    let controlClipped = control.clipsToBounds
    for condition in ["hidden", "transparent", "zero", "clipped"] {
      switch condition {
      case "hidden": control.isHidden = true
      case "transparent": control.alpha = 0
      case "zero":
        // A plain control's label can paint outside its bounds.
        control.clipsToBounds = true
        control.frame.size = .zero
      default:
        parent.clipsToBounds = true
        control.frame.origin.y = parent.bounds.maxY + 60
      }
      check(visibleCentre(control) == nil, "\(condition) has no visible centre")
      check(!platformTexts(w, h).contains("Products"), "\(condition) leaves whole-screen show")
      do {
        _ = try h.observedTexts(UInt32(control.tag), "pending")
        check(false, "\(condition) targeted show escaped")
      } catch {
        check(
          String(describing: error).contains("not visible"),
          "\(condition) named visibility refusal: \(error)")
      }
      do {
        try pointPress(control, in: w)
        check(false, "\(condition) press escaped")
      } catch {
        check(
          String(describing: error).contains("visible centre"),
          "\(condition) shared press refusal: \(error)")
      }
      control.frame = frame
      control.alpha = 1
      control.isHidden = false
      control.clipsToBounds = controlClipped
      parent.clipsToBounds = clipped
    }
  }
  func compare() {
    guard let h = host, let w = h.window, let ref = reference else {
      check(false, "window")
      return
    }
    let expected = ref.texts()
    for (name, hit) in ref.rowHits() { check(hit, "native reference row hit-test \(name)") }
    let cover = UIView()
    let paint = CALayer()
    if let view = h.navigation.values.first?.view {
      let frame = view.convert(view.bounds, to: w)
      if h.seeded("covers-tab-content") {
        cover.frame = frame
        cover.backgroundColor = .white
        w.addSubview(cover)
      }
      if h.seeded("paints-over-tab-content") {
        paint.frame = frame
        paint.backgroundColor = UIColor.white.cgColor
        w.layer.addSublayer(paint)
      }
    }
    defer {
      cover.removeFromSuperview()
      paint.removeFromSuperlayer()
    }
    let visible = platformTexts(w, h).sorted()
    let referenceTexts = ref.screenTexts()
    check(referenceTexts.count >= expected.count + 4, "native reference includes body and chrome")
    check(visible == referenceTexts, "show \(visible) expected native labels \(referenceTexts)")
    if let root = h.snapshot?.all.first(where: { h.snapshot!.parent($0) < 0 }) {
      do {
        let structural = try h.observedTexts(root, "root").sorted()
        check(
          structural == referenceTexts, "structural root \(structural) expected \(referenceTexts)")
      } catch { check(false, "structural root refused: \(error)") }
    }
    if let outlet = h.viewportOutlet {
      do {
        check(
          try h.observedTexts(outlet, "outlet").sorted() == expected,
          "structural outlet matches native body")
      } catch { check(false, "structural outlet refused: \(error)") }
    }
    let body = h.navigation.values.flatMap { nav -> [String] in
      guard let v = nav.topViewController?.view else { return [] }
      func labels(_ v: UIView) -> [String] {
        guard !v.isHidden, v.alpha > 0 else { return [] }
        if let b = v as? UIButton { return [b.configuration?.title ?? b.title(for: .normal) ?? ""] }
        if let l = v as? UILabel { return [l.text ?? ""] }
        return v.subviews.flatMap(labels)
      }
      return labels(v)
    }.filter { !$0.isEmpty }.sorted()
    check(body == expected, "body \(body) expected \(expected)")
    for name in expected {
      guard
        let v = h.views.values.first(where: {
          (($0 as? UIButton).map { $0.configuration?.title ?? $0.title(for: .normal) } == name)
            || ($0 as? UILabel)?.text == name
        })
      else {
        check(false, "mounted \(name)")
        continue
      }
      let r = v.convert(v.bounds, to: w)
      let p = CGPoint(x: r.midX, y: r.midY)
      let hit = w.hitTest(p, with: nil)
      check(
        hit === v
          || (hit?.isDescendant(of: v) == true
            || (v is UILabel && hit.map { v.isDescendant(of: $0) } == true)),
        "body visible centre \(name), hit \(String(describing: hit))")
    }
    // A presented-window bitmap of the body must contain ink, independent of scene records.
    let format = UIGraphicsImageRendererFormat()
    format.opaque = true
    format.preferredRange = .standard
    let image = UIGraphicsImageRenderer(bounds: w.bounds, format: format).image { _ in
      w.drawHierarchy(in: w.bounds, afterScreenUpdates: true)
    }
    let cg = image.cgImage!
    let data = cg.dataProvider!.data! as Data
    let stride = cg.bytesPerRow
    let pixel = cg.bitsPerPixel / 8
    let scale = image.scale
    var ink = 0
    let region = h.convert(h.bounds, to: w)
    for y in Int(
      (region.minY + 25) * scale)..<Int(min(region.maxY - 100, region.minY + 200) * scale)
    {
      for x in Int(
        (region.minX + 20) * scale)..<Int((region.minX + min(region.width - 20, 240)) * scale)
      {
        let at = y * stride + x * pixel
        if at + 2 < data.count && data[at] < 150 && data[at + 1] < 150 && data[at + 2] < 150 {
          ink += 1
        }
      }
    }
    check(ink > 20, "body screenshot has ink: \(ink)")
    readings.append([
      "stage": stage, "body": body, "reference": expected, "show": visible,
      "nativeLabels": referenceTexts, "ink": ink,
      "entries": h.snapshot!.entries.map { ["node": $0.node, "outlet": $0.outlet] },
    ])
  }
  func next() {
    guard let h = host else { return }
    if h.snapshot == nil || h.acknowledgement != nil || h.window == nil || h.barsMoving() {
      ticks += 1
      if ticks > 120 {
        check(false, "presentation did not settle")
        finish()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    if reference == nil {
      reference = TabReference(h.window!.windowScene!)
      check(
        !reference!.stacks[1].topViewController!.isViewLoaded
          && !reference!.stacks[2].topViewController!.isViewLoaded,
        "unselected UIKit pages load lazily")
    }
    ticks = 0
    compare()
    switch stage {
    case 0:
      visibilityChecks()
      if h.seed == "control" { costChecks() }
      drive([
        "work": [["url": "https://products.example/items", "method": "GET", "label": "products"]]
      ])
      press("Search")
      reference!.tabs.selectedIndex = 1
    case 1:
      press("Saved")
      reference!.tabs.selectedIndex = 2
    case 2:
      press("Home")
      reference!.tabs.selectedIndex = 0
    case 3:
      press("Products")
      check(reference!.press("Products"), "native reference presses the root row")
    case 4:
      press("Search")
      reference!.tabs.selectedIndex = 1
    case 5:
      press("Home")
      reference!.tabs.selectedIndex = 0
    case 6:
      h.navigation.values.first?.popViewController(animated: false)
      reference!.stacks[0].popViewController(animated: false)
    case 7:
      drive([
        "reply": [
          "to": "products",
          "bytes": "[{\"id\":1,\"title\":\"Canvas tote\"},{\"id\":2,\"title\":\"Desk lamp\"}]",
        ]
      ])
      reference!.reply()
    case 8:
      press("Canvas tote")
      check(reference!.press("Canvas tote"), "native reference presses the resource row")
    case 9:
      h.navigation.values.first?.popViewController(animated: false)
      reference!.stacks[0].popViewController(animated: false)
    default:
      finish()
      return
    }
    stage += 1
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { self.next() }
  }
  func finish() {
    reference?.window.isHidden = true
    let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("tabs.json")
    try! JSONSerialization.data(withJSONObject: [
      "comparisons": comparisons, "failures": failures, "readings": readings, "work": workReadings,
    ]).write(to: path, options: .atomic)
  }
}
