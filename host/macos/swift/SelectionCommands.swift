import AppKit

typealias MacFieldSelection = MacSelectionWatch

// A command is complete only within one acknowledged batch.
struct MacFieldCommand {
  private var node: UInt32?
  private var generation: UInt32?
  private var low: UInt32?
  private var revision: UInt64?
  private var start: Int?
  private var end: Int?
  private var replacement = ""

  @MainActor mutating func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool {
    switch kind {
    case 62:
      self = Self()
      node = arg
    case 63 where node != nil && generation == nil: generation = arg
    case 64 where generation != nil && low == nil: low = arg
    case 65 where low != nil && revision == nil: revision = UInt64(low!) | UInt64(arg) << 32
    case 66 where revision != nil && start == nil && replacement.isEmpty: start = Int(arg)
    case 67 where start != nil && end == nil: end = Int(arg)
    case 68 where revision != nil:
      guard let scalar = Unicode.Scalar(arg) else {
        self = Self()
        return true
      }
      replacement.unicodeScalars.append(scalar)
    case 69:
      defer { self = Self() }
      guard let id = node, let snapshot = host.snapshot, let row = snapshot.node(id),
        !host.retired, snapshot.header.revision == revision, row.generation == generation,
        (start == nil) == (end == nil), arg <= 6, arg >= 3 || (end != nil && replacement.isEmpty),
        host.acceptsMacEditor(row, snapshot), macFieldSettled(host, row),
        let view = appSearchField(host, id) ?? host.views[id], !view.isHiddenOrHasHiddenAncestor,
        view.window === macInputWindow(host)
      else { return true }
      apply(host, view, id, arg)
    default:
      self = Self()
      return false
    }
    return true
  }

  @MainActor private func apply(_ host: SessionView, _ view: NSView, _ id: UInt32, _ mode: UInt32) {
    let area = (view as? SceneTextAreaScroll)?.documentView as? SceneTextAreaView
    let line = view as? NSTextField
    let editor = area ?? (line?.currentEditor() as? NSTextView)
    guard
      let draft = (area ?? view) as? MacTextDraft,
      editor?.hasMarkedText() != true,
      let value = editor?.string ?? line?.stringValue
    else { return }
    if let area, !sameMacFieldValue(area.editSource, value) { return }
    let watch = draft.selectionWatch
    watch.bind(host, id, view, editor, paragraph: false)
    let old = editor?.selectedRange() ?? watch.saved ?? NSRange()
    let text = value as NSString
    func bounded(_ i: Int) -> Int {
      let n = min(i, text.length)
      if n > 0 && n < text.length && UTF16.isTrailSurrogate(text.character(at: n)) { return n - 1 }
      return n
    }
    let b = bounded(end ?? NSMaxRange(old))
    let a = min(b, bounded(start ?? old.location))
    var result = NSRange(location: a, length: b - a)
    if mode >= 3 {
      guard editor?.isEditable ?? line?.isEditable == true else { return }
      let insert =
        line == nil
        ? replacement.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(
          of: "\r", with: "\n")
        : replacement.replacingOccurrences(of: "\r", with: "").replacingOccurrences(
          of: "\n", with: "")
      let after = a + replacement.utf16.count
      switch mode {
      case 4: result.length = after - a
      case 5: result.length = 0
      case 6: result = NSRange(location: after, length: 0)
      default:
        func carry(_ i: Int, _ inside: Int) -> Int {
          i > b ? i + after - b : (i > a ? inside : i)
        }
        let left = carry(old.location, a)
        result = NSRange(location: left, length: carry(NSMaxRange(old), after) - left)
      }
      let span = NSRange(location: a, length: b - a)
      draft.writingValue = true
      defer { draft.writingValue = false }
      if let editor {
        editor.breakUndoCoalescing()
        guard editor.shouldChangeText(in: span, replacementString: insert) else { return }
        editor.textStorage?.replaceCharacters(in: span, with: insert)
        editor.didChangeText()
        editor.breakUndoCoalescing()
        area?.formatting?.refresh()
      } else {
        line?.stringValue = text.replacingCharacters(in: span, with: insert)
      }
      let size = draft.draftText.utf16.count
      result.location = min(result.location, size)
      result.length = min(result.length, size - result.location)
      draft.lastAuthoredValue = draft.draftText
    }
    editor?.setSelectedRange(result)
    watch.selected(result, direction: mode == 2 ? "backward" : mode == 1 ? "forward" : "none")
    if mode >= 3, let scene = host.snapshot, let session = host.session, let row = scene.node(id) {
      let target = ExactSceneTarget(
        revision: scene.header.revision, node: id, generation: row.generation)
      let record =
        "\(replacement.utf8.count)\n\(replacement)\(result.location) \(NSMaxRange(result)) none measure\n\(draft.draftText)"
      host.selections.revision += 1
      if postAppNativeEventWithRequest(
        session, target, SceneNativeEvent.rangereplacement.rawValue, host.selections.revision,
        record, scene)
      {
        host.take()
      }
    }
  }
}
