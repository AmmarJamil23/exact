package exact.android

import android.content.res.Configuration.ORIENTATION_LANDSCAPE
import android.content.res.Configuration.ORIENTATION_PORTRAIT
import android.content.res.Configuration.ORIENTATION_UNDEFINED

// Each array is the expected bit at Surface rotations 0, 90, 180 and 270.
// An unknown or mismatched window must leave "current" pending.
internal fun testInterfaceRotation() {
    for ((natural, upright, wide) in listOf(
        Triple(1, intArrayOf(1, 0, 2, 0), intArrayOf(0, 4, 0, 8)),
        Triple(4, intArrayOf(0, 2, 0, 1), intArrayOf(4, 0, 8, 0)),
    )) {
        for (turn in -1..4) {
            val label = "on natural $natural at turn $turn"
            requireHybridEquals(upright.getOrNull(turn) ?: 0, interfaceBit(natural, turn, ORIENTATION_PORTRAIT), "portrait $label")
            requireHybridEquals(wide.getOrNull(turn) ?: 0, interfaceBit(natural, turn, ORIENTATION_LANDSCAPE), "landscape $label")
            requireHybridEquals(0, interfaceBit(natural, turn, ORIENTATION_UNDEFINED), "unknown $label")
        }
    }
}
