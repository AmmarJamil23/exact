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
