import Foundation

// Stand in for the AppKit view and the Rust store that Links.swift joins.
@MainActor final class SessionView {}

func exact_mac_prepare_probe_settings() {
  if CommandLine.arguments.contains("--refuse") { macProbeFailure("refused" as CFString) }
}

@main struct Check {
  @MainActor static func main() {
    let view = SessionView()
    let refused = CommandLine.arguments.contains("--refuse")
    precondition(macProbeSettingsError(view) == (refused ? "refused" : nil))
    // The engine saves on its worker, so the first failure can come from another thread.
    let done = DispatchSemaphore(value: 0)
    DispatchQueue.global().async {
      macProbeFailure("worker" as CFString)
      done.signal()
    }
    done.wait()
    macProbeFailure("main" as CFString)
    precondition(macProbeSettingsError(view) == (refused ? "refused" : "worker"))
  }
}
