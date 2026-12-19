private func macMarkdownURL(_ href: String) -> URL? {
  guard let url = URL(string: href), let scheme = url.scheme?.lowercased(),
    ["$schemes"].contains(scheme)
  else { return nil }
  return url
}

private struct MacMarkdownStyle: Sendable {
  let paragraphs: [[Int]]
  let spans: [(NSRange, Int, String)]
  let hidden: [[Int]]
  let dividers: [NSRange]

  init?(_ source: String, _ selection: NSRange?) {
    guard let result = runMarkdown(source, selection),
      let paragraphs = result["p"] as? [[Int]], let spans = result["s"] as? [[Any]],
      let hidden = result["h"] as? [[Int]], let replacements = result["r"] as? [[Any]]
    else { return nil }
    self.paragraphs = paragraphs
    self.hidden = hidden
    func run(_ row: [Any]) -> (NSRange, Int, String)? {
      guard row.count == 4, let start = row[0] as? Int, let end = row[1] as? Int,
        start < end, let flags = row[2] as? Int, let href = row[3] as? String
      else { return nil }
      return (NSRange(start..<end), flags, href)
    }
    self.spans = spans.compactMap(run)
    dividers = replacements.lazy.compactMap(run).filter { $0.1 == 3 }.map { $0.0 }
  }
}

final class MacMarkdownDivider: NSTextLayoutFragment {
  static let marker = NSAttributedString.Key("ExactMarkdownDivider")

  // TextKit sizes the fragment to the dashes. Reserve ink across the column.
  private var line: CGRect {
    guard let container = textLayoutManager?.textContainer else { return .zero }
    let frame = layoutFragmentFrame
    let padding = container.lineFragmentPadding
    return CGRect(
      x: padding - frame.minX, y: floor(frame.height / 2),
      width: max(0, container.size.width - 2 * padding), height: 1)
  }

  override var renderingSurfaceBounds: CGRect { super.renderingSurfaceBounds.union(line) }

  override func draw(at point: CGPoint, in context: CGContext) {
    context.saveGState()
    context.setFillColor(NSColor.separatorColor.cgColor)
    context.fill(line.offsetBy(dx: point.x, dy: point.y))
    context.restoreGState()
  }
}

func macMarkdownCommand(_ key: String) -> String? {
  switch key {
  case "b": return "bold"
  case "i": return "italic"
  case "k": return "link"
  default: return nil
  }
}

func macEditsMarkdown(_ editor: NSTextView?) -> Bool {
  editor?.isEditable == true && (editor as? SceneTextAreaView)?.formatting != nil
}

@MainActor final class MacMarkdownEditor: NSObject, SceneAreaFormatting, NSTextLayoutManagerDelegate
{
  private weak var area: SceneTextAreaView?
  private var font: NSFont
  private var color: NSColor
  private var paragraphs = false
  private var pending = false
  private var generation = 0
  private var paragraph: NSRange?
  private var presented: (String, MacMarkdownStyle)?

  private init(_ area: SceneTextAreaView, _ font: NSFont, _ color: NSColor) {
    self.area = area
    self.font = font
    self.color = color
  }

  static func configure(
    _ area: SceneTextAreaView, _ font: NSFont, _ color: NSColor, enabled: Bool,
    paragraphs: Bool = false
  ) {
    // A binding can change the editor mode without moving the first responder.
    defer {
      if area.window?.firstResponder === area, let window = area.host?.window as? ExactWindow {
        syncAppEditorKeys(window)
      }
    }
    let current = area.formatting as? MacMarkdownEditor
    if enabled, let current {
      current.paragraphs = paragraphs
      if current.font != font || current.color != color {
        current.font = font
        current.color = color
        // Appearance changes must repaint the same frame, even before the parser runs again.
        if !area.hasMarkedText(), let (source, style) = current.presented,
          source.utf8.elementsEqual(area.string.utf8)
        {
          current.apply(style, to: area)
        } else {
          current.refresh()
        }
      }
      return
    }
    if current != nil {
      (area as? MacMarkdownArea)?.expandImages()
      area.textLayoutManager?.delegate = nil
      area.delegate = nil
      area.formatting = nil
      let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
      if let storage = area.textStorage {
        storage.setAttributes(base, range: NSRange(location: 0, length: storage.length))
      }
      area.typingAttributes = base
    }
    if area.font != font { area.font = font }
    if area.textColor != color { area.textColor = color }
    if enabled {
      let editor = MacMarkdownEditor(area, font, color)
      editor.paragraphs = paragraphs
      area.formatting = editor
      (area as? MacMarkdownArea)?.collapseImages()
      area.delegate = editor
      area.textLayoutManager?.delegate = editor
      editor.refresh()
    }
  }

