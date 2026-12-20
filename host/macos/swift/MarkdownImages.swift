import ImageIO

// TextKit edits one object character. Only the committed document contains the data URL.
private final class MacInlineImage: NSTextAttachment {
  let markdown: String
  let units: Int
  let png: Data?
  private init(_ cg: CGImage, caption: String, source: String, png: Data?) {
    self.units = source.utf16.count
    self.markdown = source
    self.png = png
    super.init(data: nil, ofType: nil)
    let scale = min(1, 360 / CGFloat(cg.width), 240 / CGFloat(cg.height))
    let size = NSSize(width: CGFloat(cg.width) * scale, height: CGFloat(cg.height) * scale)
    let picture = NSImage(cgImage: cg, size: size)
    picture.accessibilityDescription = caption.isEmpty ? "Image" : caption
    image = picture
    bounds = NSRect(origin: .zero, size: size)
  }
  required init?(coder: NSCoder) { return nil }
  override func attachmentBounds(
    for textContainer: NSTextContainer?, proposedLineFragment line: NSRect,
    glyphPosition position: NSPoint, characterIndex index: Int
  ) -> NSRect {
    guard line.width > 0, line.width < bounds.width else { return bounds }
    return NSRect(x: 0, y: 0, width: line.width, height: bounds.height * line.width / bounds.width)
  }
  // A pasted TIFF may be much larger than its displayed pixels. Normalize it once.
  static func read(_ data: Data, type: String, caption: String = "Image", original: String? = nil)
    -> MacInlineImage?
  {
    guard !data.isEmpty, data.count <= 16 * 1024 * 1024,
      let source = CGImageSourceCreateWithData(data as CFData, nil),
      CGImageSourceGetType(source) as String? == type,
      let info = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let width = info[kCGImagePropertyPixelWidth] as? Int,
      let height = info[kCGImagePropertyPixelHeight] as? Int,
      width > 0, height > 0, width <= 32_000_000 / height
    else { return nil }
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: min(1024, max(width, height)),
      kCGImageSourceShouldCacheImmediately: true,
    ]
    guard let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
      return nil
    }
    if let original {
      return MacInlineImage(
        cg, caption: caption, source: original, png: type == "public.png" ? data : nil)
    }
    let bytes = NSMutableData()
    guard let writer = CGImageDestinationCreateWithData(bytes, "public.png" as CFString, 1, nil)
    else { return nil }
    CGImageDestinationAddImage(writer, cg, nil)
    guard CGImageDestinationFinalize(writer) else { return nil }
    let markdown = "![Image](data:image/png;base64," + bytes.base64EncodedString() + ")"
    return MacInlineImage(cg, caption: caption, source: markdown, png: bytes as Data)
  }
}

private func remapImageSelection(_ selection: inout NSRange, _ old: NSRange, _ length: Int) {
  func move(_ offset: Int) -> Int {
    if offset <= old.location { return offset }
    return old.location + length + max(0, offset - NSMaxRange(old))
  }
  let start = move(selection.location)
  selection = NSRange(location: start, length: move(NSMaxRange(selection)) - start)
}

