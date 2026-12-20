import UIKit

@main final class ButtonApp: UIResponder, UIApplicationDelegate {}

@MainActor
private final class Canvas: UIViewController {
  var ready: (() -> Void)?
  var visible = false

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    visible = true
    ready?()
  }
}

@objc(ButtonScene) final class ButtonScene: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  private let canvas = Canvas()
  private var started = false

  func scene(
    _ scene: UIScene, willConnectTo _: UISceneSession, options _: UIScene.ConnectionOptions
  ) {
    let win = UIWindow(windowScene: scene as! UIWindowScene)
    window = win
    canvas.view.backgroundColor = .white
    canvas.ready = { [weak self] in self?.runWhenReady() }
    win.rootViewController = canvas
    win.makeKeyAndVisible()
  }

  func sceneDidBecomeActive(_ scene: UIScene) {
    runWhenReady()
  }

  func sceneWillResignActive(_ scene: UIScene) {
    if started { Report.resigned = true }
  }

  private func runWhenReady() {
    guard !started, canvas.visible, let win = window, win === canvas.view.window,
      win.windowScene?.activationState == .foregroundActive
    else { return }
    started = true
    UIView.setAnimationsEnabled(false)
    Task {
      await Probe.run(in: canvas.view)
      exit(0)
    }
  }
}

@MainActor enum Report {
  enum Model: String { case shipped, traits, leading, mounted }
  static let model: Model = {
    let slot = CommandLine.arguments.firstIndex(of: "--model")!
    return Model(rawValue: CommandLine.arguments[slot + 1])!
  }()
  static var resigned = false
  static weak var container: UIView?
  static var captures: [[String: Any]] = []
  static var notes: [String] = []
  static var rows: [[CGFloat]] = []
  static var captions: [String] = []
  static var ids: [Data: Int] = [:]

  static func line(_ message: String) { notes.append(message) }

  static func beginCapture(_ button: UIButton) {
    if model == .mounted {
      button.isHidden = true
      button.accessibilityElementsHidden = true
      container!.addSubview(button)
    }
    if model != .shipped { button.updateTraitsIfNeeded() }
  }

  static func captured(
    _ face: ButtonFace, _ request: UITraitCollection, _ button: UIButton, _ font: UIFont
  ) {
    let edges = button.configuration!.contentInsets
    captures.append([
      "style": face.style, "size": face.size,
      "requested": request.preferredContentSizeCategory.rawValue,
      "actual": button.traitCollection.preferredContentSizeCategory.rawValue,
      "inWindow": button.window != nil,
      "font": font.pointSize, "insets": [edges.leading, edges.top, edges.trailing, edges.bottom],
    ])
  }

  static func leading(_ value: CGFloat) -> CGFloat {
    model == .shipped || model == .traits ? value : max(0, value)
  }

  static func record(
    _ category: UIContentSizeCategory, _ face: ButtonFace, _ text: String, _ icon: Bool,
    _ width: CGFloat, _ config: UIButton.Configuration, _ oracle: UIButton, _ mounted: UIButton,
    _ natural: CGSize, _ reference: CGSize, _ first: (size: CGSize, baseline: CGFloat),
    _ frame: CGRect, _ baseline: CGFloat, _ finalFit: CGSize
  ) {
    precondition(!resigned && oracle.window!.isKeyWindow && mounted.window === oracle.window)
    precondition(oracle.window?.windowScene?.activationState == .foregroundActive)
    precondition(oracle.traitCollection.preferredContentSizeCategory == category)
    precondition(mounted.traitCollection.preferredContentSizeCategory == category)
    let cold = UIButton(type: .system)
    cold.traitOverrides.preferredContentSizeCategory = category
    cold.configuration = config
    let detached = cold.sizeThatFits(CGSize(width: 4096, height: 4096))
    let bounded = cold.sizeThatFits(CGSize(width: width, height: 4096))
    let font = text.isEmpty ? 0 : mounted.titleLabel?.font?.pointSize ?? 0
    let label = text.isEmpty ? CGRect.zero : mounted.titleLabel?.frame ?? .zero
    let symbol = icon ? (mounted.imageView?.frame ?? .zero) : CGRect.zero
    let bytes = Data(text.utf8)
    if ids[bytes] == nil {
      ids[bytes] = captions.count
      captions.append(text)
    }
    rows.append([
      category == .large ? 0 : 1, CGFloat(face.style), CGFloat(face.size), CGFloat(ids[bytes]!),
      icon ? 1 : 0, width, mounted.traitCollection.displayScale, font,
      label.minX, label.minY, label.width, label.height,
      symbol.minX, symbol.minY, symbol.width, symbol.height,
      natural.width, natural.height, reference.width, reference.height,
      first.size.width, first.size.height, first.baseline,
      frame.width, frame.height, baseline, finalFit.width, finalFit.height,
      detached.width, detached.height, bounded.width, bounded.height,
    ])
  }

  static func finish(_ cases: Int, _ error: CGFloat, _ failures: Int) {
    precondition(cases == 7938 && rows.count == cases && !resigned)
    let columns = [
      "largeText", "style", "size", "captionIndex", "symbol", "offer", "scale", "font",
      "labelX", "labelY", "labelWidth", "labelHeight",
      "imageX", "imageY", "imageWidth", "imageHeight",
      "predictedNaturalW", "predictedNaturalH", "naturalW", "naturalH",
      "firstW", "firstH", "firstBaseline", "referenceW", "referenceH", "referenceBaseline",
      "mountedFitW", "mountedFitH", "coldNaturalW", "coldNaturalH", "coldFitW", "coldFitH",
    ]
    precondition(rows.allSatisfy { $0.count == columns.count })
    let data: [String: Any] = [
      "captures": captures, "model": model.rawValue, "cases": cases, "maxErrorPx": error,
      "failures": failures,
      "columns": columns, "captions": captions, "rows": rows, "diagnostics": notes,
      "system": UIDevice.current.systemVersion,
    ]
    let path = URL.documentsDirectory.appending(path: model.rawValue + ".json")
    try! JSONSerialization.data(withJSONObject: data, options: .sortedKeys).write(
      to: path, options: .withoutOverwriting)
  }
}
