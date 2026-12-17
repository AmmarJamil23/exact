import UIKit

extension FoldHostProbeMain {
  static func verifyNativeChain(_ host: SessionView, _ content: UIView) {
    let owner = probe_band(0)
    let raw = content.safeAreaInsets
    let rect = content.convert(content.bounds, to: content.window)
    check(
      owner.available == 1 && owner.relation == 0 && owner.insets.top == Float(raw.top)
        && owner.insets.bottom == Float(raw.bottom) && owner.frame.y == Float(rect.minY)
        && owner.frame.height == Float(rect.height), "raw owner replaced by allocation")
    check(
      probe_band(1).relation == 2 && probe_band(1).frame.width == Float(host.bounds.width)
        && probe_band(2).relation == 4, "missing session or window")

    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let child = UIViewController()
    let navigation = UINavigationController(rootViewController: child)
    window.rootViewController = navigation
    window.isHidden = false
    defer { window.isHidden = true }
    navigation.view.layoutIfNeeded()
    child.additionalSafeAreaInsets.top = 13
    child.view.layoutIfNeeded()
    var sample = probe_owner()
    var regions = probe_regions()
    _ = reportController(
      host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
      &sample, 0, 0, nil, &regions)
    let parent = probe_band(1)
    check(
      parent.available == 1 && parent.relation == 0 && parent.kinds == 1
        && parent.insets.top == Float(navigation.view.safeAreaInsets.top)
        && probe_band(0).insets.top == Float(child.view.safeAreaInsets.top)
        && probe_band(0).insets.top != parent.insets.top, "controller parent lost")
    check(
      probe_band(2).relation == 2 && probe_band(3).relation == 3 && probe_band(4).relation == 4,
      "related views did not follow parents")
  }
}
