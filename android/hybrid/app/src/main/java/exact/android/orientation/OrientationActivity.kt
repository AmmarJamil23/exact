package exact.android

import android.content.pm.ActivityInfo.*
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.hardware.display.DisplayManager
import android.os.Build
import android.view.Surface
import exact.android.power.WakeActivity

internal const val ORIENTATION_LOCKS = true

internal object OrientationNative {
    @JvmStatic external fun sample(handle: Long, base: Int, natural: Int, observed: Int, stamp: LongArray): Boolean
}

// When a letterboxed window disagrees with the display, its turn is unknown.
// Keep "current" pending so it cannot release another holder's lock.
internal fun interfaceBit(natural: Int, rotation: Int, window: Int): Int {
    val axis = when (window) {
        Configuration.ORIENTATION_PORTRAIT -> 3
        Configuration.ORIENTATION_LANDSCAPE -> 12
        else -> return 0
    }
    return axis and when (rotation) {
        Surface.ROTATION_0 -> natural
        Surface.ROTATION_90 -> if (natural == 1) 4 else 2
        Surface.ROTATION_180 -> natural shl 1
        Surface.ROTATION_270 -> if (natural == 1) 8 else 1
        else -> 0
    }
}

open class OrientationActivity : WakeActivity(), DisplayManager.DisplayListener {
    private data class Sample(val natural: Int, val observed: Int, val base: Int)
    private data class Request(val incarnation: Long, val revision: Long, val sample: Sample, val value: Int)

    private val stamp = LongArray(3)
    private var declared = SCREEN_ORIENTATION_UNSPECIFIED
    private var supported = 0
    private lateinit var refresh: () -> Unit
    @Volatile private var feedback: Sample? = null
    @Volatile private var latest: Request? = null

    internal fun onRotation(refresh: () -> Unit) {
        this.refresh = refresh
        declared = packageManager.getActivityInfo(componentName, 0).screenOrientation
        if (packageManager.hasSystemFeature(PackageManager.FEATURE_SCREEN_PORTRAIT)) supported = 3
        if (packageManager.hasSystemFeature(PackageManager.FEATURE_SCREEN_LANDSCAPE)) supported = supported or 12
        resample()
    }

    private fun policy(mask: Int) = when (mask) {
        1 -> SCREEN_ORIENTATION_PORTRAIT
        2 -> SCREEN_ORIENTATION_REVERSE_PORTRAIT
        3 -> SCREEN_ORIENTATION_SENSOR_PORTRAIT
        4 -> SCREEN_ORIENTATION_LANDSCAPE
        8 -> SCREEN_ORIENTATION_REVERSE_LANDSCAPE
        12 -> SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        15 -> declared
        else -> error("Invalid orientation mask $mask")
    }

    @Suppress("DEPRECATION")
    private fun resample() {
        val screen = if (Build.VERSION.SDK_INT >= 30) display else windowManager.defaultDisplay
        val mode = screen?.mode ?: return
        val natural = if (mode.physicalWidth > mode.physicalHeight) 4 else 1
        val base = when (declared) {
            SCREEN_ORIENTATION_NOSENSOR -> natural
            SCREEN_ORIENTATION_UNSPECIFIED, SCREEN_ORIENTATION_FULL_USER -> 15
            else -> intArrayOf(1, 2, 3, 4, 8, 12).first { policy(it) == declared }
        }
        val observed = interfaceBit(natural, screen.rotation, resources.configuration.orientation)
        val sample = Sample(natural, observed, base and supported)
        if (feedback == sample) return
        feedback = sample
        refresh()
    }

    // The engine owner samples even when no scene bytes changed. On the UI thread,
    // ignore queued work for an older delivery or display configuration.
    internal fun readOrientation(handle: Long) {
        val sample = feedback ?: return
        if (handle == 0L || !OrientationNative.sample(handle, sample.base, sample.natural, sample.observed, stamp)) return
        val previous = latest
        if (previous != null && (stamp[0] < previous.incarnation ||
            stamp[0] == previous.incarnation && (stamp[1] < previous.revision ||
                stamp[1] == previous.revision && sample === previous.sample))) return
        val mask = stamp[2].toInt()
        val restore = mask == sample.base && declared != SCREEN_ORIENTATION_NOSENSOR
        val next = Request(stamp[0], stamp[1], sample, if (restore) declared else policy(mask))
        latest = next
        runOnUiThread {
            if (next === latest && sample === feedback && requestedOrientation != next.value) {
                requestedOrientation = next.value
            }
        }
    }

    override fun onResume() {
        super.onResume()
        getSystemService(DisplayManager::class.java).registerDisplayListener(this, null)
        resample()
    }

    override fun onPause() {
        getSystemService(DisplayManager::class.java).unregisterDisplayListener(this)
        feedback = null
        super.onPause()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (feedback != null) resample()
    }

    override fun onDisplayChanged(id: Int) {
        if (feedback != null) resample()
    }

    override fun onDisplayAdded(id: Int) {}
    override fun onDisplayRemoved(id: Int) {}
}