final class MacMarkdownArea: SceneTextAreaView {
  // AppKit may finish composing before it sends insertNewline for the same key.
  private(set) var editingKey: (marked: Bool, shifted: Bool)?
  override func keyDown(with event: NSEvent) {
    let saved = editingKey
    editingKey = (hasMarkedText(), event.modifierFlags.contains(.shift))
    defer { editingKey = saved }
    super.keyDown(with: event)
  }
  private func expanded(_ text: NSAttributedString, selection: inout NSRange) -> String {
    let all = NSRange(location: 0, length: text.length)
    guard text.containsAttachments(in: all) else { return text.string }
    let source = text.string as NSString
    var result = ""
    var cursor = 0
    var delta = 0
    text.enumerateAttribute(.attachment, in: all) { value, range, _ in
      guard let image = value as? MacInlineImage else { return }
      result += source.substring(with: NSRange(location: cursor, length: range.location - cursor))
      let target = NSRange(location: range.location + delta, length: range.length)
      result += image.markdown
      remapImageSelection(&selection, target, image.units)
      delta += image.units - 1
      cursor = NSMaxRange(range)
    }
    result += source.substring(from: cursor)
    return result
  }
  private static let inlineImagePattern = try! NSRegularExpression(
    pattern: #"!\[([^\[\]\r\n]*)\]\(data:image/(png|jpeg);base64,([A-Za-z0-9+/]+={0,2})\)"#)
  private func compacted(_ source: String, selection: inout NSRange, replacing: NSRange? = nil)
    -> NSAttributedString?
  {
    guard source.contains("](data:image/") else { return nil }
    let text = source as NSString
    let matches = Self.inlineImagePattern.matches(
      in: source, range: NSRange(location: 0, length: text.length))
    guard !matches.isEmpty else { return nil }
    // Check the image positions with the shared parser, without feeding it megabytes
    // of base64. Escaped syntax, inline code and fenced examples stay literal.
    let scan = NSMutableString(capacity: 0)
    if let replacing { scan.append((string as NSString).substring(to: replacing.location)) }
    var cursor = 0
    var offsets: [Int] = []
    for match in matches {
      scan.append(
        text.substring(with: NSRange(location: cursor, length: match.range.location - cursor)))
      offsets.append(scan.length + 2)
      scan.append("![i](image)")
      cursor = NSMaxRange(match.range)
    }
    scan.append(text.substring(from: cursor))
    if let replacing { scan.append((string as NSString).substring(from: NSMaxRange(replacing))) }
    guard let style = MacMarkdownStyle(scan as String, nil) else { return nil }
    let images = Set(style.spans.compactMap { $0.1 & 32 != 0 ? $0.0.location : nil })
    let result = NSMutableAttributedString()
    cursor = 0
    for (match, offset) in zip(matches, offsets) where images.contains(offset) {
      let payload = match.range(at: 3)
      guard payload.length <= 24 * 1024 * 1024,
        let content = Range(payload, in: source), let matchRange = Range(match.range, in: source),
        let bytes = Data(base64Encoded: String(source[content])),
        let image = MacInlineImage.read(
          bytes, type: "public." + text.substring(with: match.range(at: 2)),
          caption: text.substring(with: match.range(at: 1)),
          original: String(source[matchRange]))
      else { continue }
      let before = text.substring(
        with: NSRange(location: cursor, length: match.range.location - cursor))
      result.append(NSAttributedString(string: before, attributes: typingAttributes))
      remapImageSelection(
        &selection, NSRange(location: result.length, length: match.range.length), 1)
      result.append(NSAttributedString(attachment: image))
      cursor = NSMaxRange(match.range)
    }
    guard cursor > 0 else { return nil }
    result.append(
      NSAttributedString(string: text.substring(from: cursor), attributes: typingAttributes))
    return result
  }
  override func sourceForSelection(_ selection: inout NSRange) -> String {
    guard formatting != nil, let storage = textStorage else { return string }
    return expanded(storage, selection: &selection)
  }
  override func editorRange(forSourceRange range: NSRange) -> NSRange? {
    guard formatting != nil, let storage = textStorage else { return range }
    let all = NSRange(location: 0, length: storage.length)
    guard storage.containsAttachments(in: all) else { return range }
    var result = range
    var valid = true
    storage.enumerateAttribute(.attachment, in: all) { value, span, stop in
      guard let image = value as? MacInlineImage else { return }
      // Earlier images have already collapsed. A partial image has no editor range.
      let encoded = NSRange(location: span.location, length: image.units)
      let (encEnd, resEnd) = (NSMaxRange(encoded), NSMaxRange(result))
      if (result.location > encoded.location && result.location < encEnd)
        || (resEnd > encoded.location && resEnd < encEnd)
      {
        valid = false
        stop.pointee = true
        return
      }
      remapImageSelection(&result, encoded, span.length)
    }
    return valid ? result : nil
  }
  override var editSource: String {
    get { sourceForInsertion(at: 0).0 }
    set {
      var unused = NSRange()
      if formatting != nil, let text = compacted(newValue, selection: &unused) {
        textStorage?.setAttributedString(text)
      } else {
        string = newValue
      }
    }
  }
  func expandImages() {
    guard let storage = textStorage, string.contains("\u{FFFC}") else { return }
    var selection = selectedRange()
    let source = expanded(storage, selection: &selection)
    if source != string { changeMode(NSAttributedString(string: source), selection) }
  }
  func collapseImages() {
    var selection = selectedRange()
    guard let text = compacted(string, selection: &selection) else { return }
    changeMode(text, selection)
  }
  private func changeMode(_ text: NSAttributedString, _ selection: NSRange) {
    // Undo ranges refer to the previous representation of the attachments.
    breakUndoCoalescing()
    editorUndo.removeAllActions()
    writingValue = true
    textStorage?.setAttributedString(text)
    setSelectedRange(selection)
    writingValue = false
  }
  private var imageSelection: MacInlineImage? {
    let range = selectedRange()
    guard formatting != nil, range.length == 1 else { return nil }
    return textStorage?.attribute(.attachment, at: range.location, effectiveRange: nil)
      as? MacInlineImage
  }
  override var writablePasteboardTypes: [NSPasteboard.PasteboardType] {
    guard formatting != nil, selectedRanges.count == 1 else { return super.writablePasteboardTypes }
    let types: [NSPasteboard.PasteboardType] = [MacMarkdownPaste.markdown, .string, .html]
    return imageSelection?.png == nil ? types : [.png] + types
  }
  override func writeSelection(to board: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
    if type == .png, let png = imageSelection?.png { return board.setData(png, forType: .png) }
    if type == .html, let renderer = formatting as? MacMarkdownEditor,
      let selection = renderer.renderedSelection(selectedRange())
    {
      return board.setString(macMarkdownHTML(selection), forType: .html)
    }
    if type == .string || type == MacMarkdownPaste.markdown, formatting != nil,
      let storage = textStorage, selectedRanges.count == 1
    {
      var unused = NSRange()
      let text = storage.attributedSubstring(from: selectedRange())
      return board.setString(expanded(text, selection: &unused), forType: type)
    }
    return super.writeSelection(to: board, type: type)
  }
  override var readablePasteboardTypes: [NSPasteboard.PasteboardType] {
    let types = super.readablePasteboardTypes
    return formatting == nil
      ? types : [MacMarkdownPaste.markdown, .html, .rtf, .string, .png, .tiff] + types
  }
  override func readSelection(from board: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
    if formatting != nil, type == .png || type == .tiff {
      guard isEditable, !hasMarkedText(), let bytes = board.data(forType: type),
        let image = MacInlineImage.read(bytes, type: type.rawValue)
      else { return false }
      insertText(NSAttributedString(attachment: image), replacementRange: selectedRange())
      return true
    }
    if formatting != nil,
      type == MacMarkdownPaste.markdown || type == .html || type == .rtf || type == .string
    {
      guard isEditable, !hasMarkedText(), !writingValue,
        let source = MacMarkdownPaste.read(board, type: type)
      else { return false }
      breakUndoCoalescing()
      insertText(source, replacementRange: selectedRange())
      breakUndoCoalescing()
      return true
    }
    return super.readSelection(from: board, type: type)
  }
  override func insertText(_ value: Any, replacementRange: NSRange) {
    var unused = NSRange()
    let target = replacementRange.location == NSNotFound ? selectedRange() : replacementRange
    if formatting != nil, !hasMarkedText(), let source = value as? String,
      NSMaxRange(target) <= (textStorage?.length ?? 0),
      let text = compacted(source, selection: &unused, replacing: target)
    {
      super.insertText(text, replacementRange: replacementRange)
    } else {
      super.insertText(value, replacementRange: replacementRange)
    }
  }
}

@MainActor private func macMarkdownHTML(_ text: NSAttributedString) -> String {
  func appendEscaped(_ value: String, into out: inout String, newlines: Bool) {
    let u = value.utf8
    var (start, i) = (u.startIndex, u.startIndex)
    while i < u.endIndex {
      let rep: String? =
        switch u[i] {
        case 0x26: "&amp;"
        case 0x3C: "&lt;"
        case 0x3E: "&gt;"
        case 0x22: "&quot;"
        case 0x0A where newlines: "<br>"
        default: nil
        }
      if let rep {
        if start < i { out.append(contentsOf: value[start..<i]) }
        out.append(rep)
        u.formIndex(after: &i)
        start = i
      } else {
        u.formIndex(after: &i)
      }
    }
    if start < u.endIndex { out.append(contentsOf: value[start..<u.endIndex]) }
  }
  var html = ""
  html.reserveCapacity(text.length + 128)
  html.append("<meta charset=\"utf-8\"><div style=\"white-space:pre-wrap\">")
  let (source, fm) = (text.string as NSString, NSFontManager.shared)
  var fontFlags: [ObjectIdentifier: UInt8] = [:]
  let tags = [("<code>", "</code>"), ("<strong>", "</strong>"), ("<em>", "</em>"), ("<s>", "</s>")]
  text.enumerateAttributes(in: NSRange(location: 0, length: text.length)) { attributes, range, _ in
    if attributes[.foregroundColor] as? NSColor == .clear { return }
    let link = attributes[.link] as? URL
    if let link {
      html.append("<a href=\"")
      appendEscaped(link.absoluteString, into: &html, newlines: false)
      html.append("\">")
    }
    if let image = attributes[.attachment] as? MacInlineImage,
      let marker = image.markdown.range(of: "](data:image/")
    {
      html.append("<img alt=\"")
      appendEscaped(image.image?.accessibilityDescription ?? "Image", into: &html, newlines: false)
      html.append("\" src=\"")
      html.append(contentsOf: image.markdown[marker.lowerBound...].dropFirst(2).dropLast())
      html.append("\">")
    } else {
      var flags: UInt8 = attributes[.strikethroughStyle] != nil ? 8 : 0
      if let face = attributes[.font] as? NSFont {
        let key = ObjectIdentifier(face)
        if let cached = fontFlags[key] {
          flags |= cached
        } else {
          let t = fm.traits(of: face)
          let f: UInt8 =
            (face.isFixedPitch ? 1 : 0) | (t.contains(.boldFontMask) ? 2 : 0)
            | (t.contains(.italicFontMask) ? 4 : 0)
          fontFlags[key] = f
          flags |= f
        }
      }
      for bit in (0..<4).reversed() where flags & (1 << bit) != 0 { html.append(tags[bit].0) }
      appendEscaped(source.substring(with: range), into: &html, newlines: true)
      for bit in 0..<4 where flags & (1 << bit) != 0 { html.append(tags[bit].1) }
    }
    if link != nil { html.append("</a>") }
  }
  html.append("</div>")
  return html
}
