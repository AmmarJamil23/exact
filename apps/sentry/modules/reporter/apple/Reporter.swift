import ExactAppModules
import Foundation
@preconcurrency import Sentry

import struct ExactModules.CallContext

#if os(iOS)
  import UIKit
#else
  import AppKit
#endif

#if os(iOS)
  // include the app's custom drawing surfaces when the builder links them.
  private func customDrawingViews() -> [AnyClass] {
    var count: UInt32 = 0
    guard let path = Bundle.main.executablePath,
      let classes = objc_copyClassNamesForImage(path, &count)
    else { return [] }
    defer { free(classes) }
    var result: [AnyClass] = []
    for index in 0..<Int(count) {
      let name = String(cString: classes[index])
      if name.hasSuffix(".GlyphTextView") || name.hasSuffix(".CanvasView"),
        let view = NSClassFromString(name)
      {
        result.append(view)
      }
    }
    return result
  }
#endif

private func values(_ strings: [ReportTag], _ flags: [ReportFlag], _ numbers: [ReportNumber])
  -> [String: any SentryAttributeValue]
{
  var result: [String: any SentryAttributeValue] = [:]
  for field in strings { result[field.key] = field.value }
  for field in flags { result[field.key] = field.value }
  for field in numbers {
    if let integer = Int(exactly: field.value), abs(field.value) <= 9_007_199_254_740_991 {
      result[field.key] = integer
    } else {
      result[field.key] = field.value
    }
  }
  return result
}

private func reserved(_ key: String) -> Bool {
  key.hasPrefix("sentry.") || key.hasPrefix("thread.") || key == "user.id" || key == "report.trace"
    || key == "report.span"
}

extension ReportFields {
  fileprivate var fields: [String: any SentryAttributeValue] { values(strings, flags, numbers) }

  fileprivate var telemetry: [String: any SentryAttributeValue] {
    fields.filter { !reserved($0.key) }
  }

  fileprivate var logFields: [String: any SentryAttributeValue] {
    fields.filter { key, _ in
      !reserved(key) || key == "sentry.message.template"
        || key.range(of: #"^sentry\.message\.parameter\.[0-9]+\z"#, options: .regularExpression)
          != nil
    }
  }
}

private func applyContexts(_ sections: [ReportSection], to scope: Scope) {
  for section in sections {
    scope.setContext(
      value: values(section.strings, section.flags, section.numbers), key: section.name)
  }
}

// keep ownership information on the app's sdk scope, out of event tags and crash reports.
private final class ReporterScope: Scope {
  var deployment: ReportDeployment?
  @MainActor private var pausedWindows = Set<ObjectIdentifier>()

  // the sdk switch is process-wide. one window must not undo another window's pause.
  @MainActor func setPaused(_ paused: Bool, for window: ReporterModule) {
    let id = ObjectIdentifier(window)
    if paused {
      if pausedWindows.insert(id).inserted && pausedWindows.count == 1 {
        SentrySDK.pauseAppHangTracking()
      }
    } else if pausedWindows.remove(id) != nil && pausedWindows.isEmpty {
      SentrySDK.resumeAppHangTracking()
    }
  }
}

// the sdk only collects host stacks and debug images when the corresponding fields are empty.
private final class ScriptEvent: Event {
  var excludeScreen = false
  var sourceMap: DebugMeta?
  var caller: SentryStacktrace?

  func attachScript() {
    if let sourceMap { debugMeta = (debugMeta ?? []) + [sourceMap] }
    guard let caller else { return }
    let host = threads ?? []
    for thread in host { thread.current = false }
    let id = (host.compactMap { $0.threadId?.intValue }.max() ?? -1) + 1
    let thread = SentryThread(threadId: NSNumber(value: id))
    thread.name = "Ibex"
    thread.current = true
    thread.crashed = false
    thread.stacktrace = caller
    threads = [thread] + host
  }
}

final class ReporterModule: ExactModule {
  private var active: [String: any Span] = [:]
  private var deployment: ReportDeployment?
  private weak var boundScope: Scope?
  private var requestedProfile = false
  private var history: [ReportBreadcrumb] = []
  private var lifecycle: [NSObjectProtocol] = []
  private var taps: [ContinuousClock.Instant] = []
  private var tapTarget: String?
  private var lastId: String?

