package exact.local.reporter

import android.app.Activity
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import exact.android.ExactModuleContext
import io.sentry.Attachment
import io.sentry.Breadcrumb
import io.sentry.CustomSamplingContext
import io.sentry.Hint
import io.sentry.IScope
import io.sentry.ISpan
import io.sentry.ITransaction
import io.sentry.MeasurementUnit
import io.sentry.ProfileLifecycle
import io.sentry.PropagationContext
import io.sentry.ScopeBindingMode
import io.sentry.ScopeType
import io.sentry.ScreenshotStrategyType
import io.sentry.Sentry
import io.sentry.SentryAttributes
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import io.sentry.SentryLogLevel
import io.sentry.SentryLongDate
import io.sentry.SentryOptions
import io.sentry.SentryReplayOptions.SentryReplayQuality
import io.sentry.SpanContext
import io.sentry.SpanId
import io.sentry.SpanStatus
import io.sentry.TracesSamplingDecision
import io.sentry.TransactionContext
import io.sentry.TransactionOptions
import io.sentry.android.core.ContextUtils
import io.sentry.android.core.CurrentActivityHolder
import io.sentry.android.core.SentryAndroid
import io.sentry.cache.EnvelopeCache
import io.sentry.logger.SentryLogParameters
import io.sentry.metrics.SentryMetricsParameters
import io.sentry.protocol.DebugImage
import io.sentry.protocol.DebugMeta
import io.sentry.protocol.Feedback
import io.sentry.protocol.Mechanism
import io.sentry.protocol.Message
import io.sentry.protocol.Request
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryId
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import io.sentry.protocol.SentryThread
import io.sentry.protocol.User
import java.lang.ref.WeakReference
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine

private val destination = Regex("""(?:https://[A-Za-z0-9_]{1,128}@[A-Za-z0-9][A-Za-z0-9.-]*|http://[A-Za-z0-9_]{1,128}@127\.0\.0\.1)(?::[1-9][0-9]{0,4})?/(?:[A-Za-z0-9_-]+/)*[0-9]{1,20}""")

suspend fun initialize(context: ExactModuleContext, deployment: ReportDeployment) {
    val dsn = deployment.dsn
    require(dsn.length <= 512 && destination.matches(dsn) && java.net.URI(dsn).port <= 65535)
    require(deployment.errorSampleRate in 0.0..1.0)
    require(deployment.shutdownTimeout in 1L..10_000L)
    deployment.sessionTrackingIntervalMillis?.let { require(it in 0..9_007_199_254_740_991L) }
    require(deployment.maxBreadcrumbs in 0L..100L)
    deployment.maxCacheItems?.let { require(it in 1L..100L) }
    deployment.maxQueueSize?.let { require(it in 1L..100L) }
    require(deployment.tracesSampleRate in 0.0..1.0 && deployment.nativeProfileSampleRate in 0.0..1.0)
    deployment.webProfile?.let { require(it.sampleRate in 0.0..1.0) }
    deployment.androidAnr?.let {
        require(it.nonFatalSampleRate in 0.0..1.0 && it.profileSampleRate in 0.0..1.0)
        it.nonFatalThresholdMs?.let { ms -> require(ms in 300..9_007_199_254_740_991L) }
    }
    deployment.appHangTimeoutInterval?.let { require(it in 0.1..Int.MAX_VALUE.toDouble()) }
    deployment.replaysSessionQuality?.let { require(it in listOf("low", "medium", "high")) }
    deployment.metricKitHangReportingMode?.let { require(it in listOf("legacy", "flamegraphAttachment")) }
    for (replay in listOfNotNull(deployment.mobileReplay, deployment.webReplay)) {
        require(replay.sessionSampleRate in 0.0..1.0 && replay.onErrorSampleRate in 0.0..1.0)
    }
    if (deployment.mobileReplay != null) {
        Class.forName("io.sentry.android.replay.ReplayIntegration", false, ReportReplay::class.java.classLoader)
    }
    start(context, deployment)
}

suspend fun isEnabled(context: ExactModuleContext): Boolean = context.reporter().enabled

suspend fun lastEventId(context: ExactModuleContext): String? = context.reporter().lastEventId()

suspend fun shutdown(context: ExactModuleContext) {
    synchronized(Sentry::class.java) {
        val reporter = context.reporter()
        val owned = reporter.enabled
        reporter.detach()
        if (owned) Sentry.close()
    }
}

suspend fun crashedLastRun(context: ExactModuleContext): Boolean? {
    val reporter = context.reporter()
    if (!reporter.enabled || !reporter.settings().enableNativeCrashHandling) return null
    return Sentry.isCrashedLastRun()
}

