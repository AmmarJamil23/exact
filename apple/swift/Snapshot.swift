import Foundation

final class Revision: SceneRevision {
  let raw: UnsafeMutableRawPointer
  var header: ExactSceneHeader { exact_revision_header(raw).pointee }
  init(_ raw: UnsafeMutableRawPointer) { self.raw = raw }
  #if CANVAS
    private var combined: CanvasFrame?
    convenience init(_ frame: CanvasFrame) {
      self.init(frame.scene)
      combined = frame
    }
    deinit { if combined == nil { exact_revision_release(raw) } }
  #else
    deinit { exact_revision_release(raw) }
  #endif
  func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? {
    exact_revision_rows(raw, array.rawValue, &count)
  }
}
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
  final class ShownAuthority {
    let raw: OpaquePointer
    init(_ raw: OpaquePointer) { self.raw = raw }
    deinit {
      #if CANVAS_FIELD_EVENTS
        exact_canvas_shown_identity_release(raw)
      #else
        exact_shown_identity_release(raw)
      #endif
    }
    #if HREFS || ALERTS || CANVAS_FIELD_EVENTS
      func same(as other: ShownAuthority) -> Bool {
        #if CANVAS_FIELD_EVENTS
          exact_canvas_shown_identity_same(raw, other.raw)
        #else
          exact_shown_identity_same(raw, other.raw)
        #endif
      }
    #endif
  }
  struct ShownTarget {
    var target: ExactSceneTarget
    let authority: ShownAuthority
  }
#endif
final class Snapshot {
  #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    var authority: ShownAuthority?
    func shown(_ target: ExactSceneTarget) -> ShownTarget? {
      authority.map { ShownTarget(target: target, authority: $0) }
    }
  #endif
  let raw = exact_snapshot_create()!
  var nodes: [ExactSceneNode] { all.compactMap { node($0) } }
  #if APPEARANCE
    func tier(_ n: ExactSceneNode) -> SceneTier {
      if n.flags & SceneFlag.stickyTopHeader != 0 { return .view }
      let base = n.tier { table in
        guard let ptr = exact_snapshot_row(raw, table.rawValue, UInt64(n.node)) else {
          return false
        }
        if table == .paintorder {
          let row = ptr.assumingMemoryBound(to: ExactScenePaintOrder.self).pointee
          return row.rank != 1 || row.isolated != 0
        }
        return true
      }
      if base != .view && n.kind == SceneKind.box.rawValue {
        let p = parent(n.node)
        if p >= 0, let pn = node(p), pn.flags & SceneFlag.scrolls != 0 {
          return .view
        }
      }
      return base
    }
  #endif
  #if SNAP
    private(set) var snapAreas = SnapAreas()
    private func updateSnapAreas(_ revision: Revision) { snapAreas.apply(revision) }
  #else
    @inline(__always) private func updateSnapAreas(_ revision: Revision) {}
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
      raw, parent,
      ExactPixelRect(x: box.origin.x, y: box.origin.y, width: box.width, height: box.height))
    return CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
  }
  func apply(_ revision: Revision) throws {
    guard exact_snapshot_apply(raw, revision.raw) else {
      throw NSError(domain: stringBytes { exact_snapshot_error(raw, $0) }, code: 1)
    }
    updateSnapAreas(revision)
  }
  #if DEVELOPMENT && COLOUR_SCOPES
    func applyMeasuring(_ revision: Revision, _ work: inout [Int]) throws {
      guard exact_snapshot_apply_measured(raw, revision.raw, &work) else {
        throw NSError(domain: stringBytes { exact_snapshot_error(raw, $0) }, code: 1)
      }
      updateSnapAreas(revision)
    }
  #endif
  deinit { exact_snapshot_free(raw) }
}
