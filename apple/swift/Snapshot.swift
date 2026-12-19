import Foundation

extension Revision {
  var tableMask: UInt64 { sceneTableMask(exact_revision_header(raw).pointee.tables) }
}
extension Snapshot {
  func apply(_ revision: Revision) throws { try applyRows(revision) }
  var nodes: [ExactSceneNode] {
    sceneNodes({ exact_snapshot_all(raw, $0) }, { exact_snapshot_node(raw, $0) })
  }
  #if APPEARANCE
    func tier(_ n: ExactSceneNode) -> SceneTier {
      if n.flags & SceneFlag.stickyTopHeader != 0 || n.tier == .view { return .view }
      let base = n.tier(activeTables: sceneLiveTables(exact_snapshot_header(raw)!)) {
        exact_snapshot_row(raw, $0.rawValue, UInt64(n.node))
      }
      guard base != .view, n.kind == SceneKind.box.rawValue, let c = node(parent(n.node)) else {
        return base
      }
      return c.flags & SceneFlag.scrolls != 0 ? .view : base
    }
  #endif
  func updateGrid(_ revision: Revision, _ scale: CGFloat, _ geometry: inout [UInt32]) {
    var count = 0
    let changed = geometry.withUnsafeBufferPointer {
      exact_snapshot_grid_update(raw, revision.raw, scale, $0.baseAddress, $0.count, &count)
    }
    if count > 0 { geometry.append(contentsOf: UnsafeBufferPointer(start: changed, count: count)) }
  }
  func pixelRect(_ box: CGRect, in parent: Int64) -> CGRect {
    let r = exact_snapshot_pixel_rect(
      raw, parent, .init(x: box.minX, y: box.minY, width: box.width, height: box.height))
    return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
  }
}
