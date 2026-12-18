struct MacFieldSelection {
  @inline(__always) func focus(
    _ host: SessionView?, _ id: UInt32, _ field: NSView, _ editor: NSTextView?
  ) {}
  @inline(__always) func reset() {}
  @inline(__always) func refresh() {}
}
@MainActor func macRasterScale(_ view: NSView, _ backing: CGFloat) -> CGFloat { backing }

struct MacFieldHints {
  let correctionOff, substitutionsOff, spellingOff: UInt32
}

protocol MacBorderSurface {}
struct MacBorderLayers {
  func layout(_ view: NSView) {}
}

final class SessionView {
  var changes: [String] = []
  @discardableResult
  func deliverFieldText(nodeId: UInt32, value: String) -> Bool {
    precondition(nodeId == 7)
    changes.append(value)
    return true
  }
  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {}
  func noteFieldBlur(_ node: UInt32) {}
  func prepareFieldTraversal(_ command: Selector, editor: NSTextView) {}
  func deliverFieldSubmit(nodeId: UInt32) {}
}

NSApplication.shared.setActivationPolicy(.prohibited)
let frame = NSRect(x: 0, y: 0, width: 240, height: 28)
let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
let host = SessionView()
let plain = SceneTextField(nodeId: 7, frame: frame)
let secure = SceneSecureTextField(nodeId: 7, frame: frame)
plain.host = host
secure.host = host

for field in [plain, secure] as [NSTextField] {
  window.contentView!.addSubview(field)
  let cell = field.cell!
  let setter = #selector(NSAccessibilityProtocol.setAccessibilityValue(_:))
  precondition(cell.isAccessibilitySelectorAllowed(setter))
  cell.setAccessibilityValue("contrast")
  precondition(field.currentEditor() == nil && field.stringValue == "contrast")
  precondition((cell.accessibilityValue() as? String == "contrast") == (field === plain))
  precondition(host.changes == ["contrast"], "unfocused accessibility edit")
  cell.setAccessibilityValue("contrast")
  field.isEditable = false
  precondition(!cell.isAccessibilitySelectorAllowed(setter))
  cell.setAccessibilityValue("read-only")
  field.isEditable = true
  field.isEnabled = false
  precondition(!cell.isAccessibilitySelectorAllowed(setter))
  cell.setAccessibilityValue("disabled")
  field.isEnabled = true
  precondition(field.stringValue == "contrast" && host.changes == ["contrast"])

  precondition(window.makeFirstResponder(field))
  let editor = field.currentEditor() as! NSTextView
  cell.setAccessibilityValue("updated")
  cell.setAccessibilityValue("updated")
  precondition(editor.string == "updated" && host.changes == ["contrast", "updated"])
  editor.insertText("!", replacementRange: NSRange(location: 7, length: 0))
  precondition(window.makeFirstResponder(nil))
  precondition(host.changes == ["contrast", "updated", "updated!"])
  field.removeFromSuperview()
  host.changes.removeAll()
}

window.contentView!.addSubview(plain)
plain.changeOnly = true
plain.applyControlledValue("start")
let cell = plain.cell!
cell.setAccessibilityValue("é")
cell.setAccessibilityValue("e\u{301}")
precondition(host.changes.map { Array($0.utf8) } == [[195, 169], [101, 204, 129]])
precondition(window.makeFirstResponder(plain))
cell.setAccessibilityValue("")
precondition(plain.draftText.isEmpty && host.changes.count == 2)
precondition(window.makeFirstResponder(nil))
precondition(host.changes.count == 3 && host.changes.last == "")
