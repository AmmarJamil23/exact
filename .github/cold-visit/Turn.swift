import UIKit

@main
final class App: UIResponder, UIApplicationDelegate {}

final class Scene: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    UIDevice.current.beginGeneratingDeviceOrientationNotifications()
    let window = UIWindow(windowScene: scene)
    window.rootViewController = Gauge()
    window.makeKeyAndVisible()
    self.window = window
  }
}

final class Gauge: UIViewController {
  private let caption = UILabel()

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = UIColor(red: 0.08, green: 0.24, blue: 0.46, alpha: 1)
    caption.textColor = .white
    caption.font = .monospacedSystemFont(ofSize: 28, weight: .medium)
    caption.textAlignment = .center
    caption.numberOfLines = 0
    view.addSubview(caption)
    NotificationCenter.default.addObserver(
      self, selector: #selector(refresh), name: UIDevice.orientationDidChangeNotification,
      object: nil)
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    caption.frame = view.bounds.inset(by: view.safeAreaInsets)
    refresh()
  }

  @objc private func refresh() {
    let width = Int(view.bounds.width)
    let height = Int(view.bounds.height)
    let pose: String
    switch UIDevice.current.orientation {
    case .portrait: pose = "Portrait"
    case .landscapeLeft: pose = "Left"
    case .landscapeRight: pose = "Right"
    default: pose = "Turning"
    }
    caption.text = "\(pose)\n\(width) × \(height) pt"
    caption.accessibilityIdentifier = "\(pose)-\(width)-\(height)"
  }
}