  func initialize(context: CallContext, args: LocalReporter_InitializeArgs) async throws {
    let dsn = args.deployment.dsn
    guard dsn.utf8.count <= 512,
      dsn.range(
        of:
          #"^(?:https://[A-Za-z0-9_]{1,128}@[A-Za-z0-9][A-Za-z0-9.-]*|http://[A-Za-z0-9_]{1,128}@127\.0\.0\.1)(?::[1-9][0-9]{0,4})?/(?:[A-Za-z0-9_-]+/)*[0-9]{1,20}\z"#,
        options: .regularExpression) != nil,
      let url = URLComponents(string: dsn), (url.port ?? 0) <= 65535
    else { throw ReportError.invalidDestination }
    guard (1...10_000).contains(args.deployment.shutdownTimeout) else {
      throw ReportError.invalidTimeout
    }
    if let interval = args.deployment.sessionTrackingIntervalMillis,
      !(0...9_007_199_254_740_991).contains(interval)
    {
      throw ReportError.invalidTimeout
    }
    if let threshold = args.deployment.androidAnr?.nonFatalThresholdMs,
      !(300...9_007_199_254_740_991).contains(threshold)
    {
      throw ReportError.invalidTimeout
    }
    if let seconds = args.deployment.appHangTimeoutInterval,
      !(0.1...Double(Int32.max)).contains(seconds)
    {
      throw ReportError.invalidTimeout
    }
    guard (0...100).contains(args.deployment.maxBreadcrumbs) else { throw ReportError.invalidLimit }
    if let mode = args.deployment.metricKitHangReportingMode,
      !["legacy", "flamegraphAttachment"].contains(mode)
    {
      throw ReportError.invalidHangReportingMode
    }
    for limit in [args.deployment.maxCacheItems, args.deployment.maxQueueSize].compactMap({ $0 }) {
      guard (1...100).contains(limit) else { throw ReportError.invalidLimit }
    }
    guard (0...1).contains(args.deployment.errorSampleRate),
      (0...1).contains(args.deployment.tracesSampleRate),
      (0...1).contains(args.deployment.nativeProfileSampleRate),
      (0...1).contains(args.deployment.androidAnr?.nonFatalSampleRate ?? 0),
      (0...1).contains(args.deployment.androidAnr?.profileSampleRate ?? 0),
      (0...1).contains(args.deployment.webProfile?.sampleRate ?? 0)
    else { throw ReportError.invalidSampleRate }
    if let quality = args.deployment.replaysSessionQuality,
      !["low", "medium", "high"].contains(quality)
    {
      throw ReportError.invalidReplayQuality
    }
    for replay in [args.deployment.mobileReplay, args.deployment.webReplay].compactMap({ $0 }) {
      guard (0...1).contains(replay.sessionSampleRate), (0...1).contains(replay.onErrorSampleRate)
      else { throw ReportError.invalidSampleRate }
    }
    #if os(iOS)
      if args.deployment.mobileReplay != nil && !args.deployment.trackSessions {
        throw ReportError.replayRequiresSessions
      }
    #endif
    if enabled {
      guard deployment == args.deployment else { throw ReportError.sdkInUse }
      return
    }
    active.removeAll()
    clearHistory()
    lastId = nil
    if !SentrySDK.isEnabled { start(args.deployment) }
    guard let scope = currentScope else { throw ReportError.inactive }
    guard (scope as? ReporterScope)?.deployment == args.deployment else {
      throw ReportError.sdkInUse
    }
    boundScope = scope
    deployment = args.deployment
    requestedProfile = false
    observeLifecycle()
  }

  private var currentScope: Scope? {
    guard SentrySDK.isEnabled else { return nil }
    var current: Scope?
    SentrySDK.configureScope { current = $0 }
    return current
  }

  // a different window can close and replace the process-wide sdk.
  private var enabled: Bool {
    guard let boundScope else { return false }
    return currentScope === boundScope
  }

  private func requireEnabled() throws {
    guard enabled else { throw ReportError.inactive }
  }

  func isEnabled(context: CallContext, args: LocalReporter_IsEnabledArgs) async throws -> Bool {
    enabled
  }

  func lastEventId(context: CallContext, args: LocalReporter_LastEventIdArgs) async throws
    -> String?
  {
    enabled ? lastId : nil
  }

  func shutdown(context: CallContext, args: LocalReporter_ShutdownArgs) async throws {
    let owned = enabled
    detach()
    if owned { SentrySDK.close() }
  }

  func crashedLastRun(context: CallContext, args: LocalReporter_CrashedLastRunArgs) async throws
    -> Bool?
  {
    guard enabled, deployment?.enableNativeCrashHandling == true else { return nil }
    switch SentrySDK.lastRunStatus {
    case .didCrash: return true
    case .didNotCrash: return false
    default: return nil
    }
  }