suspend fun flush(context: ExactModuleContext, timeoutMs: Long) {
    require(timeoutMs in 1L..10_000L)
    if (context.reporter().enabled) Sentry.flush(timeoutMs)
}

suspend fun controlReplay(context: ExactModuleContext, action: String): Boolean {
    if (!context.reporter().replayConfigured || !context.reporter().enabled) return false
    val replay = Sentry.replay()
    when (action) {
        "start" -> replay.start()
        "startBuffering" -> replay.startBuffering()
        "stop" -> replay.stop()
        "pause" -> replay.pause()
        "resume" -> replay.resume()
        "pauseTouchTracking" -> replay.pauseTouchTracking()
        "resumeTouchTracking" -> replay.resumeTouchTracking()
        "flush" -> replay.flush()
        else -> return false
    }
    // wait behind the sdk's main queue command before a subsequent capture or screen change.
    return suspendCoroutine { continuation ->
        val posted = Handler(Looper.getMainLooper()).post { continuation.resume(true) }
        if (!posted) continuation.resume(false)
    }
}

suspend fun addBreadcrumb(context: ExactModuleContext, item: ReportBreadcrumb) {
    context.reporter().remember(item)
}

suspend fun addTap(context: ExactModuleContext, item: ReportBreadcrumb, threshold: Long, windowMs: Long): Boolean =
    context.reporter().tap(item, threshold, windowMs)

suspend fun getBreadcrumbs(context: ExactModuleContext): List<ReportBreadcrumb> = context.reporter().history()

suspend fun clearBreadcrumbs(context: ExactModuleContext) {
    context.reporter().clearHistory()
}

suspend fun controlProfiler(context: ExactModuleContext, running: Boolean): Boolean =
    context.reporter().controlProfiler(running)

// android's anr integration has no per-session pause.
suspend fun controlAppHangTracking(context: ExactModuleContext, paused: Boolean): Boolean = false

suspend fun replayId(context: ExactModuleContext): String? {
    if (!context.reporter().replayConfigured || !context.reporter().enabled) return null
    // the android hybrid sdk scope only exposes an id once the replay can be linked.
    var id: SentryId? = null
    Sentry.configureScope { id = it.replayId }
    return id?.takeUnless { it == SentryId.EMPTY_ID }?.toString()
}

private fun values(strings: List<ReportTag>, flags: List<ReportFlag>, numbers: List<ReportNumber>): Map<String, Any> = buildMap {
    for (field in strings) put(field.key, field.value)
    for (field in flags) put(field.key, field.value)
    for ((key, value) in numbers) {
        if (kotlin.math.abs(value) <= 9_007_199_254_740_991.0 && value % 1.0 == 0.0) put(key, value.toLong())
        else put(key, value)
    }
}

private fun ReportFields.values() = values(strings, flags, numbers)
private fun ReportSection.values() = values(strings, flags, numbers)
private fun reserved(key: String) = key.startsWith("sentry.") || key.startsWith("thread.") ||
    key == "user.id" || key == "report.trace" || key == "report.span"

private val logParameter = Regex("""sentry\.message\.parameter\.[0-9]+""")
private fun ReportFields?.telemetry(log: Boolean = false) = this?.values()?.toMutableMap()?.apply {
    keys.removeAll { reserved(it) && !(log && (it == "sentry.message.template" || logParameter.matches(it))) }
} ?: mutableMapOf()

// recovered crashes have the previous deployment's tags but no persisted scope.
private fun restoreUpdate(event: SentryEvent) {
    if (event.contexts.containsKey("ota_updates")) return
    val embedded = event.getTag("expo-is-embedded-update")?.toBooleanStrictOrNull() ?: return
    event.contexts["ota_updates"] = buildMap<String, Any> {
        put("is_enabled", true)
        put("is_embedded_launch", embedded)
        put("is_emergency_launch", event.getTag("expo.updates.emergency_launch") == "true")
        for (key in listOf("update_id", "channel", "runtime_version")) {
            event.getTag("expo.updates.$key")?.let { put(key, it) }
        }
    }
}

// the callback belongs to the process sdk and survives recreation of an activity.
private class ReporterFilter(val deployment: ReportDeployment, val lifecycle: ActivityState?) : SentryOptions.BeforeSendCallback {
    override fun execute(event: SentryEvent, hint: Hint): SentryEvent {
        restoreUpdate(event)
        if (hint.get("report.handled") == true) {
            val caller = hint.get("report.caller") as? SentryThread
            val host = event.threads.orEmpty()
            for (thread in host) {
                // the reporter worker did not crash. these are snapshots of the host.
                thread.isCrashed = false
                if (caller != null) thread.isCurrent = false
                thread.stacktrace?.frames?.forEach { if (it.platform == null) it.platform = "java" }
            }
            if (caller != null) event.threads = listOf(caller) + host
        }
        // the android event processor adds an installation id to events without a user.
        event.user = hint.get("report.user") as? User
        event.contexts.device?.id = null
        return event
    }
}

