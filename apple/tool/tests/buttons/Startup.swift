import UIKit

// The first publication can fail because session creation already failed.
private struct Startup {
  let refusal: StaticString
  let acceptsMetrics: Bool
  var reads = 0
}

@MainActor
func checkButtonStartup() {
  func check(_ refusal: StaticString, accepts: Bool, expected: String?) {
    var startup = Startup(refusal: refusal, acceptsMetrics: accepts)
    let view = SessionView()
    view.traitOverrides.displayScale = 2
    do {
      try ButtonEnvironment.install(view, &startup, false)
      precondition(expected == nil)
    } catch let error as NSError {
      precondition(error.domain == expected, "Unexpected startup error: \(error.domain)")
    }
    precondition(startup.reads == (accepts ? 0 : 1))
  }
  check("plan rejected", accepts: false, expected: "plan rejected")
  check(
    "", accepts: false, expected: "Could not capture native button measurements for this session")
  check("unrelated", accepts: true, expected: nil)
}

final class SessionView: UIView {
  let session: UnsafeMutableRawPointer? = nil
  func symbolImage(_ key: String) -> UIImage? { nil }
  func refreshButtonAppearance() {}
  func take() {}
  func refuse(_ message: String) { fatalError(message) }
}

struct ExactSceneMetrics {
  var width, height, baseline: Float
}

let admittedButtons: [ButtonFace: [String]] = [:]
let admittedButtonSymbols: [(String, String)] = []

func publishButtonMetrics<Measure, Symbol>(
  _ raw: UnsafeMutableRawPointer, _ generation: UInt64, _ context: UnsafeMutableRawPointer,
  _ measure: Measure, _ symbol: Symbol, _ release: (UnsafeMutableRawPointer?) -> Void
) -> Bool {
  release(context)
  return raw.assumingMemoryBound(to: Startup.self).pointee.acceptsMetrics
}

func exact_session_open(_ raw: UnsafeMutableRawPointer, _ bytes: UnsafePointer<UInt8>, _ count: Int)
  -> Bool
{
  fatalError("unexpected open")
}

func exact_session_error(_ raw: UnsafeMutableRawPointer, _ length: UnsafeMutablePointer<Int>)
  -> UnsafePointer<UInt8>
{
  let startup = raw.assumingMemoryBound(to: Startup.self)
  startup.pointee.reads += 1
  length.pointee = startup.pointee.refusal.utf8CodeUnitCount
  return startup.pointee.refusal.utf8Start
}

func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var count = 0
  return String(decoding: UnsafeBufferPointer(start: read(&count), count: count), as: UTF8.self)
}
