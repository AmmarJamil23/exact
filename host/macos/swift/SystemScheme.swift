import AppKit

extension WindowSource {
  // An application override hides the system value until it is cleared.
  // Exact's own overrides apply only to windows and their descendants.
  func followSystem(_ view: SessionView) {
    scheme = NSApp.observe(\.effectiveAppearance, options: .initial) {
      [weak self, weak view] app, _ in
      MainActor.assumeIsolated {
        guard app.appearance == nil, let self else { return }
        let next = app.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
        guard self.dark != next else { return }
        self.dark = next
        view?.needsLayout = true
      }
    }
  }
}