private fun start(context: ExactModuleContext, deployment: ReportDeployment) {
    synchronized(Sentry::class.java) {
        val reporter = context.reporter()
        if (reporter.enabled) {
            check(reporter.settings() == deployment) { "Different reporting settings are already active" }
            return
        }
        if (!Sentry.isEnabled()) {
            val host = checkNotNull(context.androidContext)
            val app = host.applicationContext
            SentryAndroid.init(app) { options ->
                options.dsn = deployment.dsn
                options.environment = deployment.environment
                if (MAPPING_ID.isNotEmpty()) options.proguardUuid = MAPPING_ID
                deployment.release?.let { options.release = it }
                deployment.dist?.let { options.dist = it }
                deployment.tags.forEach { options.setTag(it.key, it.value) }
                // the local development apk has no version name.
                if (options.release == "${app.packageName}@null+0") {
                    options.release = "${app.packageName}@local"
                }
                options.dataCollection.userInfo = false
                // crash recovery must not reuse the scope of the last handled event.
                options.isEnableScopePersistence = false
                val crashes = deployment.enableNativeCrashHandling
                options.isEnableUncaughtExceptionHandler = crashes
                options.isEnableNdk = crashes
                options.isAnrEnabled = crashes
                options.isTombstoneEnabled = crashes && deployment.enableTombstone
                options.isReportHistoricalTombstones =
                    options.isTombstoneEnabled && deployment.enableHistoricalTombstoneReporting
                options.isAttachRawTombstone = false
                options.isAttachAnrThreadDump = false
                options.isAttachThreads = deployment.attachThreads
                options.isAttachStacktrace = deployment.attachThreads
                // the sdk's screenshot masks do not cover text drawn on the exact canvas.
                options.isAttachScreenshot = false
                options.isAttachViewHierarchy = deployment.mobileViewHierarchy
                options.setBeforeViewHierarchyCaptureCallback { _, hint, debounced ->
                    !debounced && hint.get("report.excludeScreen") != true
                }
                options.isEnableAnrFingerprinting = deployment.enableAnrFingerprinting
                deployment.androidAnr?.takeIf { crashes }?.let { anr ->
                    anr.nonFatalThresholdMs?.let { options.nonFatalAnrThresholdMs = it }
                    options.nonFatalAnrSampleRate = anr.nonFatalSampleRate
                    options.anrProfilingSampleRate = anr.profileSampleRate
                }
                options.isEnableAutoSessionTracking = deployment.trackSessions
                options.shutdownTimeoutMillis = deployment.shutdownTimeout
                options.maxBreadcrumbs = deployment.maxBreadcrumbs.toInt()
                deployment.maxCacheItems?.let { options.maxCacheItems = it.toInt() }
                deployment.maxQueueSize?.let { options.maxQueueSize = it.toInt() }
                deployment.sessionTrackingIntervalMillis?.let { options.sessionTrackingIntervalMillis = it }
                if (options.isEnableAutoSessionTracking) {
                    // the sdk moves the old session on its executor. wait on the module worker
                    // before foreground tracking writes a new session to the same file.
                    options.sessionFlushTimeoutMillis = 1000
                    options.addIntegration { _, settings ->
                        val cache = settings.envelopeDiskCache as? EnvelopeCache
                        if (cache?.waitPreviousSessionFlush() == false) {
                            settings.isEnableAutoSessionTracking = false
                        }
                    }
                }
                options.isEnableAutoActivityLifecycleTracing = false
                options.isEnableUserInteractionBreadcrumbs = false
                options.isEnableSystemEventBreadcrumbs = false
                options.isEnableActivityLifecycleBreadcrumbs = false
                options.isEnableAppLifecycleBreadcrumbs = false
                options.isEnableAppComponentBreadcrumbs = false
                options.isEnableNetworkEventBreadcrumbs = false
                val lifecycle = if (host is Activity) observeActivity(host, options, deployment) else null
                deployment.mobileReplay?.let { replay ->
                    // exact draws text on a canvas. a view-only mask cannot see those glyphs.
                    options.sessionReplay.screenshotStrategy = ScreenshotStrategyType.CANVAS
                    options.sessionReplay.isNetworkCaptureBodies = false
                    options.sessionReplay.isCaptureSurfaceViews = false
                    deployment.replaysSessionQuality?.let {
                        options.sessionReplay.quality = SentryReplayQuality.valueOf(it.uppercase())
                    }
                    options.sessionReplay.sessionSampleRate = replay.sessionSampleRate
                    options.sessionReplay.onErrorSampleRate = replay.onErrorSampleRate
                }
                options.setBeforeSendReplay { event, _ ->
                    event.user = null
                    event.contexts.device?.id = null
                    event
                }
                options.isSendClientReports = deployment.sendClientReports
                options.logs.isEnabled = deployment.enableLogs
                options.metrics.isEnabled = deployment.enableMetrics
                if (deployment.errorSampleRate < 1.0) options.sampleRate = deployment.errorSampleRate
                options.tracesSampleRate = deployment.tracesSampleRate
                if (deployment.tracesSampleRate > 0) {
                    options.setTracesSampler { it.customSamplingContext?.get("report.rate") as? Double }
                }
                if (host is Activity && deployment.tracesSampleRate != 0.0) trackDrawnFrames(host, options)
                val profileRate = deployment.nativeProfileSampleRate
                if (profileRate > 0 && (deployment.manualProfiling || deployment.tracesSampleRate != 0.0)) {
                    options.profileSessionSampleRate = profileRate
                    options.profileLifecycle = if (deployment.manualProfiling) ProfileLifecycle.MANUAL else ProfileLifecycle.TRACE
                }
                options.setBeforeSend(ReporterFilter(deployment, lifecycle))
                options.setBeforeSendFeedback { event, _ ->
                    event.user = null
                    event.contexts.device?.id = null
                    event
                }
                options.setBeforeSendTransaction { transaction, _ ->
                    transaction.user = null
                    transaction.contexts.device?.id = null
                    transaction
                }
                options.logs.setBeforeSend { log ->
                    log.attributes?.remove("user.id")
                    val trace = log.attributes?.remove("report.trace")?.value as? String
                    val span = log.attributes?.remove("report.span")?.value as? String
                    if (trace != null && span != null) {
                        log.traceId = SentryId(trace)
                        log.spanId = SpanId(span)
                    }
                    log
                }
                options.metrics.setBeforeSend { metric, _ ->
                    metric.attributes?.remove("user.id")
                    val trace = metric.attributes?.remove("report.trace")?.value as? String
                    val span = metric.attributes?.remove("report.span")?.value as? String
                    if (trace != null && span != null) {
                        metric.traceId = SentryId(trace)
                        metric.spanId = SpanId(span)
                    }
                    metric
                }
            }
            check(Sentry.isEnabled())
            if (host is Activity && deployment.mobileViewHierarchy) {
                // manual startup can miss the first onresume. the sdk clears its weak reference on pause.
                Handler(Looper.getMainLooper()).post {
                    val holder = CurrentActivityHolder.getInstance()
                    if (!host.isDestroyed && !host.isFinishing && ContextUtils.isForegroundImportance() &&
                        holder.activity == null && Sentry.isEnabled()
                    ) {
                        holder.setActivity(host)
                    }
                }
            }
            Sentry.configureScope(ScopeType.GLOBAL) { scope ->
                for (section in deployment.contexts) scope.setContexts(section.name, section.values())
            }
        }
        val scope = checkNotNull(globalScope())
        val filter = scope.options.beforeSend as? ReporterFilter
        check(filter != null && filter.deployment == deployment) {
            "Different reporting settings are already active"
        }
        reporter.enable(scope, filter)
    }
}

