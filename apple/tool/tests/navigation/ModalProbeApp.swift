import UIKit

@main final class AppDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ app: UIApplication, configurationForConnecting s: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let cfg = UISceneConfiguration(name: "Exact", sessionRole: s.role)
    cfg.delegateClass = SceneDelegate.self
    return cfg
  }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession,
    options: UIScene.ConnectionOptions
  ) {
    guard let ws = scene as? UIWindowScene else { return }
    let root = UIViewController()
    root.view.backgroundColor = .systemBackground
    let w = UIWindow(windowScene: ws)
    w.rootViewController = root
    window = w
    w.makeKeyAndVisible()
    Task {
      await drain()
      let (record, failures) = await runProbe(ws, root)
      let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
      try! data.write(to: docs.appendingPathComponent(record), options: .atomic)
    }
  }
}
