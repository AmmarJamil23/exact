package exact.android

import android.view.View
import android.view.accessibility.AccessibilityNodeInfo

// build.sh removes the stub class. The call must inline into every listener-free host.
@Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
internal inline fun applyLinkRole(info: AccessibilityNodeInfo, node: SceneNode, view: View) {}
