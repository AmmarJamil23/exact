@MainActor private let named = ExactWindow.options["named"] as? [String: [String: Any]]

@MainActor func macNamedWindowSize(_ name: String) -> ExactWindow.Dimensions? {
  named?[name].map(ExactWindow.Dimensions.init)
}