  func flush(context: CallContext, args: LocalReporter_FlushArgs) async throws {
    guard (1...10_000).contains(args.timeoutMs) else { throw ReportError.invalidTimeout }
    guard enabled else { return }
    let seconds = Double(args.timeoutMs) / 1000
    await Task.detached { SentrySDK.flush(timeout: seconds) }.value
  }

  private var maxBreadcrumbs: Int { Int(deployment?.maxBreadcrumbs ?? 0) }

  private func observeLifecycle() {
    stopObservingLifecycle()
    guard deployment?.enableAppLifecycleBreadcrumbs == true, maxBreadcrumbs > 0 else { return }
    #if os(iOS)
      let transitions = [
        (UIApplication.willResignActiveNotification, "inactive"),
        (UIApplication.didEnterBackgroundNotification, "background"),
        (UIApplication.willEnterForegroundNotification, "foreground"),
        (UIApplication.didBecomeActiveNotification, "active"),
      ]
    #else
      let transitions = [
        (NSApplication.willResignActiveNotification, "inactive"),
        (NSApplication.didBecomeActiveNotification, "active"),
      ]
    #endif
    for (name, state) in transitions {
      let observer = NotificationCenter.default.addObserver(
        forName: name, object: nil, queue: .main
      ) {
        [weak self] _ in
        MainActor.assumeIsolated {
          guard let self, self.enabled else { return }
          self.taps.removeAll()
          try? self.remember(
            ReportBreadcrumb(
              category: "app.lifecycle", message: state, kind: "navigation", level: "info",
              timestampMs: nil,
              data: ReportFields(
                strings: [ReportTag(key: "state", value: state)], flags: [], numbers: [])
            ))
        }
      }
      lifecycle.append(observer)
    }
  }

  private func stopObservingLifecycle() {
    for observer in lifecycle { NotificationCenter.default.removeObserver(observer) }
    lifecycle.removeAll()
  }

  func addBreadcrumb(context: CallContext, args: LocalReporter_AddBreadcrumbArgs) async throws {
    try remember(args.item)
    if ["navigation", "gesture", "touch"].contains(args.item.category) { taps.removeAll() }
  }

  func addTap(context: CallContext, args: LocalReporter_AddTapArgs) async throws -> Bool {
    let item = args.item
    guard item.category == "touch",
      item.message.range(
        of: #"^[a-zA-Z_][a-zA-Z0-9_-]{0,63}\.[a-zA-Z_][a-zA-Z0-9_-]{0,63}\z"#,
        options: .regularExpression) != nil,
      (2...20).contains(args.threshold), (1...10_000).contains(args.windowMs)
    else { throw ReportError.invalidTap }
    try remember(item)
    guard maxBreadcrumbs > 0 else { return false }
    let target = "\(item.message):\(args.threshold):\(args.windowMs)"
    if tapTarget != target { taps.removeAll() }
    tapTarget = target
    let now = ContinuousClock.now
    taps.removeAll { $0.duration(to: now) > .milliseconds(args.windowMs) }
    taps.append(now)
    guard taps.count >= args.threshold else { return false }
    taps.removeAll()
    return true
  }

  private func remember(_ item: ReportBreadcrumb) throws {
    try requireEnabled()
    guard maxBreadcrumbs > 0 else { return }
    _ = try breadcrumb(item)
    history.append(
      ReportBreadcrumb(
        category: item.category, message: item.message, kind: item.kind, level: item.level,
        timestampMs: item.timestampMs ?? Int64(Date().timeIntervalSince1970 * 1000), data: item.data
      ))
    if history.count > maxBreadcrumbs { history.removeFirst() }
  }

  func getBreadcrumbs(context: CallContext, args: LocalReporter_GetBreadcrumbsArgs) async throws
    -> [ReportBreadcrumb]
  {
    enabled ? history : []
  }

  func clearBreadcrumbs(context: CallContext, args: LocalReporter_ClearBreadcrumbsArgs) async throws
  {
    clearHistory()
  }

  private func clearHistory() {
    history.removeAll()
    taps.removeAll()
    tapTarget = nil
  }

  func controlAppHangTracking(context: CallContext, args: LocalReporter_ControlAppHangTrackingArgs)
    async throws -> Bool
  {
    guard enabled, let scope = boundScope as? ReporterScope, let deployment,
      deployment.enableAppHangTracking, !deployment.appleMetricKit
    else { return false }
    scope.setPaused(args.paused, for: self)
    return true
  }

  func controlProfiler(context: CallContext, args: LocalReporter_ControlProfilerArgs) async throws
    -> Bool
  {
    guard enabled, let deployment, deployment.manualProfiling,
      deployment.nativeProfileSampleRate > 0,
      args.running || requestedProfile
    else { return false }
    if args.running { SentrySDK.startProfiler() } else { SentrySDK.stopProfiler() }
    requestedProfile = args.running
    return true
  }

