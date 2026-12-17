import Dispatch
import os  // https://developer.apple.com/documentation/os/osallocatedunfairlock

final class OriginWake: Sendable {
  private let pending = OSAllocatedUnfairLock(
    initialState: (current: 0, queued: false, wanted: nil as Int?))
  private let drain: @MainActor @Sendable (Int) -> Void
  init(_ drain: @escaping @MainActor @Sendable (Int) -> Void) { self.drain = drain }
  func advance() -> Int {
    pending.withLock {
      $0.current += 1
      return $0.current
    }
  }
  // https://developer.apple.com/documentation/dispatch/dispatchqueue/main
  func signal(_ attempt: Int) {
    let enqueue = pending.withLock {
      guard $0.current == attempt else { return false }
      $0.wanted = attempt
      guard !$0.queued else { return false }
      $0.queued = true
      return true
    }
    guard enqueue else { return }
    DispatchQueue.main.async {
      let attempt = self.pending.withLock { state -> Int? in
        state.queued = false
        return state.wanted == state.current ? state.current : nil
      }
      if let attempt { self.drain(attempt) }
    }
  }
}
