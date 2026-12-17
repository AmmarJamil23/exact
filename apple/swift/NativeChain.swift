import UIKit

// Selected only by a native chain resource. Snapshot the hierarchy at the
// same point as the allocation, without loading offscreen controllers.
@MainActor
func reportController(
  _ host: SessionView, _ controller: UIViewController, _ session: UnsafeMutableRawPointer,
  _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ left: Float,
  _ right: Float,
  _ keyboard: UnsafePointer<Float>?, _ regions: UnsafePointer<ExactLayoutRegions>?
) -> Int32 {
  var entries: [ExactNativeBand] = []
  func append(_ view: UIView?, relation: UInt32 = 0, kinds: UInt32 = 0, guide: CGRect? = nil) {
    var entry = ExactNativeBand()
    entry.relation = relation
    entry.kinds = kinds
    if let view, let window = view.window {
      let bounds = view.bounds
      let frame = view.convert(bounds, to: window)
      entry.available = 1
      entry.frame = ExactSegmentRect(
        x: Float(frame.minX), y: Float(frame.minY),
        width: Float(frame.width), height: Float(frame.height))
      let safe =
        guide.map { rect in
          UIEdgeInsets(
            top: max(0, rect.minY - bounds.minY), left: max(0, rect.minX - bounds.minX),
            bottom: max(0, bounds.maxY - rect.maxY), right: max(0, bounds.maxX - rect.maxX))
        } ?? view.safeAreaInsets
      entry.insets = ExactSafeAreaInsets(
        top: Float(safe.top), right: Float(safe.right),
        bottom: Float(safe.bottom), left: Float(safe.left))
    }
    entries.append(entry)
  }
  var current: UIViewController? = controller
  var tab: UITabBarController?
  while let owner = current {
    var kinds: UInt32 = 0
    if owner is UINavigationController { kinds |= 1 }
    if let tabs = owner as? UITabBarController {
      kinds |= 2
      if tab == nil { tab = tabs }
    }
    if owner is UISplitViewController { kinds |= 4 }
    if owner.parent is UISplitViewController { kinds |= 8 }
    append(owner.viewIfLoaded, kinds: kinds)
    current = owner.parent
  }
  if let presenter = controller.presentingViewController {
    append(presenter.viewIfLoaded, relation: 1)
  }
  append(host, relation: 2)
  let window = controller.viewIfLoaded?.window
  if let root = window?.rootViewController { append(root.viewIfLoaded, relation: 3) }
  append(window, relation: 4)
  if #available(iOS 26.0, tvOS 26.0, *), let tab, let view = tab.viewIfLoaded {
    append(view, relation: 5, guide: tab.contentLayoutGuide.layoutFrame)
  }
  return entries.withUnsafeBufferPointer { bands in
    exact_session_update_controller_chain(
      session, id, sample, left, right, keyboard, regions,
      bands.baseAddress, bands.count)
  }
}
