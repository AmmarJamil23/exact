import AppKit

typealias MacFieldSelection = MacSelectionWatch

extension SceneTextAreaView: MacSelectionSource {
  func sourceSelection(_ range: NSRange) -> (String, NSRange) {
    let (value, start) = sourceForInsertion(at: range.location)
    let end = range.length == 0 ? start : sourceForInsertion(at: NSMaxRange(range)).1
    return (value, NSRange(location: start, length: end - start))
  }
}

// A command is complete only within one acknowledged batch.
struct MacFieldCommand {
  private var batch: UInt64?
  private var edits = [UInt32: UInt32]()
  private var node: UInt32?
  private var generation: UInt32?
  private var low: UInt32?
  private var revision: UInt64?
  private var start: Int?
  private var end: Int?
  private var replacement = ""

  @MainActor mutating func consume(_ host: SessionView, _ kind: UInt32, _ arg: UInt32) -> Bool {
    // A direct input can advance the scene before the batch ends. A worker
    // marks that same edit pending. Keep authority only for this batch.
    if batch == nil { batch = host.snapshot?.header.revision }
    switch kind {
    case 62:
      self = Self(batch: batch, edits: edits, node: arg)
    case 63 where node != nil && generation == nil: generation = arg
    case 64 where generation != nil && low == nil: low = arg
    case 65 where low != nil && revision == nil: revision = UInt64(low!) | UInt64(arg) << 32
    case 66 where revision != nil && start == nil && replacement.isEmpty: start = Int(arg)
    case 67 where start != nil && end == nil: end = Int(arg)
    case 68 where revision != nil:
      guard let scalar = Unicode.Scalar(arg) else {
        self = Self(batch: batch, edits: edits)
        return true
      }
      replacement.unicodeScalars.append(scalar)
    case 69:
      defer { self = Self(batch: batch, edits: edits) }
      guard let id = node, let snapshot = host.snapshot, let row = snapshot.node(id),
        !host.retired, let revision, revision == batch, row.generation == generation,
        (start == nil) == (end == nil), arg <= 6, arg >= 3 || (end != nil && replacement.isEmpty),
        host.acceptsMacEditor(row, snapshot),
        edits[id] == row.generation || macFieldSettled(host, row),
        let view = appSearchField(host, id) ?? host.views[id], !view.isHiddenOrHasHiddenAncestor,
        view.window === macInputWindow(host)
      else { return true }
      apply(host, view, id, arg)
    default:
      self = Self(batch: batch, edits: edits)
      return false
    }
    return true
  }

  @MainActor private mutating func apply(
    _ host: SessionView, _ view: NSView, _ id: UInt32, _ mode: UInt32
  ) {
    let area = (view as? SceneTextAreaScroll)?.documentView as? SceneTextAreaView
    let line = view as? NSTextField
    let editor = area ?? (line?.currentEditor() as? NSTextView)
    guard let draft = (area ?? view) as? MacTextDraft, editor?.hasMarkedText() != true,
      let value = editor?.string ?? line?.stringValue
    else { return }
    let watch = draft.selectionWatch
    watch.bind(host, id, view, editor, paragraph: false)
    let text = value as NSString
    let old = editor?.selectedRange() ?? watch.saved ?? NSRange()
    let compact = area?.formatting != nil && value.utf16.contains(0xfffc)
    func bounded(_ offset: Int) -> Int {
      var n = min(offset, text.length)
      if compact, let area {
        // Invert the editor's source map. An offset inside an attachment
        // lands after it, just as when switching from source to Markdown.
        var low = 0
        while low < n {
          let mid = (low + n) / 2
          if area.sourceForInsertion(at: mid).1 < offset { low = mid + 1 } else { n = mid }
        }
      }
      if n > 0 && n < text.length && UTF16.isTrailSurrogate(text.character(at: n)) { return n - 1 }
      return n
    }
    let b = end.map(bounded) ?? min(text.length, NSMaxRange(old))
    let a = min(b, start.map(bounded) ?? old.location)
    var result = NSRange(location: a, length: b - a)
    if mode >= 3 {
      guard editor?.isEditable ?? line?.isEditable == true else { return }
      let normalized = replacement.replacingOccurrences(of: "\r\n", with: "\n")
        .replacingOccurrences(of: "\r", with: "\n")
      let insert = line == nil ? normalized : normalized.replacingOccurrences(of: "\n", with: "")
      draft.writingValue = true
      defer { draft.writingValue = false }
      if let editor {
        editor.breakUndoCoalescing()
        if let area, area.formatting != nil {
          area.insertText(insert, replacementRange: result)
        } else {
          guard editor.shouldChangeText(in: result, replacementString: insert) else { return }
          editor.textStorage?.replaceCharacters(in: result, with: insert)
          editor.didChangeText()
        }
        editor.breakUndoCoalescing()
        area?.formatting?.refresh()
      } else {
        line?.stringValue = text.replacingCharacters(in: result, with: insert)
      }
      let size = editor?.string.utf16.count ?? draft.draftText.utf16.count
      let after = b + size - text.length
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
      result.location = min(result.location, size)
      result.length = min(result.length, size - result.location)
      if !draft.changeOnly { draft.lastAuthoredValue = draft.draftText }
    }
    editor?.setSelectedRange(result)
    watch.selected(result, direction: mode == 2 ? "backward" : mode == 1 ? "forward" : "none")
    guard mode >= 3, !draft.changeOnly, let scene = host.snapshot, let row = scene.node(id),
      row.generation == generation
    else { return }
    let offsets = area?.sourceSelection(result).1 ?? result
    let record =
      "\(replacement.utf8.count)\n\(replacement)\(offsets.location) \(NSMaxRange(offsets)) none measure\n\(draft.lastAuthoredValue)"
    if host.selections.post(host, scene, row, .rangereplacement, record) { edits[id] = generation }
  }
}
