import AppKit

@MainActor final class MacHistoryInput {
  private final class Swipe {
    var last: CGFloat?
    let back: Bool
    let send: (String) -> Void

    init(_ back: Bool, _ send: @escaping (String) -> Void) {
      self.back = back
      self.send = send
    }

    func report(_ phase: String, _ amount: CGFloat) {
      if last == nil && phase != "began" { report("began", amount) }
      if phase == "changed" && last == amount { return }
      last = amount
      send("\(amount),\(phase),\(back ? "back" : "forward")")
    }
  }

  private var active: Swipe?

  func cancel() {
    let previous = active
    active = nil
    previous?.report("cancelled", 0)
  }

  func begin(_ event: NSEvent, _ send: @escaping (String) -> Void) -> Bool {
    guard event.hasPreciseScrollingDeltas, NSEvent.isSwipeTrackingFromScrollEventsEnabled,
      event.phase == .began || event.phase == .changed
    else { return false }
    let swipe = Swipe(event.scrollingDeltaX > 0, send)
    active = swipe
    event.trackSwipeEvent(
      options: [.lockDirection, .clampGestureAmount],
      dampenAmountThresholdMin: swipe.back ? 0 : -1, max: swipe.back ? 1 : 0
    ) { [weak self] amount, phase, complete, stop in
      guard let self, self.active === swipe else {
        stop.pointee = true
        return
      }
      // AppKit keeps sending animation frames after the physical release.
      let progress = max(0, min(1, swipe.back ? amount : -amount))
      if phase == .cancelled || phase == .ended || complete {
        self.active = nil
        swipe.report(phase == .ended && progress > 0 ? "ended" : "cancelled", progress)
      } else if phase == .began {
        swipe.report("began", progress)
      } else if phase == .changed {
        swipe.report("changed", progress)
      }
    }
    return true
  }
}
