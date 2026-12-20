    func recordDivider(_ stage: String) {
      let path = ProcessInfo.processInfo.environment["CAPTURES"]! + "/" + stage
      let selected = editor.selectedRange()
      var values: [String: Any] = [
        "worker": macCoreOffMain, "column": Double(editor.bounds.width),
        "across": [across.location, across.length],
        "selection": [selected.location, selected.length],
        "expected": marked, "editor": editor.string, "scene": host.snapshot?.text(id) ?? "",
        "smartDashes": editor.isAutomaticDashSubstitutionEnabled,
        "utf16": editor.string.utf16.count, "intact": editor.string.utf8.elementsEqual(marked.utf8),
        "committed": host.snapshot?.text(id) == editor.string,
      ]
      if stage != "deleted" {
        values["ink"] = dividerVisible()
        let start = content.location(content.documentRange.location, offsetBy: across.location + 3)!
        let fragment = layout.textLayoutFragment(for: start)!
        let row = fragment.layoutFragmentFrame
        values["surface"] = Double(fragment.renderingSurfaceBounds.width)
        values["top"] = Double(row.minY + editor.textContainerOrigin.y - editor.bounds.minY)
        values["height"] = Double(row.height)
      }
      try! JSONSerialization.data(withJSONObject: values, options: [.prettyPrinted, .sortedKeys])
        .write(to: URL(fileURLWithPath: path + ".json"))
      capture(path, from: editor)
    }
