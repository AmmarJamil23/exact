import UIKit

/// Drives a `ModalChain` as `SessionView` does: each install retires, then presents its groups
/// above one presenter, and a retry or a window entry presents again while a group waits.
@MainActor final class ChainSession {
  let chain = ModalChain()
  let presenter: UIViewController
  var presentationStyle = UIModalPresentationStyle.automatic
  var desired: [UInt32] = []
  var retries = 0

  init(presenter: UIViewController) { self.presenter = presenter }

  func install(_ groups: [UInt32]) {
    desired = groups
    present()
  }

  private func present() {
    chain.retire(keeping: Set(desired))
    chain.present(
      desired.map { (group: $0, outlet: $0) }, above: presenter,
      make: { _, registered in
        if let registered { return registered }
        let nav = UINavigationController(rootViewController: UIViewController())
        nav.modalPresentationStyle = self.presentationStyle
        return nav
      },
      retry: { [weak self] in
        self?.retries += 1
        self?.presentWaiting()
      })
  }

  /// As `SessionView.presentWaitingModals`, which a retry and a window entry run.
  func presentWaiting() {
    if chain.waiting(desired, above: presenter) { present() }
  }

  /// Whether UIKit presents exactly `groups` above the presenter, each from the one before,
  /// and the chain records that order.
  func presents(_ groups: [UInt32]) -> Bool {
    var host = presenter
    for group in groups {
      guard let nav = chain.navigation[group], nav.presentingViewController === host,
        !nav.isBeingDismissed, !nav.isBeingPresented
      else { return false }
      host = nav
    }
    return host.presentedViewController == nil && chain.order == groups
  }

  var summary: String {
    "order \(chain.order), recorded \(chain.navigation.keys.sorted()), retries \(retries)"
  }
}

@MainActor final class ChainChecks {
  let scene: UIWindowScene
  var failures: [String] = []
  var windows: [UIWindow] = []

  init(scene: UIWindowScene) { self.scene = scene }

  func check(_ ok: Bool, _ message: @autoclosure () -> String) {
    if !ok { failures.append(message()) }
  }

  /// A window of its own showing `root`.
  func show(_ root: UIViewController) {
    let window = UIWindow(windowScene: scene)
    window.rootViewController = root
    window.isHidden = false
    windows.append(window)
  }

  func run() async -> [String] {
    // A presenter outside a window presents and records nothing; once its view enters one,
    // the waiting group is presented.
    let outside = UIViewController()
    let waiting = ChainSession(presenter: outside)
    waiting.presentationStyle = .fullScreen
    waiting.install([1])
    check(
      waiting.chain.navigation.isEmpty && waiting.chain.order.isEmpty,
      "a group presented from outside a window was recorded: \(waiting.summary)")
    show(outside)
    let firstWindow = windows.last!
    // A presenter mid-presentation declines: no group is recorded until UIKit takes it, and
    // the groups are presented when the presentation ends.
    let busyRoot = UIViewController()
    show(busyRoot)
    let cover = UIViewController()
    let rolled = ChainSession(presenter: cover)
    // A presenter with one group presented, asked for a group before it.
    let reorderRoot = UIViewController()
    show(reorderRoot)
    let reordered = ChainSession(presenter: reorderRoot)
    // A presenter with two groups presented, asked for the second alone.
    let shrinkRoot = UIViewController()
    show(shrinkRoot)
    let shrunk = ChainSession(presenter: shrinkRoot)
    await drain()
    waiting.presentWaiting()
    busyRoot.present(cover, animated: false)
    check(cover.isBeingPresented, "the cover was not mid-presentation")
    rolled.install([1, 2])
    check(
      rolled.chain.navigation.isEmpty && rolled.chain.order.isEmpty,
      "a group UIKit did not present was recorded: \(rolled.summary)")
    reordered.install([2])
    shrunk.install([1, 2])

    check(
      await waitUntil { waiting.presents([1]) },
      "a group waiting for a window was not presented once its presenter entered one: "
        + waiting.summary)
    check(
      outside.view.window == nil && waiting.chain.presentedWindow === firstWindow,
      "fullscreen feedback lost its session window")
    waiting.install([])
    check(waiting.chain.presentedWindow == nil, "a retired modal kept its window")
    check(
      await waitUntil { rolled.presents([1, 2]) },
      "groups that waited on a presentation were not presented when it ended: " + rolled.summary)
    check(
      await waitUntil { reordered.presents([2]) },
      "the group [B] was not presented: \(reordered.summary)")
    reordered.install([1, 2])
    check(
      await waitUntil { shrunk.presents([1, 2]) },
      "the chain [A, B] was not presented: \(shrunk.summary)")
    let first = shrunk.chain.navigation[1]
    shrunk.install([2])
    check(
      await waitUntil {
        shrunk.presents([2]) && first != nil && first?.presentingViewController == nil
          && first?.viewIfLoaded?.window == nil
      }, "the chain [A, B] did not become [B]: \(shrunk.summary)")
    check(shrunk.retries < 40, "the shrunk chain retried \(shrunk.retries) times")
    check(
      await waitUntil { reordered.presents([1, 2]) },
      "the chain [B] did not become [A, B]: \(reordered.summary)")
    check(reordered.retries < 40, "the reordered chain retried \(reordered.retries) times")
    return failures
  }
}

@MainActor func runProbe(_ scene: UIWindowScene, _ root: UIViewController) async -> (
  String, [String]
) {
  let checks = ChainChecks(scene: scene)
  return ("modal-chain.json", await checks.run())
}
