import AppKit

private struct WindowSample: Equatable {
  var content: SIMD4<Float>?
  var screen: SIMD4<Float>?
  var frames: Frames?

  struct Frames: Equatable {
    let session: CGRect
    let content: CGRect
    let display: CGRect
    let safe: SIMD4<Float>
  }

  func report(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets
  ) -> Int32 {
    func edges(_ value: SIMD4<Float>?) -> ExactSafeAreaInsets {
      let v = value ?? .zero
      return ExactSafeAreaInsets(top: v.x, right: v.y, bottom: v.z, left: v.w)
    }
    func submit(_ frames: UnsafePointer<ExactWindowFrames>?) -> Int32 {
      reportWindowInsets(
        session, width, height, font, insets, content != nil, edges(content), screen != nil,
        edges(screen), frames)
    }
    guard let frames else { return submit(nil) }
    func rect(_ r: CGRect) -> ExactWindowRect {
      ExactWindowRect(
        x: Float(r.minX), y: Float(r.minY), width: Float(r.width), height: Float(r.height))
    }
    var sample = ExactWindowFrames(
      session: rect(frames.session), content: rect(frames.content),
      display: rect(frames.display), content_safe: edges(frames.safe))
    return submit(&sample)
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
    if readsNativeChain {
      center.addObserver(
        self, selector: #selector(changed), name: NSWindow.didMoveNotification, object: window)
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
    if readsNativeChain, let content = window.contentView {
      func topDown(_ rect: CGRect) -> CGRect {
        CGRect(
          x: rect.minX, y: window.frame.height - rect.maxY, width: rect.width, height: rect.height)
      }
      let safe = content.safeAreaInsets
      result.frames = WindowSample.Frames(
        session: topDown(host.convert(host.bounds, to: nil)),
        content: topDown(content.convert(content.bounds, to: nil)),
        display: window.screen.map { topDown(window.convertFromScreen($0.frame)) } ?? .zero,
        safe: SIMD4(Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left)))
    }
    if readsScreen, let display = window.screen {
      let safe = display.safeAreaInsets
      result.screen = SIMD4(
        Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
    }
    return result
  }
}
