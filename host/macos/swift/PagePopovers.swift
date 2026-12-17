import AppKit

private final class MacPagePopover: NSView {}

func macPopoverContent(_ host: SessionView, _ content: NSView, _ anchor: NSView) -> NSView {
  MainActor.assumeIsolated {
    guard anchor.window === host.window else { return content }
    let size = content.frame.size
    let container = MacPagePopover(frame: NSRect(origin: .zero, size: host.pageZoom.points(size)))
    container.setBoundsSize(size)
    content.setFrameOrigin(.zero)
    container.addSubview(content)
    return container
  }
}

@MainActor func zoomMacPresentations(_ host: SessionView) {
  guard let owner = host.popoverHostStorage as? MacPopoverHost else { return }
  for pop in owner.popovers.values {
    guard let container = pop.contentViewController?.view as? MacPagePopover else { continue }
    let size = container.bounds.size
    pop.contentSize = host.pageZoom.points(size)
    container.setBoundsSize(size)
  }
}
