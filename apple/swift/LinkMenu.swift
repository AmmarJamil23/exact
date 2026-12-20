import UIKit

private final class LinkMenuContainer: UIView {
  static func abovePage(_ target: UIPreviewTarget) -> UIPreviewTarget {
    let owner = target.container
    #if NAVIGATION || ALERTS
      if !(owner is SessionView || owner is SceneContent) { return target }
    #else
      if !(owner is SessionView) { return target }
    #endif
    let front = owner.subviews.last(where: { $0 is LinkMenuContainer }) ?? add(to: owner)
    return UIPreviewTarget(
      container: front, center: owner.convert(target.center, to: front), transform: target.transform
    )
  }

  private static func add(to owner: UIView) -> UIView {
    let container = LinkMenuContainer(frame: owner.bounds)
    container.isOpaque = false
    container.isUserInteractionEnabled = false
    container.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    // UIKit lifts at depth zero inside the target. Scene paint ranks can reach twice
    // Z_MAX. Stay above them even when a live edit reorders the page during the press.
    container.layer.zPosition = CGFloat(Float(UInt32.max).nextUp)
    owner.addSubview(container)
    return container
  }
}

@MainActor
final class LinkMenu: UIContextMenuInteraction {
  // Two different links can produce identical visible actions. The menu
  // opened last owns those actions even when neither aim changed a row.
  private static let token = NSObject()
  private static func begin(_ host: SessionView) -> NSObject {
    let opening = NSObject()
    objc_setAssociatedObject(
      host, Unmanaged.passUnretained(token).toOpaque(), opening, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return opening
  }

  let id: UInt32
  let generation: UInt32

  init(_ host: SessionView, _ node: ExactSceneNode) {
    id = node.node
    generation = node.generation
    super.init(delegate: host)
  }

  // UIKit can defer the provider past a new opening or a recycled link.
  // Capture its identity at configuration, then use the same check before
  // lifting the link, posting the context action and using the menu.
  typealias Provider = (@escaping ([UIMenuElement]) -> Void) -> Void

  // The identifier stays with this opening when UIKit copies it.
  final class PreviewID: NSObject, NSCopying {
    let matches: @MainActor (LinkMenu, Snapshot) -> Bool

    init(_ matches: @escaping @MainActor (LinkMenu, Snapshot) -> Bool) {
      self.matches = matches
    }

    func copy(with zone: NSZone? = nil) -> Any { self }
  }

  func opening(_ host: SessionView) -> (id: PreviewID, provider: Provider)? {
    guard let scene = host.snapshot, let menu = source(host) else { return nil }
    let before = scene.header
    let destination = scene.hrefValue(id)
    let opening = LinkMenu.begin(host)
    let valid: @MainActor (Snapshot) -> Bool = { [weak host, weak self, weak opening] live in
      guard opening != nil, let host, let self, let root = self.source(host) else { return false }
      return before.session == live.header.session && before.generation == live.header.generation
        && live.hrefValue(self.id) == destination && root.node == menu.node
        && root.generation == menu.generation
    }
    let provider: Provider = { [weak host, weak self] complete in
      guard let host, let self, let current = host.snapshot, host.acknowledgement == nil,
        valid(current), let target = current.nativeTarget(self.id),
        host.postNativeInput(target, .contextmenu)
      else {
        complete([])
        return
      }
      // A repeated aim may succeed without changing any row.
      host.runPosted(shown: true, immediately: host.canResolveMenuNow) { [weak host] delivered in
        guard delivered, let host, let applied = host.snapshot, valid(applied) else {
          complete([])
          return
        }
        complete(menuElements(host, applied, menu, valid: valid))
      }
    }
    let preview = PreviewID { [weak self] link, scene in link === self && valid(scene) }
    return (preview, provider)
  }

  // A deferred placeholder changes the size of the menu during the lift.
  // Only use one while a previous input is still in flight.
  static func menu(_ host: SessionView, _ provider: @escaping Provider) -> UIMenu? {
    guard host.canResolveMenuNow else {
      let deferred = UIDeferredMenuElement { complete in provider(complete) }
      return UIMenu(children: [deferred])
    }
    var items: [UIMenuElement] = []
    provider { items = $0 }
    return items.isEmpty ? nil : UIMenu(children: items)
  }

  private func source(_ host: SessionView) -> ExactSceneNode? {
    guard let control = view as? UIControl, control.window != nil, control.isEnabled,
      host.views[id] === control, let snapshot = host.snapshot,
      snapshot.acceptsTarget(id, generation: generation),
      let binding: ExactSceneContextMenu = snapshot.row(id, .contextmenu)
    else { return nil }
    return snapshot.node(binding.target)
  }
}

@MainActor
func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {
  guard view is UIControl else { return }
  let current = view.interactions.first { $0 is LinkMenu } as? LinkMenu
  let binding: ExactSceneContextMenu? = node.flatMap { host.snapshot?.row($0.node, .contextmenu) }
  if let current {
    if binding != nil, current.id == node?.node, current.generation == node?.generation,
      current.delegate === host
    {
      return
    }
    view.removeInteraction(current)
  }
  if let node, binding != nil { view.addInteraction(LinkMenu(host, node)) }
}

extension SessionView: UIContextMenuInteractionDelegate {
  fileprivate var canResolveMenuNow: Bool {
    #if FIELD
      postedRuns == 0
    #else
      true
    #endif
  }

