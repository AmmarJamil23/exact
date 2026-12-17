package exact.local.reporter

import exact.android.ExactModuleContext
import io.sentry.Breadcrumb
import io.sentry.Sentry
import io.sentry.SentryAttributes
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import io.sentry.SentryLogLevel
import io.sentry.android.core.SentryAndroid
import io.sentry.logger.SentryLogParameters
import io.sentry.metrics.SentryMetricsParameters
import io.sentry.protocol.Feedback
import io.sentry.protocol.Message
import io.sentry.protocol.SentryException
import io.sentry.protocol.SentryId
import io.sentry.protocol.SentryStackFrame
import io.sentry.protocol.SentryStackTrace
import io.sentry.protocol.User

private fun start(context: ExactModuleContext) {
    synchronized(Sentry::class.java) {
        if (!Sentry.isEnabled()) {
            val app = checkNotNull(context.androidContext).applicationContext
            SentryAndroid.init(app) { options ->
                options.dsn = "http://public@127.0.0.1:48761/1"
                options.environment = "development"
                // the local development apk has no version name.
                if (options.release == "${app.packageName}@null+0") {
                    options.release = "${app.packageName}@local"
                }
                options.dataCollection.userInfo = false
                options.isEnableAutoSessionTracking = false
                options.isEnableAutoActivityLifecycleTracing = false
                options.isEnableUserInteractionBreadcrumbs = false
                options.isEnableSystemEventBreadcrumbs = false
                options.isEnableActivityLifecycleBreadcrumbs = false
                options.isEnableAppLifecycleBreadcrumbs = false
                options.isEnableAppComponentBreadcrumbs = false
                options.isEnableNetworkEventBreadcrumbs = false
                options.logs.isEnabled = true
                options.metrics.isEnabled = true
                // the android event processor adds an installation id to events without a user.
                options.setBeforeSend { event, _ ->
                    val userId = event.getExtra("report.userId") as? String
                    event.removeExtra("report.userId")
                    event.user = userId?.let { User().apply { id = it } }
                    event.contexts.device?.id = null
                    event
                }
                options.setBeforeSendFeedback { event, _ ->
                    event.user = null
                    event.contexts.device?.id = null
                    event
                }
                options.logs.setBeforeSend { log ->
                    log.attributes?.remove("user.id")
                    log
                }
                options.metrics.setBeforeSend { metric, _ ->
                    metric.attributes?.remove("user.id")
                    metric
                }
            }
        }
    }
}

private fun capture(context: ExactModuleContext, details: ReportContext, event: SentryEvent): String {
    start(context)
    if (!details.userId.isNullOrEmpty()) event.setExtra("report.userId", details.userId)
    val id = Sentry.captureEvent(event) { scope ->
        scope.clearBreadcrumbs()
        for (tag in details.tags) scope.setTag(tag.key, tag.value)
        for (item in details.breadcrumbs) {
            scope.addBreadcrumb(Breadcrumb(item.message).apply { category = item.category })
        }
    }
    check(id != SentryId.EMPTY_ID)
    return id.toString()
}

suspend fun captureException(
    context: ExactModuleContext, name: String, message: String, code: Long, details: ReportContext,
    frames: List<ReportFrame>
): String = capture(context, details, SentryEvent().apply {
    level = SentryLevel.ERROR
    val exception = SentryException().also { it.type = name; it.value = message }
    if (frames.isNotEmpty()) {
        platform = "javascript"
        exception.stacktrace = SentryStackTrace(frames.map { frame ->
            SentryStackFrame().apply {
                platform = "javascript"
                filename = frame.file
                function = frame.functionName.ifEmpty { null }
                lineno = Math.toIntExact(frame.line)
                colno = Math.toIntExact(frame.column)
                setInApp(true)
            }
        })
    }
    exceptions = listOf(exception)
    setExtra("code", code)
})

suspend fun captureMessage(
    context: ExactModuleContext, message: String, details: ReportContext
): String = capture(context, details, SentryEvent().also {
    it.level = SentryLevel.INFO
    it.message = Message().apply { formatted = message }
})

private fun fields(attributes: List<ReportTag>): SentryAttributes =
    SentryAttributes.fromMap(attributes.associate { it.key to it.value })

suspend fun log(
    context: ExactModuleContext, level: String, message: String, attributes: List<ReportTag>
) {
    val severity = SentryLogLevel.values().first { it.name.lowercase() == level }
    start(context)
    val params = SentryLogParameters.create(fields(attributes))
    params.isMessageAlreadyFormatted = true
    Sentry.logger().log(severity, params, message)
}

suspend fun metric(
    context: ExactModuleContext, kind: String, name: String, value: Double, attributes: List<ReportTag>
) {
    require(value.isFinite())
    start(context)
    val params = SentryMetricsParameters.create(fields(attributes))
    when (kind) {
        "count" -> {
            require(value in 0.0..9_007_199_254_740_991.0 && value % 1.0 == 0.0)
            Sentry.metrics().count(name, value, null, params)
        }
        "gauge" -> Sentry.metrics().gauge(name, value, null, params)
        "distribution" -> Sentry.metrics().distribution(name, value, null, params)
        else -> error("Invalid metric")
    }
}

suspend fun feedback(context: ExactModuleContext, eventId: String, message: String) {
    val id = SentryId(eventId)
    require(id != SentryId.EMPTY_ID && id.toString() == eventId && message.isNotBlank())
    start(context)
    val feedback = Feedback(message).apply { setAssociatedEventId(id) }
    check(Sentry.feedback().capture(feedback) != SentryId.EMPTY_ID)
}
