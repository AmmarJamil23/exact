import UIKit

@main final class ProbeApp: UIResponder, UIApplicationDelegate {}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  private let canvas = Canvas()

  func scene(
    _ scene: UIScene, willConnectTo _: UISceneSession, options _: UIScene.ConnectionOptions
  ) {
    let window = UIWindow(windowScene: scene as! UIWindowScene)
    self.window = window
    window.rootViewController = canvas
    canvas.view.backgroundColor = .white
    window.makeKeyAndVisible()
  }

  func sceneDidBecomeActive(_ scene: UIScene) { canvas.runWhenReady() }
}

private final class Canvas: UIViewController {
  private var appeared = false
  private var started = false

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    appeared = true
    runWhenReady()
  }

  func runWhenReady() {
    guard !started, appeared, view.window?.windowScene?.activationState == .foregroundActive
    else { return }
    started = true
    UIView.setAnimationsEnabled(false)
    Task {
      await Probe(owner: self).run()
      fflush(stdout)
      exit(0)
    }
  }
}
