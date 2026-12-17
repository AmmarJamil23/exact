package exact.local.reporter

import android.app.Activity
import android.os.Handler
import android.os.Looper
import io.sentry.IPerformanceContinuousCollector
import io.sentry.ISpan
import io.sentry.ITransaction
import io.sentry.android.core.AndroidCpuCollector
import io.sentry.android.core.AndroidMemoryCollector
import io.sentry.android.core.ContextUtils
import io.sentry.android.core.SentryAndroidOptions
import io.sentry.android.core.internal.util.SentryFrameMetricsCollector

internal fun trackDrawnFrames(activity: Activity, options: SentryAndroidOptions) {
    val source = options.frameMetricsCollector ?: return
    if (options.performanceCollectors.isNotEmpty()) return
    // supplying collectors displaces the sdk defaults. keep the two snapshot collectors.
    options.addPerformanceCollector(AndroidMemoryCollector())
    options.addPerformanceCollector(AndroidCpuCollector(options.logger))
    options.addPerformanceCollector(DrawnFrames(source))
    // startup can miss the first activity callback. subsequent windows are handled by the sdk.
    Handler(Looper.getMainLooper()).post {
        if (!activity.isDestroyed && !activity.isFinishing && ContextUtils.isForegroundImportance()) {
            source.onActivityStarted(activity)
        }
    }
}

// exact can leave a window idle indefinitely. the time since its last draw is not
// a pending frame. only count frames the platform observed during a sampled span.
private class DrawnFrames(private val source: SentryFrameMetricsCollector) : IPerformanceContinuousCollector {
    private class Counts {
        val start = System.nanoTime()
        var total = 0
        var slow = 0
        var frozen = 0
        var delay = 0L
    }

    private val spans = mutableMapOf<ISpan, Counts>()
    private var listener: String? = null

    @Synchronized override fun onSpanStarted(span: ISpan) {
        if (span.isSampled != true || span.isNoOp) return
        if (listener == null) {
            listener = source.startCollection { start, _, _, delay, slow, frozen, _ ->
                record(start, delay, slow, frozen)
            } ?: return
        }
        spans[span] = Counts()
    }

    @Synchronized private fun record(start: Long, delay: Long, slow: Boolean, frozen: Boolean) {
        for (counts in spans.values) {
            if (start < counts.start) continue
            counts.total++
            if (frozen) counts.frozen++ else if (slow) counts.slow++
            if (slow || frozen) counts.delay += delay
        }
    }

    @Synchronized override fun onSpanFinished(span: ISpan) {
        val counts = spans.remove(span) ?: return
        if (spans.isEmpty()) clear()
        if (counts.total == 0) return
        val delay = counts.delay / 1_000_000_000.0
        span.setData("frames.total", counts.total)
        span.setData("frames.slow", counts.slow)
        span.setData("frames.frozen", counts.frozen)
        span.setData("frames.delay", delay)
        if (span is ITransaction) {
            span.setMeasurement("frames_total", counts.total)
            span.setMeasurement("frames_slow", counts.slow)
            span.setMeasurement("frames_frozen", counts.frozen)
            span.setMeasurement("frames_delay", delay)
        }
    }

    @Synchronized override fun clear() {
        spans.clear()
        listener?.let { source.stopCollection(it) }
        listener = null
    }
}
