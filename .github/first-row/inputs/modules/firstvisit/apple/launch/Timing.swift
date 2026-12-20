import ExactKit
import Foundation

struct Timing: ExactLaunchPart {
    static let module = "firstvisit"

    static func launch(_ context: ExactLaunchContext) {
        var events: [ExactJournalEvent] = []
        context.subscribe { event in
            guard event.kind.hasPrefix("navigation") else { return }
            events.append(event)
            // Use the touch, render and interactive times recorded by the app.
            // Do no file work until after the last mark.
            if event.kind == "navigation", event.fields["name"] as? String == "tti" {
                let visit = events
                events.removeAll()
                DispatchQueue.global(qos: .utility).async {
                    let id = ProcessInfo.processInfo.processIdentifier
                    let lines = visit.map(\.json).joined(separator: "\n")
                    let file = FileManager.default.temporaryDirectory
                        .appendingPathComponent("first-visit-\(id)-\(event.at).jsonl")
                    do {
                        try lines.write(to: file, atomically: true, encoding: .utf8)
                    } catch {
                        print("Writing visit failed", error)
                    }
                }
            }
        }
    }
}