private fun globalScope(): IScope? {
    if (!Sentry.isEnabled()) return null
    var current: IScope? = null
    Sentry.configureScope(ScopeType.GLOBAL) { current = it }
    return current
}

private class RunningSpan(val span: ISpan, val transaction: ITransaction)

private class ReporterSession : AutoCloseable {
    @Volatile private var owner: WeakReference<IScope>? = null
    val enabled: Boolean get() {
        val bound = owner?.get() ?: return false
        return globalScope() === bound
    }
    @Volatile private var deployment: ReportDeployment? = null
    val replayConfigured get() = deployment?.mobileReplay != null && Build.VERSION.SDK_INT >= 26
    val nativeTree get() = deployment?.mobileViewHierarchy == true
    val maxBreadcrumbs get() = deployment?.maxBreadcrumbs?.toInt() ?: 0
    private var manualProfiling = false
    private var requested = false
    private val breadcrumbs = ArrayDeque<ReportBreadcrumb>()
    private var lifecycle: AutoCloseable? = null
    private val taps = ArrayDeque<Long>()
    private var tapTarget: String? = null
    private var lastId: String? = null
    private val active = mutableMapOf<String, RunningSpan>()
    private var closed = false

    @Synchronized fun enable(scope: IScope, filter: ReporterFilter) {
        check(!closed)
        active.clear()
        val deployment = filter.deployment
        this.deployment = deployment
        manualProfiling = deployment.manualProfiling && deployment.nativeProfileSampleRate > 0 &&
            scope.options.profileLifecycle == ProfileLifecycle.MANUAL && scope.options.isContinuousProfilingEnabled
        requested = false
        clearHistory()
        lastId = null
        val binding = WeakReference(scope)
        owner = binding
        lifecycle?.close()
        lifecycle = filter.lifecycle?.observeChanges { state ->
            synchronized(this) {
                if (owner === binding && enabled) {
                    taps.clear()
                    val data = ReportFields(
                        strings = listOf(ReportTag(key = "state", value = state)), flags = emptyList(), numbers = emptyList()
                    )
                    append(ReportBreadcrumb(
                        category = "app.lifecycle", message = state, kind = "navigation", level = "info",
                        timestampMs = null, data = data
                    ))
                }
            }
        }
    }

