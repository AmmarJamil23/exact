import UIKit

@MainActor
func markdownLabel(
  _ host: SessionView, _ id: UInt32, _ base: [NSAttributedString.Key: Any],
  _ attributes: (UIFont) -> [NSAttributedString.Key: Any]
) -> NSAttributedString? {
  guard let snapshot = host.snapshot else { return nil }
  let wire = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.markdownruns.rawValue, UInt64(id), $0)
  }
  guard !wire.isEmpty else { return nil }
  let result = NSMutableAttributedString(string: snapshot.text(id), attributes: base)
  var start = 0
  for span in markdownRuns(wire, result.length, host.refuse) {
    var style = ExactSceneResolvedStyle()
    (style.size, style.weight, style.family) = (span.size, span.weight, span.family)
    (style.slant, style.numeric) = (span.slant, span.numeric)
    let font = MeasurementFont(style, UnsafeBufferPointer(start: nil, count: 0)).resolve()
    let range = NSRange(location: start, length: Int(span.length))
    result.addAttributes(attributes(font), range: range)
    result.addAttributes(textDecoration(span.decoration), range: range)
    start += range.length
  }
  return result
}
