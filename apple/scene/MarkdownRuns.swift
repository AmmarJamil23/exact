import Foundation

// Check coverage before either reader applies a single range to the displayed string.
func markdownRuns(
  _ wire: String, _ length: Int, _ refuse: (String) -> Void
) -> [ExactSceneMarkdownRun] {
  guard !wire.isEmpty else { return [] }
  let width = MemoryLayout<ExactSceneMarkdownRun>.stride
  guard let data = Data(base64Encoded: wire), data.count.isMultiple(of: width) else {
    refuse("Invalid Markdown run data")
    return []
  }
  var result: [ExactSceneMarkdownRun] = []
  var remaining = length
  for offset in stride(from: 0, to: data.count, by: width) {
    let span = data.withUnsafeBytes {
      $0.loadUnaligned(fromByteOffset: offset, as: ExactSceneMarkdownRun.self)
    }
    let size = CGFloat(span.size)
    let length = Int(span.length)
    guard length > 0, length <= remaining, size.isFinite, size >= 1 else {
      refuse("Invalid Markdown run length or font size")
      return []
    }
    result.append(span)
    remaining -= length
  }
  guard remaining == 0 else {
    refuse("Markdown runs do not cover the displayed text")
    return []
  }
  return result
}