    @Synchronized fun settings(): ReportDeployment {
        check(enabled)
        return checkNotNull(deployment)
    }

    @Synchronized fun lastEventId(): String? = if (enabled) lastId else null

    @Synchronized fun receipt(id: SentryId): String {
        check(id != SentryId.EMPTY_ID)
        return id.toString().also { if (enabled) lastId = it }
    }

    @Synchronized fun remember(item: ReportBreadcrumb) {
        check(enabled)
        append(item)
        if (item.category in listOf("navigation", "gesture", "touch")) taps.clear()
    }

    private fun append(item: ReportBreadcrumb) {
        if (maxBreadcrumbs == 0) return
        item.breadcrumb()
        breadcrumbs.addLast(item.copy(timestampMs = item.timestampMs ?: System.currentTimeMillis()))
        if (breadcrumbs.size > maxBreadcrumbs) breadcrumbs.removeFirst()
    }

    @Synchronized fun history(): List<ReportBreadcrumb> = if (enabled) breadcrumbs.toList() else emptyList()

    @Synchronized fun clearHistory() {
        breadcrumbs.clear()
        taps.clear()
        tapTarget = null
    }

    @Synchronized fun tap(item: ReportBreadcrumb, threshold: Long, windowMs: Long): Boolean {
        check(enabled)
        require(item.category == "touch" &&
            item.message.matches(Regex("""[a-zA-Z_][a-zA-Z0-9_-]{0,63}\.[a-zA-Z_][a-zA-Z0-9_-]{0,63}""")))
        require(threshold in 2L..20L && windowMs in 1L..10_000L)
        append(item)
        if (maxBreadcrumbs == 0) return false
        val target = "${item.message}:$threshold:$windowMs"
        if (tapTarget != target) taps.clear()
        tapTarget = target
        val now = SystemClock.elapsedRealtime()
        while (taps.isNotEmpty() && now - taps.first() > windowMs) taps.removeFirst()
        taps.addLast(now)
        if (taps.size < threshold) return false
        taps.clear()
        return true
    }

    @Synchronized fun controlProfiler(running: Boolean): Boolean {
        if (!manualProfiling || !enabled || (!running && !requested)) return false
        if (running) Sentry.startProfiler() else Sentry.stopProfiler()
        requested = running
        return true
    }

    @Synchronized fun begin(
        name: String, operation: String, parent: ReportTrace?, remote: ReportParent?, sampleRate: Double?
    ): ReportTrace {
        check(!closed && active.size < 64)
        if (sampleRate != null) require(sampleRate in 0.0..1.0 && parent == null && remote?.sampled == null)
        fun options() = TransactionOptions().apply {
            scopeBindingMode = ScopeBindingMode.OFF
            if (sampleRate != null) customSamplingContext = CustomSamplingContext().apply {
                set("report.rate", sampleRate)
            }
        }
        val owner = parent?.let { running(it) }
        val transaction = when {
            remote != null -> {
                require(parent == null && remote.traceId.matches(Regex("[a-f0-9]{32}")) &&
                    remote.parentSpanId.matches(Regex("[a-f0-9]{16}")) &&
                    remote.traceId.any { it != '0' } && remote.parentSpanId.any { it != '0' })
                val sampled = if (settings().tracesSampleRate > 0) remote.sampled else false
                val incoming = TransactionContext(
                    SentryId(remote.traceId), SpanId(), SpanId(remote.parentSpanId),
                    sampled?.let { TracesSamplingDecision(it) }, null,
                )
                incoming.name = name
                incoming.operation = operation
                Sentry.startTransaction(incoming, options())
            }
            owner != null -> owner.transaction
            else -> Sentry.startTransaction(name, operation, options())
        }
        val span = owner?.span?.startChild(operation, name) ?: transaction
        val trace = span.spanContext
        val id = trace.spanId.toString()
        check(!span.isNoOp && !span.isFinished && id !in active)
        active[id] = RunningSpan(span, transaction)
        return ReportTrace(traceId = trace.traceId.toString(), spanId = id, sampled = span.isSampled == true)
    }

