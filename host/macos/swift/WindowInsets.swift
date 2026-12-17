import AppKit

private struct WindowSample: Equatable {
  var content: SIMD4<Float>?
  var screen: SIMD4<Float>?

  func report(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets
  ) -> Int32 {
    func edges(_ value: SIMD4<Float>?) -> ExactSafeAreaInsets {
      let v = value ?? .zero
      return ExactSafeAreaInsets(top: v.x, right: v.y, bottom: v.z, left: v.w)
    }
    return reportWindowInsets(
      session, width, height, font, insets, content != nil, edges(content), screen != nil,
      edges(screen))
  }
}

@MainActor
private final class WindowSource: NSObject {
  private weak var window: NSWindow?
  private weak var view: SessionView?
  private var observation: NSKeyValueObservation?

  @objc private func changed(_ notification: Notification) {
    view?.needsLayout = true
  }

  private func observe(_ host: SessionView) {
    view = host
    window = host.window
    observation = nil
    let center = NotificationCenter.default
    center.removeObserver(self)
    guard let window else { return }
    if readsWindowContent {
      observation = window.observe(\.contentLayoutRect) { [weak host] _, _ in
        host?.needsLayout = true
      }
    }
    if readsScreen {
      center.addObserver(
        self, selector: #selector(changed), name: NSWindow.didChangeScreenNotification,
        object: window)
      center.addObserver(
        self, selector: #selector(changed),
        name: NSApplication.didChangeScreenParametersNotification, object: nil)
    }
  }

  func sample(_ host: SessionView) -> WindowSample {
    if window !== host.window { observe(host) }
    var result = WindowSample()
    guard let window else { return result }
    if readsWindowContent, let content = window.contentView {
      let bounds = content.bounds
      let rect = content.convert(window.contentLayoutRect, from: nil)
      let low = max(0, rect.minY - bounds.minY)
      let high = max(0, bounds.maxY - rect.maxY)
      result.content = SIMD4(
        Float(content.isFlipped ? low : high), Float(max(0, bounds.maxX - rect.maxX)),
        Float(content.isFlipped ? high : low), Float(max(0, rect.minX - bounds.minX)))
    }
    if readsScreen, let display = window.screen {
      let safe = display.safeAreaInsets
      result.screen = SIMD4(
        Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
    }
    return result
  }
}
