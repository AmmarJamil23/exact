import ExactAppModules
import Foundation
@preconcurrency import Sentry

@MainActor struct ScreenTiming {
  #if os(iOS)
    private var launch: SentryAppStartMeasurement?

    private func withHybridTiming(_ run: () -> Void) {
      let api = SentrySDK.internal.appStart
      let previous = api.hybridSDKMode
      api.hybridSDKMode = true
      defer { api.hybridSDKMode = previous }
      run()
    }
  #endif

  mutating func observeLaunch(_ deployment: ReportDeployment, start: () -> Void) {
    #if os(iOS)
      // only the window starting this sdk can claim a fresh process measurement.
      if deployment.enableAppStartTracking, deployment.tracesSampleRate > 0,
        SentrySDK.internal.appStart.measurement == nil
      {
        withHybridTiming(start)
        launch = SentrySDK.internal.appStart.measurement
        return
      }
    #endif
    start()
  }

  // use the same process birth time as the host's launch observation.
  private func processStart() -> Double? {
    var info = kinfo_proc()
    var size = MemoryLayout<kinfo_proc>.size
    var name = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
    guard sysctl(&name, 4, &info, &size, nil, 0) == 0, size == MemoryLayout<kinfo_proc>.size else {
      return nil
    }
    let time = info.kp_proc.p_starttime
    return Double(time.tv_sec) * 1000 + Double(time.tv_usec) / 1000
  }

  mutating func report(_ args: LocalReporter_ReportDisplayArgs) {
    let now = Date().timeIntervalSince1970 * 1000
    var origin = args.startedAt
    var kind: String?
    #if os(iOS)
      let start = args.startedAt == nil ? launch : nil
      if let start, start.type == .cold || start.type == .warm {
        origin = start.appStartTimestamp.timeIntervalSince1970 * 1000
        kind = start.type == .cold ? "cold" : "warm"
      }
    #endif
    guard let startedAt = origin ?? processStart() else { return }
    let initialMs = args.initialAt - startedAt
    let fullMs = args.fullAt - startedAt
    guard args.epochAtZero > 0, startedAt > 0, args.fullAt <= now + 1000,
      initialMs >= 0, initialMs <= fullMs, fullMs <= 30_000
    else { return }
    let begin = Date(timeIntervalSince1970: startedAt / 1000)
    #if os(iOS)
      if kind != nil { launch = nil }
    #endif
    let root = SentrySDK.startTransaction(
      name: args.name, operation: kind == nil ? "navigation" : "ui.load", bindToScope: false)
    root.startTimestamp = begin
    #if os(iOS)
      if let start, let kind {
        let op = "app.start." + kind
        let child = root.startChild(
          operation: op, description: kind == "cold" ? "Cold Start" : "Warm Start")
        child.startTimestamp = begin
        let end = begin.addingTimeInterval(initialMs / 1000)
        child.timestamp = end
        if start.isPreWarmed { child.setData(value: true, key: "app.start.prewarmed") }
        func phase(_ label: String, _ from: Date, _ to: Date) {
          guard from >= start.appStartTimestamp, from < to, to <= end else { return }
          let part = child.startChild(operation: op, description: label)
          part.startTimestamp = from
          part.timestamp = to
          part.finish(status: .ok)
        }
        if !start.isPreWarmed {
          phase("Pre Runtime Init", start.appStartTimestamp, start.runtimeInitTimestamp)
          phase("Runtime Init", start.runtimeInitTimestamp, start.moduleInitializationTimestamp)
        }
        phase("Main to First Frame", start.moduleInitializationTimestamp, end)
        root.setMeasurement(
          name: "app_start_" + kind, value: NSNumber(value: initialMs),
          unit: MeasurementUnitDuration.millisecond)
        child.finish(status: .ok)
      }
    #endif
    func mark(_ stage: String, _ label: String, _ elapsed: Double) {
      let child = root.startChild(operation: "ui.load.\(stage)_display", description: label)
      child.startTimestamp = begin
      child.timestamp = begin.addingTimeInterval(elapsed / 1000)
      root.setMeasurement(
        name: "time_to_\(stage)_display", value: NSNumber(value: elapsed),
        unit: MeasurementUnitDuration.millisecond)
      child.finish(status: .ok)
    }
    mark("initial", "Time To Initial Display", initialMs)
    mark("full", "Time To Full Display", fullMs)
    root.timestamp = begin.addingTimeInterval(fullMs / 1000)
    // on ios the sdk would add a second launch with its placeholder duration of zero.
    #if os(iOS)
      if kind != nil {
        withHybridTiming { root.finish(status: .ok) }
        return
      }
    #endif
    root.finish(status: .ok)
  }
}