    @Synchronized fun running(trace: ReportTrace): RunningSpan {
        check(enabled)
        val current = checkNotNull(active[trace.spanId])
        check(current.span.spanContext.traceId.toString() == trace.traceId)
        return current
    }

    @Synchronized fun take(trace: ReportTrace): ISpan {
        val span = running(trace).span
        val ending = mutableSetOf(trace.spanId)
        // insertion order guarantees a parent precedes all its children.
        for ((id, current) in active) {
            if (current.span.spanContext.parentSpanId?.toString() in ending) ending.add(id)
        }
        for (id in ending.toList().asReversed()) {
            val current = active.remove(id)
            if (id != trace.spanId) current?.span?.finish(SpanStatus.CANCELLED)
        }
        return span
    }

    fun detach() {
        val pending = synchronized(this) {
            lifecycle?.close()
            lifecycle = null
            clearHistory()
            lastId = null
            if (requested) controlProfiler(false)
            if (!enabled) active.clear()
            owner = null
            deployment = null
            active.values.toList().asReversed().also { active.clear() }
        }
        for (current in pending) current.span.finish(SpanStatus.CANCELLED)
    }

    override fun close() {
        synchronized(this) { closed = true }
        detach()
    }
}

private fun ExactModuleContext.reporter() = sessionResource(ReporterSession::class.java, ::ReporterSession)

suspend fun beginTrace(
    context: ExactModuleContext, name: String, operation: String, parent: ReportTrace?, remote: ReportParent?,
    sampleRate: Double?
): ReportTrace {
    check(context.reporter().enabled)
    return context.reporter().begin(name, operation, parent, remote, sampleRate)
}

suspend fun reportDisplay(
    context: ExactModuleContext, name: String, epochAtZero: Double, startedAt: Double?,
    initialAt: Double, fullAt: Double
) {
    val now = System.currentTimeMillis().toDouble()
    val startedAtMs = when {
        startedAt != null -> startedAt
        Build.VERSION.SDK_INT >= 24 -> now - (SystemClock.elapsedRealtime() - android.os.Process.getStartElapsedRealtime())
        else -> return
    }
    val initialMs = initialAt - startedAtMs
    val fullMs = fullAt - startedAtMs
    if (!(epochAtZero > 0 && startedAtMs > 0 && fullAt <= now + 1000 &&
            initialMs >= 0 && initialMs <= fullMs && fullMs <= 30_000)) return
    check(context.reporter().enabled)
    val begin = (startedAtMs * 1_000_000).toLong()
    fun at(ms: Double) = SentryLongDate(begin + (ms * 1_000_000).toLong())
    val root = Sentry.startTransaction(name, "navigation", TransactionOptions().apply {
        startTimestamp = at(0.0)
        scopeBindingMode = ScopeBindingMode.OFF
    })
    fun mark(stage: String, label: String, elapsed: Double) {
        val child = root.startChild("ui.load.${stage}_display", label, at(0.0))
        root.setMeasurement("time_to_${stage}_display", elapsed, MeasurementUnit.Duration.MILLISECOND)
        child.finish(SpanStatus.OK, at(elapsed))
    }
    mark("initial", "Time To Initial Display", initialMs)
    mark("full", "Time To Full Display", fullMs)
    root.finish(SpanStatus.OK, at(fullMs))
}

private fun checkValue(value: Double, unit: String?) {
    require(value.isFinite() && (unit == null || unit.matches(Regex("[a-z][a-z0-9_]{0,14}"))))
}

suspend fun setSpanAttributes(context: ExactModuleContext, trace: ReportTrace, attributes: ReportFields) {
    val span = context.reporter().running(trace).span
    for ((key, value) in attributes.telemetry()) span.setData(key, value)
}

suspend fun setMeasurement(
    context: ExactModuleContext, trace: ReportTrace, name: String, value: Double, unit: String?
) {
    checkValue(value, unit)
    require(name.matches(Regex("[a-zA-Z][a-zA-Z0-9_.-]{0,63}")) && !reserved(name))
    val root = context.reporter().running(trace).transaction
    if (unit == null) root.setMeasurement(name, value)
    else root.setMeasurement(name, value, MeasurementUnit.Custom(unit))
}

