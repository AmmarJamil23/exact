import AppKit

@MainActor func dialogPane(_ host: SessionView, _ opening: MacDialogOpening, _ frame: NSRect)
  -> NSView
{
  let pane = AppRoutePane(frame: frame)
  let id = ExactContentOwnerId(node: opening.node, generation: opening.generation)
  pane.dialog = true
  host.routeOwners.mounts[id.node] = .init(generation: id.generation, pane: pane)
  let observation = pane.observe(\.safeAreaInsets) { view, _ in view.needsLayout = true }
  var queued = false
  pane.onLayout = { [weak host, weak pane] in
    guard !queued else { return }
    queued = true
    DispatchQueue.main.async { [weak host, weak pane] in
      queued = false
      guard let host, let pane, host.routeOwners.pane(id.node, id.generation) === pane else {
        return
      }
      host.reportRoute(id, content: pane)
    }
  }
  opening.detach = { [weak host, weak pane] in
    observation.invalidate()
    guard let host, let pane, host.routeOwners.pane(id.node, id.generation) === pane else { return }
    pane.onLayout = nil
    host.routeOwners.mounts[id.node] = nil
    host.routeOwners.stopMeasuring(id)
    // Close can run during scene application. A reopen may already own the same node.
    DispatchQueue.main.async { [weak host] in
      guard let host, host.routeOwners.pane(id.node, id.generation) == nil else { return }
      if let snapshot = host.snapshot { host.routeOwners.retainMounted(snapshot) }
      host.reportRoute(id, content: nil)
    }
  }
  return pane
}
