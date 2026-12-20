import UIKit

@main final class App: UIResponder, UIApplicationDelegate {}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  private let page = Page()

  func scene(
    _ scene: UIScene, willConnectTo _: UISceneSession,
    options _: UIScene.ConnectionOptions
  ) {
    let window = UIWindow(windowScene: scene as! UIWindowScene)
    self.window = window
    window.rootViewController = page
    window.makeKeyAndVisible()
  }

  func sceneDidBecomeActive(_ scene: UIScene) { page.view.setNeedsLayout() }
}

// Give the same widths to Apple's controls and let sizeThatFits set their heights.
private final class Page: UIViewController {
  private let receipt = UILabel()
  private var columns: [[UIButton]] = []
  private var taps = 0

  private func button(
    _ id: String, _ title: String, _ style: UIButton.Configuration,
    _ size: UIButton.Configuration.Size = .large
  ) -> UIButton {
    let control = UIButton(type: .system)
    view.addSubview(control)
    let font = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
    var face = style
    face.title = title.isEmpty ? nil : title
    face.titleLineBreakMode = .byWordWrapping
    face.buttonSize = size
    face.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
      var a = $0
      a.font = font
      return a
    }
    if id == "save" || id == "favorite" {
      let symbol = UIImage.SymbolConfiguration(font: font)
      face.image = UIImage(systemName: "star.fill", withConfiguration: symbol)!
      face.preferredSymbolConfigurationForImage = symbol
    }
    let name = title.isEmpty ? "Favorite" : title
    control.configuration = face
    control.accessibilityIdentifier = id
    control.accessibilityLabel = name
    control.addAction(
      UIAction { [weak self] _ in
        guard let self else { return }
        self.taps += 1
        self.receipt.text = "\(name) · \(self.taps)"
      }, for: .touchUpInside)
    return control
  }

  override func viewIsAppearing(_ animated: Bool) {
    super.viewIsAppearing(animated)
    if columns.isEmpty {
      view.backgroundColor = .systemBackground
      receipt.font = .systemFont(ofSize: 24)
      receipt.text = "No taps yet"
      receipt.textAlignment = .center
      receipt.accessibilityIdentifier = "receipt"
      view.addSubview(receipt)
      columns = [
        [
          button("save", "Save", .prominentGlass()),
          button("back", "Back", .plain(), .medium),
          button("favorite", "", .glass(), .small),
        ],
        [
          button("add", "Add a little", .prominentClearGlass()),
          button("mixed", "Save العربية", .clearGlass()),
        ],
      ]
    }
    view.setNeedsLayout()
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    guard let window = view.window, let scene = window.windowScene, window.isKeyWindow,
      !columns.isEmpty
    else { return }
    let safe = view.safeAreaLayoutGuide.layoutFrame
    receipt.frame = CGRect(
      x: safe.minX, y: safe.minY + 24, width: safe.width,
      height: receipt.font.lineHeight.rounded(.up))
    var frames: [String: [Double]] = [:]
    for (i, column) in columns.enumerated() {
      let center = safe.midX + (i == 0 ? -82 : 82)
      var y = receipt.frame.maxY + 28
      for control in column {
        let id = control.accessibilityIdentifier!
        let width: CGFloat = id == "favorite" ? 89.5 : 148
        let fit = control.sizeThatFits(CGSize(width: width, height: 4096))
        control.frame = CGRect(x: center - width / 2, y: y, width: width, height: fit.height)
        let r = control.convert(control.bounds, to: scene.screen.coordinateSpace)
        frames[id] = [r.minX, r.minY, r.width, r.height].map { Double($0) }
        y = control.frame.maxY + 8
      }
    }
    if taps == 0, scene.activationState == .foregroundActive {
      let category = traitCollection.preferredContentSizeCategory.rawValue
      let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
      let result: [String: Any] = [
        "frames": frames, "category": category, "body": body.pointSize, "scale": scene.screen.scale,
      ]
      let url = URL.documentsDirectory.appendingPathComponent("first-frame.json")
      try! JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]).write(
        to: url,
        options: .atomic)
    }
  }
}
