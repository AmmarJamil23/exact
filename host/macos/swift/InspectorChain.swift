import AppKit

// A column belongs to a split inside the document. It has no presenting window.
@MainActor private func reportColumn(
  _ sample: SheetSource.Sample, _ handle: UnsafeMutableRawPointer, _ id: ExactContentOwnerId,
  _ report: UnsafePointer<ExactOwnerSample>
) -> Int32 {
  let window = sample.window
  guard let frames = window.frames else { return -1 }
  func band(_ relation: UInt32, _ frame: CGRect, _ edges: ExactSafeAreaInsets, kinds: UInt16 = 0)
    -> ExactNativeBand
  {
    var value = ExactNativeBand()
    value.relation = relation
    value.kinds = kinds
    value.available = 1
    value.frame = ExactSegmentRect(
      x: Float(frame.minX), y: Float(frame.minY), width: Float(frame.width),
      height: Float(frame.height))
    value.insets = edges
    return value
  }
  var chain = [
    band(0, frames.session, report.pointee.safe_area, kinds: 8),
    band(0, sample.parent, window.edges(sample.parentSafe), kinds: 4),
    band(2, sample.session, window.edges(sample.sessionSafe)),
    band(3, frames.content, window.edges(frames.safe)),
    band(4, frames.content, window.edges(frames.safe)),
    band(6, frames.content, window.edges(window.content)),
    band(7, frames.display, window.edges(window.screen)),
  ]
  if window.content == nil { chain[5].available = 0 }
  if window.screen == nil { chain[6].available = 0 }
  return chain.withUnsafeBufferPointer {
    exact_session_update_controller_chain(
      handle, id, report, 0, 0, nil, nil, $0.baseAddress, $0.count)
  }
}
