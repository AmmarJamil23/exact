import UIKit

extension SessionView {
  func textView(
    _ textView: UITextView, editMenuForTextIn range: NSRange,
    suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    guard range.length > 0, let area = textView as? SceneTextArea,
      let id = UInt32(exactly: area.tag), let generation = snapshot?.node(id)?.generation
    else { return nil }

    func permits(_ host: SessionView, _ view: SceneTextArea) -> Bool {
      // A discontiguous selection can have the same enclosing range.
      if #available(iOS 26.0, *), view.selectedRanges.count != 1 { return false }
      guard view.textInputHost === host, view.tag == Int(id),
        host.snapshot?.node(id)?.generation == generation,
        let hints: ExactSceneFieldHints = host.snapshot?.row(id, .fieldhints)
      else { return false }
      return hints.markdown != 0 && view.isEditable && view.markedTextRange == nil
        && view.selectedRange == range && host.textInputPermitsEdit(view)
    }

    guard permits(self, area), let source = area.text else { return nil }
    let items = markdownFormats(source, range).map { title, command, checked in
      UIAction(title: title, state: checked ? .on : .off) { [weak self, weak area] _ in
        guard let self, let area, area.isFirstResponder, permits(self, area),
          area.text?.utf8.elementsEqual(source.utf8) == true,
          let edit = markdownEdit(area.textStorage, range, command)
        else { return }
        area.selectedRange = edit.span
        if edit.text.length == 0 {
          area.deleteBackward()
        } else {
          area.insertText(edit.text.string)
        }
        area.selectedRange = edit.selection
      }
    }
    guard !items.isEmpty else { return nil }
    return UIMenu(children: suggestedActions + [UIMenu(title: "Format", children: items)])
  }

  @available(iOS 26.0, *)
  func textView(
    _ textView: UITextView, editMenuForTextInRanges ranges: [NSValue],
    suggestedActions: [UIMenuElement]
  ) -> UIMenu? {
    guard ranges.count == 1 else { return nil }
    return self.textView(
      textView, editMenuForTextIn: ranges[0].rangeValue, suggestedActions: suggestedActions)
  }
}