  func controlReplay(context: CallContext, args: LocalReporter_ControlReplayArgs) async throws
    -> Bool
  {
    #if os(iOS)
      guard deployment?.mobileReplay != nil, enabled else { return false }
      let replay = SentrySDK.replay
      switch args.action {
      case "start": replay.start()
      case "startBuffering": replay.startBuffering()
      case "stop": replay.stop()
      case "pause": replay.pause()
      case "resume": replay.resume()
      case "pauseTouchTracking": replay.pauseTouchTracking()
      case "resumeTouchTracking": replay.resumeTouchTracking()
      case "flush": replay.flush()
      default: return false
      }
      // wait behind the sdk's main queue command before a subsequent capture or screen change.
      return await withCheckedContinuation { continuation in
        DispatchQueue.main.async { continuation.resume(returning: true) }
      }
    #else
      return false
    #endif
  }

  func replayId(context: CallContext, args: LocalReporter_ReplayIdArgs) async throws -> String? {
    #if os(iOS)
      guard deployment?.mobileReplay != nil, enabled else { return nil }
      var id: String?
      SentrySDK.configureScope { id = $0.replayId }
      return id
    #else
      return nil
    #endif
  }

  private func start(_ deployment: ReportDeployment) {
    SentrySDK.start { options in
      options.dsn = deployment.dsn
      options.environment = deployment.environment
      if let release = deployment.release { options.releaseName = release }
      if let dist = deployment.dist { options.dist = dist }
      options.enableAutoSessionTracking = deployment.trackSessions
      options.shutdownTimeInterval = Double(deployment.shutdownTimeout) / 1000
      if let limit = deployment.maxCacheItems { options.maxCacheItems = UInt(limit) }
      if let interval = deployment.sessionTrackingIntervalMillis {
        options.sessionTrackingIntervalMillis = UInt(interval)
      }
      options.enableCrashHandler = deployment.enableNativeCrashHandling
      options.enableMemoryIntrospection =
        deployment.enableNativeCrashHandling && deployment.enableMemoryIntrospection
      options.enableWatchdogTerminationTracking =
        deployment.enableNativeCrashHandling && deployment.enableWatchdogTerminationTracking
      options.enableAppHangTracking = deployment.enableAppHangTracking && !deployment.appleMetricKit
      if let seconds = deployment.appHangTimeoutInterval {
        options.appHangTimeoutInterval = seconds
      }
      if deployment.appleMetricKit {
        // avoid a second hang or crash from the same incident.
        options.enableMetricKitRawPayload = deployment.enableMetricKitRawPayload
        let reports = options.experimental.metrickit
        reports.hangReportingMode =
          deployment.metricKitHangReportingMode == "flamegraphAttachment"
          ? .flamegraphAttachment : .legacy
        reports.enabledDiagnosticReports = [
          .hang, .appLaunch, .cpuException, .diskWriteException, .memoryException,
        ]
        reports.enabledMetricReports = [
          .launchTimeToFirstDraw, .launchResumeTime, .launchOptimizedTimeToFirstDraw,
          .launchExtended, .responsivenessHangTime, .animationHitchTimeRatio,
          .animationScrollHitchTimeRatio,
        ]
      }
      options.enableAutoBreadcrumbTracking = false
      options.maxBreadcrumbs = UInt(deployment.maxBreadcrumbs)
      options.attachStacktrace = deployment.attachAllThreads
      options.attachAllThreads = deployment.attachAllThreads
      options.enableAutoPerformanceTracing = false
      options.enableNetworkTracking = false
      options.enableNetworkBreadcrumbs = false
      options.enableCaptureFailedRequests = false
      options.tracePropagationTargets = []
      #if os(iOS)
        options.attachViewHierarchy = deployment.mobileViewHierarchy
        options.beforeCaptureViewHierarchy = { ($0 as? ScriptEvent)?.excludeScreen != true }
        options.reportAccessibilityIdentifier =
          deployment.mobileViewHierarchy && deployment.reportAccessibilityIdentifier
        if deployment.iosScreenshots {
          options.attachScreenshot = true
          options.beforeCaptureScreenshot = { ($0 as? ScriptEvent)?.excludeScreen != true }
          options.screenshot.maskAllText = true
          options.screenshot.maskAllImages = true
          options.screenshot.maskedViewClasses = customDrawingViews()
        }
        if let replay = deployment.mobileReplay {
          switch deployment.replaysSessionQuality {
          case "low": options.sessionReplay.quality = .low
          case "high": options.sessionReplay.quality = .high
          default: options.sessionReplay.quality = .medium
          }
          options.sessionReplay.maskAllText = true
          options.sessionReplay.maskAllImages = true
          options.sessionReplay.maskedViewClasses = customDrawingViews()
          options.sessionReplay.networkCaptureBodies = false
          options.sessionReplay.sessionSampleRate = Float(replay.sessionSampleRate)
          options.sessionReplay.onErrorSampleRate = Float(replay.onErrorSampleRate)
        }
      #endif
      options.sampleRate = NSNumber(value: deployment.errorSampleRate)
      let rate = deployment.tracesSampleRate
      options.tracesSampleRate = NSNumber(value: rate)
      if rate > 0 {
        options.tracesSampler = { $0.customSamplingContext?["report.rate"] as? NSNumber }
      }
      if deployment.nativeProfileSampleRate > 0, deployment.manualProfiling || rate > 0 {
        options.configureProfiling = { profiler in
          profiler.sessionSampleRate = Float(deployment.nativeProfileSampleRate)
          profiler.lifecycle = deployment.manualProfiling ? .manual : .trace
        }
      }
      options.sendDefaultPii = false
      // feedback bypasses beforeSend. an empty user prevents the sdk's installation id fallback.
      options.initialScope = { initial in
        let scope = ReporterScope(scope: initial)
        scope.deployment = deployment
        scope.setUser(User())
        for tag in deployment.tags { scope.setTag(value: tag.value, key: tag.key) }
        applyContexts(deployment.contexts, to: scope)
        return scope
      }
      options.sendClientReports = deployment.sendClientReports
      options.enableLogs = deployment.enableLogs
      options.enableMetrics = deployment.enableMetrics
      options.beforeSend = { event in
        (event as? ScriptEvent)?.attachScript()
        if let user = event.user, user.userId == nil, user.username == nil, user.email == nil,
          user.ipAddress == nil
        {
          event.user = nil
        }
        return event
      }
      options.beforeSendLog = { log in
        log.attributes["user.id"] = nil
        if let trace = log.attributes.removeValue(forKey: "report.trace")?.value as? String,
          let span = log.attributes.removeValue(forKey: "report.span")?.value as? String
        {
          log.traceId = SentryId(uuidString: trace)
          log.spanId = SpanId(value: span)
        }
        return log
      }
      options.beforeSendMetric = { metric in
        var metric = metric
        metric.attributes["user.id"] = nil
        return metric
      }
    }
  }

