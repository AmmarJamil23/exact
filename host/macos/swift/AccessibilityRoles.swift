import AppKit

typealias MacAXRole = (NSAccessibility.Role, NSAccessibility.Subrole?)

/// The AX API mapping of https://www.w3.org/TR/core-aam-1.2/; an unnamed region is no landmark.
func mapAppKitRole(_ role: SceneRole, pressable: Bool, named: () -> Bool = { true }) -> MacAXRole {
  if role == .region { return (.group, named() ? .init(rawValue: "AXLandmarkRegion") : nil) }
  if let mapped = axRoles[role] { return mapped }
  return (pressable && role != .group && role != .dialog ? .button : .group, nil)
}

private func axGroup(_ raw: String) -> MacAXRole { (.group, .init(rawValue: raw)) }
private let axRoles: [SceneRole: MacAXRole] = [
  .button: (.button, nil), .heading: (.staticText, nil), .text: (.staticText, nil),
  .textbox: (.textField, nil), .searchbox: (.textField, .searchField), .list: (.list, nil),
  .listbox: (.list, nil), .listitem: (.row, nil), .row: (.row, nil),
  .treeitem: (.row, .outlineRow), .tree: (.outline, nil), .table: (.table, nil),
  .grid: (.table, nil), .cell: (.cell, nil), .gridcell: (.cell, nil),
  .columnheader: (.cell, nil), .rowheader: (.cell, nil), .checkbox: (.checkBox, nil),
  .radio: (.radioButton, nil), .link: (.link, nil), .slider: (.slider, nil),
  .meter: (.levelIndicator, .init(rawValue: "AXMeter")), .toolbar: (.toolbar, nil),
  .main: axGroup("AXLandmarkMain"), .navigation: axGroup("AXLandmarkNavigation"),
  .complementary: axGroup("AXLandmarkComplementary"), .search: axGroup("AXLandmarkSearch"),
  .article: axGroup("AXDocumentArticle"), .note: axGroup("AXDocumentNote"),
  .tooltip: axGroup("AXUserInterfaceTooltip"), .application: axGroup("AXWebApplication"),
  .code: axGroup("AXCodeStyleGroup"),
]

extension Snapshot {
  func displayNone(_ id: UInt32) -> Bool {
    let authored: ExactSceneAuthored? = row(id, .authored)
    return (authored?.state ?? 0) & macDisplayNoneMask != 0
  }
}

extension SessionView {
  func compactSessionTables(floor: Int = 128) {
    compactMacDict(&views, floor: floor)
    compactMacSet(&hiddenByScene, floor: floor)
    compactMacDict(&testIds, floor: floor)
    compactMacDict(&testIdSlots, floor: floor)
    fieldMaterials.compact(floor: floor)
    fades.compact(floor: floor)
  }

  func scheduleMacIdleTrim() {
    let delay = 2.0
    if let idleTrim {
      idleTrim.fireDate = Date(timeIntervalSinceNow: delay)
      return
    }
    idleTrim = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated { self?.performMacIdleTrim() }
    }
  }
}

func macTextAlignment(_ style: ExactSceneTextStyle?) -> NSTextAlignment {
  guard let raw = style?.alignment, raw != 0 else { return .natural }
  return textAlignment(raw - 1)
}
