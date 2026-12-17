package exact.local.reporter

import android.app.Activity
import android.app.Application
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import io.sentry.IScopes
import io.sentry.SentryOptions
import io.sentry.android.core.AndroidDebugManager
import io.sentry.android.core.AppState
import io.sentry.android.core.AppStateProvider
import io.sentry.android.core.ContextUtils
import io.sentry.android.core.SentryAndroidOptions
import io.sentry.android.core.anr.AnrProfileStore
import io.sentry.android.core.hang.HandlerThreadPoster
import io.sentry.android.core.hang.HangCollectorSetup
import io.sentry.android.core.hang.HangManager
import io.sentry.android.core.hang.ThreadHangSignal
import io.sentry.android.core.hang.ThreadSampleCollector
import io.sentry.internal.InternalIntegration
import io.sentry.internal.InternalServices
import io.sentry.time.JavaMonotonicTicker
import java.lang.ref.WeakReference

// the sdk normally gets this signal from an androidx startup provider.
// keep all activity observations on the main thread and retain no closed window.
private class ActivityState(activity: Activity) : AppStateProvider, Application.ActivityLifecycleCallbacks {
    private val app = activity.application
    private val initial = WeakReference(activity)
    private val main = Handler(Looper.getMainLooper())
    private val started = mutableSetOf<Activity>()
    private val listeners = mutableSetOf<AppState.AppStateListener>()

    override fun addAppStateListener(listener: AppState.AppStateListener) {
        main.post {
            if (listeners.isEmpty()) {
                app.registerActivityLifecycleCallbacks(this)
                // a first-screen call can arrive after onstart and before the first draw.
                initial.get()?.let {
                    if (!it.isDestroyed && !it.isFinishing && ContextUtils.isForegroundImportance()) {
                        started.add(it)
                    }
                }
            }
            if (listeners.add(listener)) {
                if (started.isEmpty()) listener.onBackground() else listener.onForeground()
            }
        }
    }

    override fun removeAppStateListener(listener: AppState.AppStateListener) {
        main.post {
            if (listeners.remove(listener) && listeners.isEmpty()) {
                app.unregisterActivityLifecycleCallbacks(this)
                started.clear()
            }
        }
    }

    override fun onActivityStarted(activity: Activity) {
        if (started.add(activity) && started.size == 1) listeners.forEach { it.onForeground() }
    }

    override fun onActivityStopped(activity: Activity) {
        if (started.remove(activity) && started.isEmpty()) listeners.forEach { it.onBackground() }
    }

    override fun onActivityDestroyed(activity: Activity) = onActivityStopped(activity)
    override fun onActivityCreated(activity: Activity, state: Bundle?) {}
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) {}
    override fun onActivityPaused(activity: Activity) {}
    override fun onActivityResumed(activity: Activity) {}
}

// sentry android 8.69.0 takes an app state provider when the hang manager is created.
// install it before either subscriber, using the sdk's own executor, clocks and sample store.
internal class HangTracking(activity: Activity) : InternalIntegration {
    private val state = ActivityState(activity)

    override fun register(scopes: IScopes, options: SentryOptions) = Unit

    override fun register(scopes: IScopes, options: SentryOptions, services: InternalServices) {
        if (options !is SentryAndroidOptions || options.cacheDirPath == null) return
        val main = Looper.getMainLooper()
        val ticker = JavaMonotonicTicker.getInstance()
        val signal = ThreadHangSignal(
            ticker, AndroidDebugManager(), HandlerThreadPoster(Handler(main)), HangManager.DEFAULT_SUSPICIOUS_THRESHOLD_MS,
        )
        val stacks = HangCollectorSetup(
            ThreadSampleCollector(main.thread), { stack, record -> record.addStackTrace(stack) }, AnrProfileStore(options),
        )
        options.hangManager = HangManager(
            options, services.executorService, state, ticker, options.epochClock,
            HangManager.DEFAULT_POLLING_INTERVAL_MS, HangManager.DEFAULT_MAX_RECORDING_TIME_MS,
            HangManager.DEFAULT_EXECUTOR_FACTORY, signal, listOf(stacks),
        )
    }
}