  func beginTrace(context: CallContext, args: LocalReporter_BeginTraceArgs) async throws
    -> ReportTrace
  {
    guard active.count < 64 else { throw ReportError.invalidTrace }
    try requireEnabled()
    var sampling: [String: Any] = [:]
    if let rate = args.sampleRate {
      guard (0...1).contains(rate), args.parent == nil, args.remote?.sampled == nil else {
        throw ReportError.invalidTrace
      }
      sampling["report.rate"] = NSNumber(value: rate)
    }
    func start(_ transaction: TransactionContext) -> any Span {
      SentrySDK.startTransaction(
        transactionContext: transaction, bindToScope: false, customSamplingContext: sampling)
    }
    let span: any Span
    if let remote = args.remote {
      guard args.parent == nil,
        remote.traceId.range(of: "^[a-f0-9]{32}$", options: .regularExpression) != nil,
        remote.parentSpanId.range(of: "^[a-f0-9]{16}$", options: .regularExpression) != nil
      else { throw ReportError.invalidTrace }
      let trace = SentryId(uuidString: remote.traceId)
      let parent = SpanId(value: remote.parentSpanId)
      guard trace != SentryId.empty, parent != SpanId.empty, trace.sentryIdString == remote.traceId,
        parent.sentrySpanIdString == remote.parentSpanId
      else { throw ReportError.invalidTrace }
      let decision: SentrySampleDecision =
        deployment?.tracesSampleRate == 0
        ? .no : remote.sampled.map { $0 ? .yes : .no } ?? .undecided
      let incoming = TransactionContext(
        name: args.name, operation: args.operation, trace: trace, spanId: SpanId(),
        parentSpanId: parent, parentSampled: decision, parentSampleRate: nil, parentSampleRand: nil)
      span = start(incoming)
    } else if let parent = args.parent {
      span = try running(parent).startChild(operation: args.operation, description: args.name)
    } else {
      span = start(TransactionContext(name: args.name, operation: args.operation))
    }
    let id = span.spanId.sentrySpanIdString
    guard !span.isFinished, active[id] == nil else { throw ReportError.invalidTrace }
    active[id] = span
    return ReportTrace(
      traceId: span.traceId.sentryIdString, spanId: id, sampled: span.sampled == .yes)
  }

