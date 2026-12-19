@MainActor func macMarkdownRuns(
  _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32, _ text: String,
  _ fonts: inout MacUpdateFonts
) -> [MacMarkdownSpan] {
  let wire = snapshot.sideText(id, .markdownruns)
  return markdownRuns(wire, text.utf16.count, host.presentRefusal).map { span in
    let size = CGFloat(span.size)
    let font =
      resolveMacCustomFont(host, span.family, size, span.weight, span.slant, span.numeric)
      ?? fonts.resolve(
        size: size, weight: span.weight, slant: span.slant, numeric: span.numeric,
        family: span.family)
    return (Int(span.length), font, span.decoration)
  }
}
