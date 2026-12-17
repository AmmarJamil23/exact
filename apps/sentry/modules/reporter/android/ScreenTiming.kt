package exact.local.reporter

import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationStartInfo
import android.os.Build
import android.os.SystemClock
import exact.android.ExactModuleContext
import io.sentry.MeasurementUnit
import io.sentry.ScopeBindingMode
import io.sentry.Sentry
import io.sentry.SentryLongDate
import io.sentry.SpanStatus
import io.sentry.TransactionOptions
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine

internal class Launch(val kind: String, val startedAt: Double, val drawnMs: Double, val createdMs: Double?)

// android has one startup listener per process. leave it to the app. the call's timers
// retire with its window and binder reads resume off the ui thread.
@android.annotation.TargetApi(35)
private suspend fun firstDraw(context: ExactModuleContext, manager: ActivityManager): ApplicationStartInfo? {
    fun latest() = manager.getHistoricalProcessStartReasons(1).firstOrNull()
    var info = latest() ?: return null
    val launch = info.startupTimestamps[ApplicationStartInfo.START_TIMESTAMP_LAUNCH] ?: return null
    for (delay in listOf(64.0, 256.0, 1024.0, 4096.0)) {
        if (info.startupState != ApplicationStartInfo.STARTUP_STATE_STARTED) break
        suspendCoroutine<Unit> { ready ->
            context.after(delay) { java.util.concurrent.ForkJoinPool.commonPool().execute { ready.resume(Unit) } }
        }
        info = latest() ?: return null
        if (info.startupTimestamps[ApplicationStartInfo.START_TIMESTAMP_LAUNCH] != launch) return null
    }
    return info.takeIf { it.startupState == ApplicationStartInfo.STARTUP_STATE_FIRST_FRAME_DRAWN }
}

// activity manager can return the current launch before it has a pid or a first frame.
// a cold launch must bracket this process's birth. a warm one needs an exact pid.
@android.annotation.TargetApi(35)
internal suspend fun launchInfo(context: ExactModuleContext): Launch? {
    val manager = context.androidContext?.getSystemService(ActivityManager::class.java) ?: return null
    val info = try {
        firstDraw(context, manager)
    } catch (_: RuntimeException) { null } ?: return null
    val pid = android.os.Process.myPid()
    if (info.processName != Application.getProcessName() || (info.pid != 0 && info.pid != pid)) return null
    val times = info.startupTimestamps
    val launch = times[ApplicationStartInfo.START_TIMESTAMP_LAUNCH]?.div(1_000_000.0) ?: return null
    val frame = times[ApplicationStartInfo.START_TIMESTAMP_FIRST_FRAME]?.div(1_000_000.0) ?: return null
    val birth = android.os.Process.getStartUptimeMillis().toDouble()
    val uptime = SystemClock.uptimeMillis()
    if (launch <= 0 || frame <= launch || frame > uptime + 1 || frame - launch > 30_000) return null
    val start = System.currentTimeMillis() - (uptime - launch)
    return when (info.startType) {
        ApplicationStartInfo.START_TYPE_COLD -> {
            val created = times[ApplicationStartInfo.START_TIMESTAMP_APPLICATION_ONCREATE]?.div(1_000_000.0)
                ?: return null
            if (launch <= birth && birth <= created && created <= frame)
                Launch("cold", start, frame - launch, created - launch) else null
        }
        ApplicationStartInfo.START_TYPE_WARM -> {
            if (info.pid == pid && launch >= birth) Launch("warm", start, frame - launch, null) else null
        }
        else -> null
    }
}

internal fun sendDisplay(name: String, startedAt: Double?, initialAt: Double, fullAt: Double, launch: Launch?) {
    val startedAtMs = when {
        startedAt != null -> startedAt
        launch != null -> launch.startedAt
        Build.VERSION.SDK_INT >= 24 -> System.currentTimeMillis().toDouble() -
            (SystemClock.elapsedRealtime() - android.os.Process.getStartElapsedRealtime())
        else -> return
    }
    if (!(startedAtMs > 0 && initialAt >= startedAtMs && fullAt - startedAtMs <= 30_000)) return
    val initialMs = maxOf(initialAt - startedAtMs, launch?.drawnMs ?: 0.0)
    val fullMs = maxOf(fullAt - startedAtMs, initialMs)
    val begin = (startedAtMs * 1_000_000).toLong()
    fun at(ms: Double) = SentryLongDate(begin + (ms * 1_000_000).toLong())
    val root = Sentry.startTransaction(name, if (launch == null) "navigation" else "ui.load", TransactionOptions().apply {
        startTimestamp = at(0.0)
        scopeBindingMode = ScopeBindingMode.OFF
    })
    if (launch != null) {
        val op = "app.start." + launch.kind
        val label = if (launch.kind == "cold") "Cold Start" else "Warm Start"
        val child = root.startChild(op, label, at(0.0))
        root.setData("exact.initial_frame_ms", initialAt - startedAtMs)
        root.setData("exact.ready_frame_ms", fullAt - startedAtMs)
        launch.createdMs?.let { elapsed ->
            if (elapsed > 0 && elapsed < launch.drawnMs) {
                child.startChild(op, "Launch to Application onCreate", at(0.0)).finish(SpanStatus.OK, at(elapsed))
                child.startChild(op, "Application onCreate to First Frame", at(elapsed)).finish(SpanStatus.OK, at(launch.drawnMs))
            }
        }
        root.setMeasurement("app_start_" + launch.kind, launch.drawnMs, MeasurementUnit.Duration.MILLISECOND)
        child.finish(SpanStatus.OK, at(launch.drawnMs))
    }
    fun mark(stage: String, label: String, elapsed: Double) {
        val child = root.startChild("ui.load.${stage}_display", label, at(0.0))
        root.setMeasurement("time_to_${stage}_display", elapsed, MeasurementUnit.Duration.MILLISECOND)
        child.finish(SpanStatus.OK, at(elapsed))
    }
    mark("initial", "Time To Initial Display", initialMs)
    mark("full", "Time To Full Display", fullMs)
    root.finish(SpanStatus.OK, at(fullMs))
}