  nonisolated func textLayoutManager(
    _ manager: NSTextLayoutManager, textLayoutFragmentFor location: any NSTextLocation,
    in element: NSTextElement
  ) -> NSTextLayoutFragment {
    if let text = (element as? NSTextParagraph)?.attributedString, text.length > 0,
      text.attribute(MacMarkdownDivider.marker, at: 0, effectiveRange: nil) != nil
    {
      return MacMarkdownDivider(textElement: element, range: element.elementRange)
    }
    return NSTextLayoutFragment(textElement: element, range: element.elementRange)
  }

  private func selection(_ area: SceneTextAreaView) -> NSRange? {
    area.isEditable && area.window?.firstResponder === area ? area.selectedRange() : nil
  }

  func textViewDidChangeSelection(_ notification: Notification) {
    guard let area, !area.hasMarkedText(), !area.writingValue else { return }
    let next = selection(area).map { (area.string as NSString).paragraphRange(for: $0) }
    if next != paragraph { refresh() }
  }

  // Coalesce typing and selection notifications. Keep only one parser job in flight.
  func refresh() {
    generation &+= 1
    guard !pending else { return }
    pending = true
    Task { @MainActor [weak self] in
      guard let self else { return }
      defer { self.pending = false }
      while let area = self.area, area.formatting === self, !area.hasMarkedText() {
        let version = self.generation
        let source = area.string
        let selection = self.selection(area)
        self.paragraph = selection.map { (source as NSString).paragraphRange(for: $0) }
        let result = await Task.detached(priority: .userInitiated) {
          MacMarkdownStyle(source, selection)
        }.value
        guard area.formatting === self, !area.hasMarkedText(), let style = result else { return }
        if version != self.generation || !source.utf8.elementsEqual(area.string.utf8) { continue }
        self.presented = (source, style)
        self.apply(style, to: area)
        return
      }
    }
  }

  private func apply(_ style: MacMarkdownStyle, to area: SceneTextAreaView) {
    guard let storage = area.textStorage else { return }
    paint(style, storage)
    area.typingAttributes = [.font: font, .foregroundColor: color]
  }

  func renderedSelection(_ range: NSRange) -> NSAttributedString? {
    guard let storage = area?.textStorage,
      let style = MacMarkdownStyle(storage.string, nil)
    else { return nil }
    let copy = NSMutableAttributedString(attributedString: storage)
    paint(style, copy)
    return copy.attributedSubstring(from: range)
  }