  func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction, configuration: UIContextMenuConfiguration,
    highlightPreviewForItemWithIdentifier identifier: NSCopying
  ) -> UITargetedPreview? {
    guard let link = interaction as? LinkMenu, let scene = snapshot,
      let preview = configuration.identifier as? LinkMenu.PreviewID, preview.matches(link, scene),
      var view = link.view, !view.isHidden, !view.bounds.isEmpty
    else { return nil }
    let parameters = UIPreviewParameters()
    parameters.backgroundColor = .clear
    // Lift a mounted list row with its controls, never the card shared by several rows.
    if let id = UInt32(exactly: scene.parent(link.id)), let row = views[id],
      view.superview === row, let parent = row.superview
    {
      let site: ExactSceneSite? = scene.row(id, .site)
      let grouped = (site?.grouped_edges ?? 0) & 1 != 0
      if grouped || UInt32(exactly: scene.parent(id)).map(scene.role) == .list {
        view = row
        if row.layer.backgroundColor == nil, let paint: ExactScenePaint = scene.row(id, .paint) {
          let fill = packedControlColour(paint.background_light, paint.background_dark)
          parameters.backgroundColor = fill.resolvedColor(with: row.traitCollection)
        }
        if grouped, let mask = parent.layer.mask as? CAShapeLayer, let path = mask.path {
          let origin = row.convert(mask.frame.origin, from: parent)
          var local = row.transform.inverted()
          local.tx = origin.x
          local.ty = origin.y
          let outline = UIBezierPath(cgPath: path)
          outline.apply(local)
          let bounds = CGPath(rect: row.bounds, transform: nil)
          parameters.visiblePath = UIBezierPath(cgPath: outline.cgPath.intersection(bounds))
        }
      }
    }
    guard let target = linkPreviewTarget(view) else { return nil }
    return UITargetedPreview(
      view: view, parameters: parameters, target: LinkMenuContainer.abovePage(target))
  }

  func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction, configuration: UIContextMenuConfiguration,
    dismissalPreviewForItemWithIdentifier identifier: NSCopying
  ) -> UITargetedPreview? {
    contextMenuInteraction(
      interaction, configuration: configuration, highlightPreviewForItemWithIdentifier: identifier)
  }

  func contextMenuInteraction(
    _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
  ) -> UIContextMenuConfiguration? {
    guard let link = interaction as? LinkMenu, let opening = link.opening(self) else {
      return nil
    }
    return UIContextMenuConfiguration(identifier: opening.id, previewProvider: nil) {
      [weak self] _ in
      guard let self else { return nil }
      return LinkMenu.menu(self, opening.provider)
    }
  }
}