suspend fun traceHeaders(context: ExactModuleContext, trace: ReportTrace): ReportHeaders {
    val span = context.reporter().running(trace).span
    return ReportHeaders(
        sentryTrace = span.toSentryTrace().value,
        baggage = span.toBaggageHeader(null)?.value
    )
}

suspend fun finishTrace(
    context: ExactModuleContext, trace: ReportTrace, status: String, attributes: ReportFields?
) {
    val outcome = SpanStatus.values().first { it != SpanStatus.UNKNOWN && it.name.lowercase() == status }
    val span = context.reporter().take(trace)
    for ((key, value) in attributes.telemetry()) span.setData(key, value)
    span.finish(outcome)
}

private fun checkedFiles(files: List<ReportAttachment>): List<Attachment> {
    require(files.size <= 4)
    var remaining = 128 * 1024
    return files.map { file ->
        require(file.filename.matches(Regex("[A-Za-z0-9][A-Za-z0-9._-]{0,127}")))
        require(file.contentType in listOf("text/plain", "application/json", "application/octet-stream", "image/png", "image/jpeg"))
        require(file.data.size in 1..remaining)
        remaining -= file.data.size
        Attachment(file.data, file.filename, file.contentType)
    }
}

private fun severity(level: String): SentryLevel =
    if (level == "log") SentryLevel.INFO else SentryLevel.values().first { it.name.lowercase() == level }

private fun ReportBreadcrumb.breadcrumb(): Breadcrumb {
    val item = timestampMs?.let {
        require(it in 0L..253_402_300_799_999L)
        Breadcrumb(it)
    } ?: Breadcrumb()
    item.message = message
    item.category = category
    if (!kind.isNullOrEmpty()) item.type = kind
    item.level = if (level == "critical") SentryLevel.FATAL else severity(level ?: "info")
    data?.values()?.forEach { (key, value) -> item.setData(key, value) }
    return item
}

private fun capture(
    context: ExactModuleContext, details: ReportContext, event: SentryEvent, caller: SentryThread? = null
): String {
    val reporter = context.reporter()
    check(reporter.enabled)
    details.level?.let { event.level = severity(it) }
    for (item in details.breadcrumbs.takeLast(reporter.maxBreadcrumbs)) event.addBreadcrumb(item.breadcrumb())
    val layout = if (details.excludeScreen) emptyList() else layoutFiles(details, reporter.nativeTree)
    val attachments = checkedFiles(details.attachments) + layout
    val hint = Hint()
    // supplying threads on the event would prevent the sdk from collecting host threads.
    hint.set("report.handled", true)
    if (details.excludeScreen) hint.set("report.excludeScreen", true)
    if (caller != null) hint.set("report.caller", caller)
    details.user?.let { subject ->
        val user = User().apply {
            id = subject.id?.ifEmpty { null }
            username = subject.username?.ifEmpty { null }
            email = subject.email?.ifEmpty { null }
            ipAddress = subject.ipAddress?.ifEmpty { null }
            if (subject.data.isNotEmpty()) data = subject.data.associate { it.key to it.value }
        }
        if (user.id != null || user.username != null || user.email != null || user.ipAddress != null) {
            hint.set("report.user", user)
        }
    }
    details.extra?.values()?.forEach { (key, value) -> event.setExtra(key, value) }
    if (details.fingerprint.isNotEmpty()) event.fingerprints = details.fingerprint
    for (section in details.contexts) event.contexts[section.name] = section.values()
    val current = details.trace?.let { context.reporter().running(it) }
    val id = Sentry.captureEvent(event, hint) { scope ->
        for (file in attachments) scope.addAttachment(file)
        for (flag in details.featureFlags) {
            scope.addFeatureFlag(flag.key, flag.value)
            current?.span?.addFeatureFlag(flag.key, flag.value)
        }
        if (current != null) {
            // the sdk writes a newly buffered replay id into the current transaction's baggage.
            scope.setTransaction(current.transaction)
            event.transaction = current.transaction.name
            event.contexts.setTrace(SpanContext(current.span.spanContext))
        } else {
            scope.setPropagationContext(PropagationContext())
        }
        for (tag in details.tags) event.setTag(tag.key, tag.value)
    }
    return reporter.receipt(id)
}

private fun SentryEvent.linkSourceMap(bundleDebugId: String?): DebugImage? {
    if (bundleDebugId == null) return null
    val image = DebugImage().apply {
        type = "sourcemap"
        codeFile = "app:///app.bundle.mjs"
        debugId = bundleDebugId
    }
    debugMeta = DebugMeta().apply { images = mutableListOf(image) }
    return image
}