  private static let hiddenAttributes: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 0.01), .foregroundColor: NSColor.clear,
  ]

  private func paint(_ style: MacMarkdownStyle, _ storage: NSMutableAttributedString) {
    let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
    let mono = NSFont.monospacedSystemFont(ofSize: font.pointSize, weight: .regular)
    let secondary = NSColor.secondaryLabelColor
    let fm = NSFontManager.shared
    var headings: [Int: NSFont] = [:]
    struct Variant: Hashable {
      let face: ObjectIdentifier
      let mask: Int
    }
    var converted: [Variant: NSFont] = [:]
    func derive(_ face: NSFont, _ mask: Int) -> NSFont {
      let key = Variant(face: ObjectIdentifier(face), mask: mask)
      if let hit = converted[key] { return hit }
      var out = face
      if mask & 1 != 0 { out = fm.convert(out, toHaveTrait: .boldFontMask) }
      if mask & 2 != 0 { out = fm.convert(out, toHaveTrait: .italicFontMask) }
      converted[key] = out
      return out
    }
    storage.beginEditing()
    // Clear the attributes we own without disturbing attachments or input services.
    let whole = NSRange(location: 0, length: storage.length)
    storage.removeAttribute(.link, range: whole)
    storage.removeAttribute(.strikethroughStyle, range: whole)
    storage.removeAttribute(MacMarkdownDivider.marker, range: whole)
    storage.addAttributes(base, range: whole)
    for divider in style.dividers {
      let paragraph = (storage.string as NSString).paragraphRange(for: divider)
      storage.addAttribute(MacMarkdownDivider.marker, value: true, range: paragraph)
    }
    for p in style.paragraphs where p.count == 6 && p[1] > p[0] {
      let range = NSRange(location: p[0], length: p[1] - p[0])
      if p[5] > 0 { storage.addAttribute(.foregroundColor, value: secondary, range: range) }
      switch p[2] {
      case 1:
        let size = font.pointSize * max(1, 1.7 - CGFloat(p[3]) * 0.15)
        let heading = headings[p[3]] ?? NSFont.boldSystemFont(ofSize: size)
        headings[p[3]] = heading
        storage.addAttribute(.font, value: heading, range: range)
      case 4 where p[3] == 1:
        storage.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      case 6, 7, 9:
        storage.addAttribute(.font, value: mono, range: range)
      default: break
      }
    }
    for (range, bits, href) in style.spans {
      if bits & 7 != 0 {
        let start =
          bits & 4 != 0
          ? mono
          : (storage.attribute(.font, at: range.location, effectiveRange: nil) as? NSFont ?? font)
        let mask = bits & 3
        storage.addAttribute(.font, value: mask == 0 ? start : derive(start, mask), range: range)
      }
      if bits & 8 != 0 {
        storage.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      }
      if bits & 16 != 0, let url = macMarkdownURL(href) {
        storage.addAttribute(.link, value: url, range: range)
      }
      if bits & 64 != 0 { storage.addAttribute(.foregroundColor, value: secondary, range: range) }
    }
    for pair in style.hidden where pair.count == 2 {
      storage.addAttributes(
        Self.hiddenAttributes, range: NSRange(location: pair[0], length: pair[1] - pair[0]))
    }
    storage.endEditing()
  }

  func handle(_ event: NSEvent) -> Bool {
    guard !event.modifierFlags.contains(.shift), let key = event.charactersIgnoringModifiers,
      let command = macMarkdownCommand(key.lowercased())
    else { return false }
    return edit(command)
  }

  func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
    let key = (textView as? MacMarkdownArea)?.editingKey
    guard selector == #selector(NSResponder.insertNewline(_:)), key?.marked != true else {
      return false
    }
    return edit(paragraphs && key?.shifted != true ? "paragraph" : "newline")
  }

  func textView(_ view: NSTextView, menu: NSMenu, for event: NSEvent, at index: Int) -> NSMenu? {
    guard view.isEditable, !view.hasMarkedText() else { return menu }
    let formats = NSMenu(title: "Format")
    for (title, command) in [
      ("Bold", "bold"), ("Italic", "italic"), ("Toggle Link", "link"), ("Strikethrough", "strike"),
      ("Inline Code", "code"),
      ("Heading", "heading"), ("Bulleted List", "bullet"), ("Numbered List", "ordered"),
      ("Checklist", "task"), ("Toggle Task", "toggleTask"), ("Quote", "quote"),
      ("Code Block", "codeblock"), ("Indent", "indent"), ("Outdent", "outdent"),
    ] {
      let item = formats.addItem(
        withTitle: title, action: #selector(formatText(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = command
    }
    menu.addItem(.separator())
    menu.addItem(withTitle: formats.title, action: nil, keyEquivalent: "").submenu = formats
    return menu
  }

  @objc private func formatText(_ item: NSMenuItem) {
    if let name = item.representedObject as? String { _ = edit(name) }
  }

  // Apply even a multi-line list renumbering as one native edit and one undo step.
  private func edit(_ command: String) -> Bool {
    guard let area, area.isEditable, !area.hasMarkedText(), !area.writingValue,
      area.window?.firstResponder === area, area.selectedRanges.count == 1,
      let storage = area.textStorage,
      let edit = markdownEdit(storage, area.selectedRange(), command)
    else { return false }
    area.breakUndoCoalescing()
    area.insertText(edit.text, replacementRange: edit.span)
    area.setSelectedRange(edit.selection)
    area.breakUndoCoalescing()
    return true
  }
}
