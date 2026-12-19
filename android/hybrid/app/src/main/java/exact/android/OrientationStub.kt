@file:Suppress("UNUSED_PARAMETER")
package exact.android

import exact.android.power.WakeActivity

internal const val ORIENTATION_LOCKS = false
typealias OrientationActivity = WakeActivity
internal fun OrientationActivity.onRotation(refresh: () -> Unit) {}
internal fun OrientationActivity.readOrientation(handle: Long) {}