private fun scriptStack(frames: List<ReportFrame>, image: DebugImage?) = SentryStackTrace(frames.map { frame ->
    SentryStackFrame().apply {
        platform = "javascript"
        filename = frame.file
        if (frame.file == "app.bundle.mjs") absPath = image?.codeFile
        function = frame.functionName.ifEmpty { null }
        lineno = Math.toIntExact(frame.line)
        colno = Math.toIntExact(frame.column)
        setInApp(true)
    }
})

private fun exception(name: String, message: String, frames: List<ReportFrame>, image: DebugImage?) = SentryException().apply {
    type = name
    value = message
    if (frames.isNotEmpty()) stacktrace = scriptStack(frames, image)
}

suspend fun captureException(
    context: ExactModuleContext, name: String, message: String, code: Long, details: ReportContext,
    frames: List<ReportFrame>, causes: List<ReportCause>, bundleDebugId: String?, request: ReportRequest?
): String = capture(context, details, SentryEvent().apply {
    level = SentryLevel.ERROR
    platform = "javascript"
    val image = linkSourceMap(bundleDebugId)
    val failure = exception(name, message, frames, image)
    failure.mechanism = Mechanism().apply {
        type = if (request == null) "generic" else "auto.http.client.exact"
        isHandled = true
        if (request != null) synthetic = true
    }
    if (request != null) {
        this.request = Request().apply {
            method = request.method
            url = request.route
        }
    }
    exceptions = causes.map { exception(it.name, "Caused by ${it.name}", it.frames, image) } + failure
    setExtra("code", code)
})

suspend fun captureMessage(
    context: ExactModuleContext, message: String, details: ReportContext, frames: List<ReportFrame>, bundleDebugId: String?
): String {
    val event = SentryEvent().apply {
        level = SentryLevel.INFO
        this.message = Message().apply { formatted = message }
    }
    if (frames.isEmpty()) return capture(context, details, event)
    event.platform = "javascript"
    val image = event.linkSourceMap(bundleDebugId)
    val caller = SentryThread().apply {
        id = 0L
        name = "Ibex"
        isCurrent = true
        isCrashed = false
        stacktrace = scriptStack(frames, image)
    }
    return capture(context, details, event, caller)
}

private fun ExactModuleContext.fields(attributes: ReportFields?, trace: ReportTrace?, log: Boolean = false): SentryAttributes {
    val fields = attributes.telemetry(log)
    if (trace != null) {
        val live = reporter().running(trace).span.spanContext
        fields["report.trace"] = live.traceId.toString()
        fields["report.span"] = live.spanId.toString()
    }
    return SentryAttributes.fromMap(fields)
}

suspend fun log(
    context: ExactModuleContext, level: String, message: String, attributes: ReportFields?,
    trace: ReportTrace?
) {
    val severity = SentryLogLevel.values().first { it.name.lowercase() == level }
    // the sdk switches control automatic integrations. direct calls always record.
    if (!context.reporter().settings().enableLogs) return
    val params = SentryLogParameters.create(context.fields(attributes, trace, log = true))
    params.isMessageAlreadyFormatted = true
    Sentry.logger().log(severity, params, message)
}

suspend fun metric(
    context: ExactModuleContext, kind: String, name: String, value: Double, unit: String?,
    attributes: ReportFields?, trace: ReportTrace?
) {
    checkValue(value, unit)
    if (!context.reporter().settings().enableMetrics) return
    val params = SentryMetricsParameters.create(context.fields(attributes, trace))
    when (kind) {
        "count" -> {
            require(value in 0.0..9_007_199_254_740_991.0 && value % 1.0 == 0.0)
            Sentry.metrics().count(name, value, unit, params)
        }
        "gauge" -> Sentry.metrics().gauge(name, value, unit, params)
        "distribution" -> Sentry.metrics().distribution(name, value, unit, params)
        else -> error("Invalid metric")
    }
}

suspend fun feedback(
    context: ExactModuleContext, eventId: String?, message: String, name: String?, email: String?,
    attachments: List<ReportAttachment>,
) {
    require(message.isNotBlank())
    val feedback = Feedback(message)
    if (eventId != null) {
        val id = SentryId(eventId)
        require(id != SentryId.EMPTY_ID && id.toString() == eventId)
        feedback.setAssociatedEventId(id)
    }
    feedback.setName(name)
    feedback.setContactEmail(email)
    val hint = Hint.withAttachments(checkedFiles(attachments))
    check(context.reporter().enabled)
    check(Sentry.feedback().capture(feedback, hint) != SentryId.EMPTY_ID)
}
