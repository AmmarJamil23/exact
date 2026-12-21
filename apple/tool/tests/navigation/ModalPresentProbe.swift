import UIKit

/// Checks `presentModal` against UIKit: its answer is whether UIKit presented, it presents
/// nothing from a presenter that is outside a window, mid-transition or presenting, and a
/// modal it could not present is presented by its retry once the transition ends.
@MainActor final class ModalChecks {
  let root: UIViewController
  var failures: [String] = []
  var retries = 0

  init(root: UIViewController) { self.root = root }

  func check(_ ok: Bool, _ message: String) {
    if !ok { failures.append(message) }
  }

  /// Presents `modal` from `host`, checking the answer against what UIKit did; the retry
  /// presents again and counts.
  @discardableResult
  func present(_ modal: UIViewController, from host: UIViewController, _ step: String) -> Bool {
    let answer = presentModal(modal, from: host) { [weak self, weak modal, weak host] in
      guard let self, let modal, let host else { return }
      self.retries += 1
      self.present(modal, from: host, "\(step), retried")
    }
    check(
      answer == (modal.presentingViewController != nil),
      "\(step): the answer \(answer) disagreed with what UIKit presented")
    return answer
  }

  func run() async -> [String] {
    let windowless = UIViewController()
    let stray = UINavigationController(rootViewController: UIViewController())
    check(!present(stray, from: windowless, "windowless"), "a presenter outside a window presented")
    guard failures.isEmpty else { return failures }
    try? await Task.sleep(for: .milliseconds(400))
    check(retries == 0, "a windowless presenter scheduled a retry")

    let cover = UINavigationController(rootViewController: UIViewController())
    let first = UINavigationController(rootViewController: UIViewController())
    let second = UINavigationController(rootViewController: UIViewController())
    let third = UINavigationController(rootViewController: UIViewController())
    func settled(_ modal: UIViewController) async -> Bool {
      await waitUntil {
        modal.presentingViewController === cover && !modal.isBeingPresented
          && modal.transitionCoordinator == nil
      }
    }

    root.present(cover, animated: false)
    check(cover.isBeingPresented, "the cover was not mid-presentation")
    check(
      !present(first, from: cover, "mid-presentation"),
      "a modal was presented from a presenter mid-presentation")
    check(
      await settled(first),
      "a modal waiting on a presentation in progress was not presented when it ended")

    let before = retries
    first.dismiss(animated: true)
    check(
      !present(second, from: cover, "mid-dismissal"),
      "a modal was presented over a modal being dismissed")
    check(await settled(second), "a modal waiting on a dismissal was not presented when it ended")
    check(retries > before, "a modal waiting on a dismissal was never retried")
    guard failures.isEmpty else { return failures }

    let count = retries
    check(
      !present(third, from: cover, "presenting"),
      "a modal was presented over a presenter that presents")
    try? await Task.sleep(for: .milliseconds(400))
    check(retries == count, "a settled presenter scheduled a retry")
    second.dismiss(animated: false)
    check(
      await waitUntil { cover.presentedViewController == nil }, "the second modal did not leave")
    check(present(third, from: cover, "after dismissal"), "a ready presenter did not present")
    return failures
  }
}

@MainActor func runProbe(_ scene: UIWindowScene, _ root: UIViewController) async -> (
  String, [String]
) {
  let checks = ModalChecks(root: root)
  return ("modal-present.json", await checks.run())
}
