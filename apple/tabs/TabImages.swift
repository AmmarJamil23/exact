import ObjectiveC
import UIKit

@MainActor
func tabOwnsImage(_: SessionView, _ scene: Snapshot, _ id: UInt32) -> Bool {
  (scene.row(id, .covered) as ExactSceneCovered?)?.whole == 1
}

@MainActor
private final class TabImage {
  let id: UInt32
  let generation: UInt32
  let source: String
  let url: URL
  let points: CGFloat
  let scale: CGFloat
  var ticket: UUID?
  var finished = false
  var decoded: UIImage?
  var icon: UIImage?
  var corners: Radii = []
  var apply: (UIImage?) -> Void = { _ in }

  init(
    _ id: UInt32, _ generation: UInt32, _ source: String, _ url: URL, _ points: CGFloat,
    _ scale: CGFloat
  ) {
    self.id = id
    self.generation = generation
    self.source = source
    self.url = url
    self.points = points
    self.scale = scale
  }

  func load(_ session: SessionView) {
    syncImageLoadSourceHook(session, id, generation, 0, source)
    let edge = points * scale
    let token = session.imageLoader.load(
      url, pixels: CGSize(width: edge, height: edge), fit: 3, scale: scale, priority: .visible
    ) { [weak self, weak session] result in
      guard let self, let session, !self.finished else { return }
      self.finished = true
      self.ticket = nil
      switch result {
      case .success(let loaded):
        self.decoded = loaded.image
        self.render()
        self.apply(self.icon)
        notifyImageLoadedHook(session, self.id, self.generation, 0, self.source, nil)
      case .failure:
        notifyImageFailedHook(session, self.id, self.generation, 0, self.source, nil)
      }
    }
    // A decoded cache hit completes inside load.
    if !finished { ticket = token }
  }

  func cancel(_ session: SessionView) {
    finished = true
    if let ticket { session.imageLoader.cancel(url, ticket) }
  }

  func release(_ session: SessionView) {
    cancel(session)
    // A sibling can disqualify the bar without changing this image row.
    if let scene = session.currentImage(id, generation, source, 0),
      !tabOwnsImage(session, scene, id)
    {
      session.imageFace(id)
    }
  }

  func render() {
    guard let decoded else { return }
    let format = UIGraphicsImageRendererFormat()
    format.scale = scale
    let size = CGSize(width: points, height: points)
    let factor = points / min(decoded.size.width, decoded.size.height)
    let w = decoded.size.width * factor
    let h = decoded.size.height * factor
    icon = UIGraphicsImageRenderer(size: size, format: format).image { context in
      if !corners.isEmpty {
        context.cgContext.addPath(roundedBoxPath(0, 0, points, points, corners))
        context.cgContext.clip()
      }
      decoded.draw(in: CGRect(x: (points - w) / 2, y: (points - h) / 2, width: w, height: h))
    }.withRenderingMode(.alwaysOriginal)
  }
}

@MainActor
private final class TabImages {
  static let key = NSObject()
  var points: CGFloat = 0
  var scale: CGFloat = 0
  var requests: [UInt32: TabImage] = [:]

  static func attached(_ session: SessionView) -> TabImages? {
    objc_getAssociatedObject(session, Unmanaged.passUnretained(key).toOpaque()) as? TabImages
  }
}

@MainActor
func retireTabImages(_ session: SessionView, _ restore: Bool) {
  guard let state = TabImages.attached(session) else { return }
  for request in state.requests.values {
    if restore { request.release(session) } else { request.cancel(session) }
  }
  state.requests.removeAll()
}

@MainActor
func syncTabImages(
  _ session: SessionView, _ bar: UITabBarController, _ items: [TabBarHost.ItemSpec],
  _ slots: [UIViewController], _ applying: Bool
) {
  guard let scene = session.snapshot else { return }
  let scale = bar.traitCollection.displayScale
  let points = TabBarHost.slotPoints(bar.traitCollection)
  let state: TabImages
  if let existing = TabImages.attached(session) {
    guard applying || existing.points != points || existing.scale != scale else { return }
    state = existing
  } else {
    state = TabImages()
    objc_setAssociatedObject(
      session, Unmanaged.passUnretained(TabImages.key).toOpaque(), state,
      .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  state.points = points
  state.scale = scale
  var previous = state.requests
  for (index, spec) in items.enumerated() {
    let old = previous.removeValue(forKey: spec.node)
    let apply: (UIImage?) -> Void = { [weak bar, weak slot = slots[index], weak session] image in
      let icon = image ?? session?.symbolImage("photo", points: points)
      let title = spec.barTitle(for: icon)
      if #available(iOS 18, *) {
        guard let bar, bar.tabs.indices.contains(index) else { return }
        let tab = bar.tabs[index]
        if tab.image !== icon { tab.image = icon }
        if tab.title != title { tab.title = title }
      } else if let item = slot?.tabBarItem {
        if item.image !== icon { item.image = icon }
        if item.title != title { item.title = title }
      }
    }
    guard let id = scene.children(spec.node).first(where: { tabOwnsImage(session, scene, $0) }),
      let node = scene.node(id)
    else {
      if let old {
        old.release(session)
        state.requests[spec.node] = nil
        if spec.symbol == "photo" { apply(nil) }
      }
      continue
    }
    let source = session.currentImageSource(scene, id)
    let request: TabImage
    if let old, old.id == id, old.generation == node.generation, old.points == points,
      old.scale == scale, old.source.utf8.elementsEqual(source.utf8)
    {
      request = old
    } else {
      old?.release(session)
      state.requests[spec.node] = nil
      (session.views[id] as? SceneImageView)?.cancelImage()
      guard let url = URL(string: source) else {
        apply(nil)
        notifyImageFailedHook(session, id, node.generation, 0, source, nil)
        continue
      }
      request = TabImage(id, node.generation, source, url, points, scale)
      state.requests[spec.node] = request
    }
    request.apply = apply
    let paint: ExactScenePaint? = scene.row(id, .paint)
    let corners = (paint.map(paintRadii) ?? []).map {
      (min($0.0, points / 2), min($0.1, points / 2))
    }
    if !request.corners.elementsEqual(corners, by: ==) {
      request.corners = corners
      request.render()
    }
    request.apply(request.icon)
    if old !== request { request.load(session) }
  }
  for (key, old) in previous {
    old.release(session)
    state.requests[key] = nil
  }
}
