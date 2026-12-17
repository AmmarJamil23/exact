import AppKit
import Foundation

final class Revision: SceneRevision {
  let raw: UnsafeMutableRawPointer
  var header: ExactSceneHeader { exact_revision_header(raw).pointee }
  init(_ raw: UnsafeMutableRawPointer) { self.raw = raw }
  deinit { exact_revision_release(raw) }
  func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? {
    exact_revision_rows(raw, array.rawValue, &count)
  }
}

#if CAPTURED_SHOWN
  final class ShownAuthority {
    let raw: OpaquePointer
    init(_ raw: OpaquePointer) { self.raw = raw }
    deinit { exact_shown_identity_release(raw) }
  }
#endif

final class Snapshot {
  #if CAPTURED_SHOWN
    var authority: ShownAuthority?
  #endif
  private(set) var snapAreas = SnapAreas()
  private var hiddenRoots = Set<UInt32>()
  var hasHiddenRoots: Bool { !hiddenRoots.isEmpty }
  let raw = exact_snapshot_create()!
  deinit { exact_snapshot_free(raw) }

  func firstChild(_ id: UInt32) -> UInt32? {
    var count = 0
    guard let ptr = exact_snapshot_children(raw, id, &count), count > 0 else { return nil }
    return ptr.pointee
  }

  func isAccessibilityHidden(_ id: UInt32) -> Bool {
    inert(id) || hiddenByAuthor(id)
  }

  func hiddenByAuthor(_ id: UInt32) -> Bool {
    guard hasHiddenRoots else { return false }
    var at = Int64(id)
    while at >= 0 {
      let cur = UInt32(at)
      if hiddenRoots.contains(cur) { return true }
      at = parent(cur)
    }
    return false
  }

  func tier(_ n: ExactSceneNode) -> SceneTier {
    // A native caption has a single accessible face. Child views would expose
    // its title twice or report a competing size for its image.
    if n.width == 0, n.height == 0, n.kind == SceneKind.text.rawValue || isImageSceneKind(n.kind) {
      var at = parent(n.node)
      while let owner = UInt32(exactly: at), let ancestor = node(owner) {
        if ancestor.kind == SceneKind.button.rawValue { return .nothing }
        if ancestor.width > 0 || ancestor.height > 0 { break }
        at = parent(owner)
      }
    }
    let base = n.tier { table in
      guard let ptr = exact_snapshot_row(raw, table.rawValue, UInt64(n.node)) else {
        return false
      }
      if table == .paintorder {
        let r = ptr.assumingMemoryBound(to: ExactScenePaintOrder.self).pointee
        return r.rank != 1 || r.isolated != 0
      }
      return true
    }
    if base != .view && n.kind == SceneKind.box.rawValue {
      if MacHeaderFace.pins(n) || role(n.node) == .listbox { return .view }
      if macTabContainer(self, n.node) || macHasTitle(self, n.node) || appContextTarget(self, n)
        || macHasPointerTarget(self, n.node)
      {
        return .view
      }
    }
    return base
  }

  // Return the subtrees whose surviving views may inherit different accessibility.
  func apply(_ revision: Revision) throws -> [UInt32] {
    guard exact_snapshot_apply(raw, revision.raw) else {
      throw NSError(domain: stringBytes { exact_snapshot_error(raw, $0) }, code: 1)
    }
    snapAreas.apply(revision)
    let whole = revision.header.whole != 0
    var changed: [UInt32] = []
    if whole {
      hiddenRoots.removeAll()
    } else if hasHiddenRoots {
      for removal in revision.removals
      where removal.table == SceneTable.authored.rawValue
        || removal.table == SceneTable.node.rawValue
      {
        let id = UInt32(truncatingIfNeeded: removal.key)
        if hiddenRoots.remove(id) != nil { changed.append(id) }
      }
    }
    for role in revision.roles {
      if role.state & (1 << 4) != 0 {
        if hiddenRoots.insert(role.node).inserted && !whole { changed.append(role.node) }
      } else if hiddenRoots.remove(role.node) != nil {
        changed.append(role.node)
      }
    }
    return changed
  }
}