  private func running(_ trace: ReportTrace) throws -> any Span {
    guard enabled, let span = active[trace.spanId], span.traceId.sentryIdString == trace.traceId
    else {
      throw ReportError.invalidTrace
    }
    return span
  }

  private func remove(_ span: any Span) {
    let id = span.spanId.sentrySpanIdString
    active[id] = nil
    for child in active.values where child.parentSpanId?.sentrySpanIdString == id {
      remove(child)
      child.finish(status: .cancelled)
    }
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

  func reportDisplay(context: CallContext, args: LocalReporter_ReportDisplayArgs) async throws {
    let now = Date().timeIntervalSince1970 * 1000
    guard let startedAt = args.startedAt ?? processStart() else { return }
    let initialMs = args.initialAt - startedAt
    let fullMs = args.fullAt - startedAt
    guard args.epochAtZero > 0, startedAt > 0, args.fullAt <= now + 1000,
      initialMs >= 0, initialMs <= fullMs, fullMs <= 30_000
    else { return }
    try requireEnabled()
    let begin = Date(timeIntervalSince1970: startedAt / 1000)
    let root = SentrySDK.startTransaction(
      name: args.name, operation: "navigation", bindToScope: false)
    root.startTimestamp = begin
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
    root.finish(status: .ok)
  }

  private func checkValue(_ value: Double, _ unit: String?) throws {
    guard value.isFinite else { throw ReportError.invalidMetric }
    if let unit, unit.range(of: #"^[a-z][a-z0-9_]{0,14}\z"#, options: .regularExpression) == nil {
      throw ReportError.invalidMetric
    }
  }

  func setSpanAttributes(context: CallContext, args: LocalReporter_SetSpanAttributesArgs)
    async throws
  {
    let span = try running(args.trace)
    for (key, value) in args.attributes.telemetry { span.setData(value: value, key: key) }
  }

  func setMeasurement(context: CallContext, args: LocalReporter_SetMeasurementArgs) async throws {
    try checkValue(args.value, args.unit)
    guard !reserved(args.name),
      args.name.range(of: #"^[a-zA-Z][a-zA-Z0-9_.-]{0,63}\z"#, options: .regularExpression) != nil
    else { throw ReportError.invalidMetric }
    let span = try running(args.trace)
    let value = NSNumber(value: args.value)
    if let unit = args.unit {
      span.setMeasurement(name: args.name, value: value, unit: MeasurementUnit(unit: unit))
    } else {
      span.setMeasurement(name: args.name, value: value)
    }
  }

  func traceHeaders(context: CallContext, args: LocalReporter_TraceHeadersArgs) async throws
    -> ReportHeaders
  {
    let span = try running(args.trace)
    return ReportHeaders(
      sentryTrace: span.toTraceHeader().value(), baggage: span.baggageHttpHeader())
  }

  func finishTrace(context: CallContext, args: LocalReporter_FinishTraceArgs) async throws {
    let statuses: [SentrySpanStatus] = [
      .ok, .deadlineExceeded, .unauthenticated, .permissionDenied, .notFound, .resourceExhausted,
      .invalidArgument, .unimplemented, .unavailable, .internalError, .unknownError, .cancelled,
      .alreadyExists, .failedPrecondition, .aborted, .outOfRange, .dataLoss,
    ]
    guard let status = statuses.first(where: { $0.name == args.status }) else {
      throw ReportError.invalidTrace
    }
    let span = try running(args.trace)
    remove(span)
    for (key, value) in args.attributes?.telemetry ?? [:] { span.setData(value: value, key: key) }
    span.finish(status: status)
  }

  private func detach() {
    stopObservingLifecycle()
    if enabled { (boundScope as? ReporterScope)?.setPaused(false, for: self) }
    clearHistory()
    lastId = nil
    if requestedProfile && enabled { SentrySDK.stopProfiler() }
    requestedProfile = false
    if !enabled { active.removeAll() }
    boundScope = nil
    deployment = nil
    while let span = active.values.first {
      remove(span)
      span.finish(status: .cancelled)
    }
  }

  override func destroy() {
    detach()
    super.destroy()
  }

  private func checkedFiles(_ files: [ReportAttachment]) throws -> [Attachment] {
    guard files.count <= 4 else { throw ReportError.invalidAttachment }
    var remaining = 128 * 1024
    return try files.map { file in
      guard
        file.filename.range(
          of: #"\A[A-Za-z0-9][A-Za-z0-9._-]{0,127}\z"#, options: .regularExpression) != nil,
        ["text/plain", "application/json", "application/octet-stream", "image/png", "image/jpeg"]
          .contains(file.contentType),
        !file.data.isEmpty, file.data.count <= remaining
      else { throw ReportError.invalidAttachment }
      remaining -= file.data.count
      return Attachment(
        data: Data(file.data), filename: file.filename, contentType: file.contentType)
    }
  }

  private func severity(_ value: String) throws -> SentryLevel {
    switch value {
    case "debug": return .debug
    case "info", "log": return .info
    case "warning": return .warning
    case "error": return .error
    case "fatal": return .fatal
    default: throw ReportError.invalidLevel
    }
  }

  private func breadcrumb(_ item: ReportBreadcrumb) throws -> Breadcrumb {
    let level = try severity(item.level == "critical" ? "fatal" : item.level ?? "info")
    let crumb = Breadcrumb(level: level, category: item.category)
    crumb.message = item.message
    if let kind = item.kind, !kind.isEmpty { crumb.type = kind }
    if let ms = item.timestampMs {
      guard (0...253_402_300_799_999).contains(ms) else { throw ReportError.invalidTimestamp }
      crumb.timestamp = Date(timeIntervalSince1970: Double(ms) / 1000)
    }
    if let data = item.data {
      for (key, value) in data.fields { crumb.setData(value: value, key: key) }
    }
    return crumb
  }

  private func scope(for details: ReportContext) throws -> (Scope) -> Void {
    let span = try details.trace.map { try running($0) }
    try requireEnabled()
    let level = try details.level.map(severity)
    let breadcrumbs = try details.breadcrumbs.suffix(maxBreadcrumbs).map(breadcrumb)
    let layout = details.excludeScreen ? [] : layoutFiles(details, deployment: deployment)
    let files = try checkedFiles(details.attachments) + layout
    // let the sdk copy its app and os context before adding event-local data.
    return { scope in
      if let level { scope.setLevel(level) }
      if let extra = details.extra {
        for (key, value) in extra.fields { scope.setExtra(value: value, key: key) }
      }
      for file in files { scope.addAttachment(file) }
      applyContexts(details.contexts, to: scope)
      if !details.fingerprint.isEmpty { scope.setFingerprint(details.fingerprint) }
      if let span { scope.span = span }
      for flag in details.featureFlags { scope.addFeatureFlag(name: flag.key, result: flag.value) }
      let user = User()
      if let subject = details.user {
        if let id = subject.id, !id.isEmpty { user.userId = id }
        if let name = subject.username, !name.isEmpty { user.username = name }
        if let email = subject.email, !email.isEmpty { user.email = email }
        if let ip = subject.ipAddress, !ip.isEmpty { user.ipAddress = ip }
        if !subject.data.isEmpty {
          user.data = subject.data.reduce(into: [String: String]()) { $0[$1.key] = $1.value }
        }
      }
      scope.setUser(user)
      for tag in details.tags { scope.setTag(value: tag.value, key: tag.key) }
      for crumb in breadcrumbs { scope.addBreadcrumb(crumb) }
    }
  }

  private func eventId(_ id: SentryId) throws -> String {
    guard id != SentryId.empty else { throw NSError(domain: "SentryCapture", code: 1) }
    lastId = id.sentryIdString
    return id.sentryIdString
  }

  private func linkSourceMap(_ event: ScriptEvent, _ debugID: String?) -> DebugMeta? {
    let image = debugID.map { id in
      let info = DebugMeta()
      info.type = "sourcemap"
      info.codeFile = "app:///app.bundle.mjs"
      info.debugID = id
      return info
    }
    event.sourceMap = image
    return image
  }

  private func stacktrace(_ locations: [ReportFrame], _ image: DebugMeta?) -> SentryStacktrace? {
    guard !locations.isEmpty else { return nil }
    let frames = locations.map { item in
      let frame = Frame()
      frame.platform = "javascript"
      frame.fileName = item.file == "app.bundle.mjs" ? image?.codeFile ?? item.file : item.file
      frame.function = item.functionName.isEmpty ? nil : item.functionName
      frame.lineNumber = NSNumber(value: item.line)
      frame.columnNumber = NSNumber(value: item.column)
      frame.inApp = true
      return frame
    }
    return SentryStacktrace(frames: frames, registers: [:])
  }

  private func exception(
    _ name: String, _ message: String, _ locations: [ReportFrame], _ image: DebugMeta?
  ) -> Exception {
    let exception = Exception(value: message, type: name)
    exception.stacktrace = stacktrace(locations, image)
    return exception
  }

  func captureException(context: CallContext, args: LocalReporter_CaptureExceptionArgs) async throws
    -> String
  {
    let scope = try scope(for: args.details)
    // nserror capture replaces a stackless javascript exception's description with its code.
    let event = ScriptEvent(level: .error)
    event.excludeScreen = args.details.excludeScreen
    let image = linkSourceMap(event, args.bundleDebugId)
    let failure = exception(args.name, args.message, args.frames, image)
    let mechanism = Mechanism(type: args.request == nil ? "generic" : "auto.http.client.exact")
    mechanism.handled = true
    if let request = args.request {
      let http = SentryRequest()
      http.method = request.method
      http.url = request.route
      event.request = http
      mechanism.synthetic = true
    }
    failure.mechanism = mechanism
    event.exceptions =
      args.causes.map { exception($0.name, "Caused by " + $0.name, $0.frames, image) }
      + [failure]
    event.extra = ["code": args.code]
    return try eventId(SentrySDK.capture(event: event, block: scope))
  }

  func captureMessage(context: CallContext, args: LocalReporter_CaptureMessageArgs) async throws
    -> String
  {
    let event = ScriptEvent(level: .info)
    event.excludeScreen = args.details.excludeScreen
    event.message = SentryMessage(formatted: args.message)
    if !args.frames.isEmpty {
      event.caller = stacktrace(args.frames, linkSourceMap(event, args.bundleDebugId))
    }
    return try eventId(SentrySDK.capture(event: event, block: scope(for: args.details)))
  }

  func log(context: CallContext, args: LocalReporter_LogArgs) async throws {
    try requireEnabled()
    // the sdk still records direct calls when automatic collection is disabled.
    guard deployment?.enableLogs == true else { return }
    var fields: [String: Any] = args.attributes?.logFields ?? [:]
    if let trace = args.trace {
      let span = try running(trace)
      fields["report.trace"] = span.traceId.sentryIdString
      fields["report.span"] = span.spanId.sentrySpanIdString
    }
    let logger = SentrySDK.logger
    switch args.level {
    case "trace": logger.trace(args.message, attributes: fields)
    case "debug": logger.debug(args.message, attributes: fields)
    case "info": logger.info(args.message, attributes: fields)
    case "warn": logger.warn(args.message, attributes: fields)
    case "error": logger.error(args.message, attributes: fields)
    case "fatal": logger.fatal(args.message, attributes: fields)
    default: throw ReportError.invalidLevel
    }
  }

  func metric(context: CallContext, args: LocalReporter_MetricArgs) async throws {
    try checkValue(args.value, args.unit)
    try requireEnabled()
    guard deployment?.enableMetrics == true else { return }
    var options = SentryMetricOptions()
    if let unit = args.unit { options.unit = SentryUnit(rawValue: unit) }
    if let trace = args.trace {
      let scope = Scope()
      scope.span = try running(trace)
      options.scope = scope
    }
    options.attributes = args.attributes?.telemetry ?? [:]
    switch args.kind {
    case "count":
      guard let count = UInt(exactly: args.value), count <= 9_007_199_254_740_991 else {
        throw ReportError.invalidMetric
      }
      SentrySDK.metrics.count(args.name, value: count, options: options)
    case "gauge": SentrySDK.metrics.gauge(args.name, value: args.value, options: options)
    case "distribution":
      SentrySDK.metrics.distribution(args.name, value: args.value, options: options)
    default: throw ReportError.invalidMetric
    }
  }

  func feedback(context: CallContext, args: LocalReporter_FeedbackArgs) async throws {
    guard !args.message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    else { throw ReportError.invalidFeedback }
    let id = try args.eventId.map { value in
      let parsed = SentryId(uuidString: value)
      guard parsed != SentryId.empty, parsed.sentryIdString == value
      else { throw ReportError.invalidFeedback }
      return parsed
    }
    let files = try checkedFiles(args.attachments)
    try requireEnabled()
    SentrySDK.capture(
      feedback: SentryFeedback(
        message: args.message, name: args.name, email: args.email, source: .custom,
        associatedEventId: id, attachments: files))
  }

  private enum ReportError: Error {
    case inactive, sdkInUse, invalidDestination, invalidLimit
    case invalidTap, invalidLevel, invalidMetric, invalidFeedback, invalidTrace, invalidSampleRate,
      replayRequiresSessions, invalidReplayQuality, invalidTimeout, invalidAttachment,
      invalidTimestamp, invalidHangReportingMode
  }
}
