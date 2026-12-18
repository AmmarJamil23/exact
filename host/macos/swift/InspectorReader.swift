// A sheet can be sized to the whole window before the split gets its column.
// Keep only travel that AppKit removed from the named inspector list.
struct MacInspectorReader {
  private var held: (visit: UInt64, generation: UInt32, distance: CGFloat)?

  @MainActor mutating func beforeResize(
    _ scroll: SceneScrollView, document: CGSize, pane: CGSize?
  ) -> CGFloat? {
    guard let pane, pane.width != scroll.bounds.width else {
      if held != nil && document != scroll.flippedDoc.frame.size { held = nil }
      return nil
    }
    let prior = held
    held = nil
    let clip = scroll.contentView
    let distance = clip.scrollPosition.y
    guard !scroll.isLiveScrolling, prior != nil || distance > 0,
      let snapshot = scroll.host?.snapshot,
      let entry = snapshot.entries.first(where: { entry in
        guard entry.presentation == ScenePresentation.inspector.rawValue || entry.modal_group != 0,
          let chrome: ExactSceneChrome = snapshot.row(entry.node, .chrome)
        else { return false }
        return chrome.scroll == scroll.nodeId
      }),
      let generation = snapshot.node(scroll.nodeId)?.generation
    else { return nil }
    let limit = clip.scrollRange.height
    let saved =
      prior?.visit == entry.visit && prior?.generation == generation && abs(distance - limit) < 0.5
      ? prior?.distance : nil
    if entry.presentation == ScenePresentation.inspector.rawValue {
      let y = saved ?? min(distance, limit)
      if y > 0 { held = (entry.visit, generation, y) }
    }
    return saved
  }

  @MainActor mutating func afterResize(_ clip: NSClipView) {
    guard let held else { return }
    let limit = clip.scrollRange.height
    if held.distance <= limit + 0.5 || abs(clip.scrollPosition.y - limit) > 0.5 {
      self.held = nil
    }
  }
}
