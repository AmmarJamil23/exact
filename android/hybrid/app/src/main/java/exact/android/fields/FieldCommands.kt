package exact.android

import android.view.inputmethod.InputMethodManager
import java.nio.ByteBuffer

internal const val FIELD_COMMANDS = true

// One counter per surface invalidates requests still waiting for window focus.
internal open class FieldCommandHost {
    var focusCommand = 0L
}

internal fun ExactFieldHost.applyFieldCommand(id: Int, blur: Boolean) {
    if (!isSurfaceActive()) return
    val node = scene.nodes[id]
    val binding = if (id == 0) {
        focusCommand++
        bindings.values.firstOrNull { it.view.isFocused }
    } else {
        bindings[id]?.takeIf { it.generation == node?.generation }
    } ?: return
    val edit = binding.view
    if (blur) {
        edit.pendingWindowFocus = null
        if (edit.isFocused) {
            edit.clearFocus()
            edit.context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(edit.windowToken, 0)
        }
        return
    }
    val generation = binding.generation
    // A shown dialog has a view root before its first traversal attaches the editor.
    if (node == null || node.inert || node.isCovered || node.isDisabled ||
        node.isReadonlyField || !edit.isShown || !edit.requestFocus()
    ) return
    val command = ++focusCommand
    savedFocusByScope.remove(scene.enclosingEntryVisit(id))
    if (edit.showSoftInputOnFocus) edit.postWithWindowFocus {
        if (command == focusCommand && isSurfaceActive() && bindings[id] === binding &&
            binding.generation == generation && scene.nodes[id]?.generation == generation &&
            edit.isFocused && edit.showSoftInputOnFocus
        ) {
            edit.context.getSystemService(InputMethodManager::class.java)?.showSoftInput(edit, 0)
        }
    }
}

internal fun ByteBuffer.blursField(surface: Int, top: Int, field: Int): Boolean =
    surface == top && (position() until limit() step 24).any {
        getInt(it + 4) == 4 && (getInt(it) == 0 || getInt(it) == field)
    }

// Pass each run of reveals, including its insets, to the canvas in authored order.
internal inline fun ByteBuffer.applyFieldCommands(reveal: (ByteBuffer, Boolean) -> Unit, field: (id: Int, blur: Boolean) -> Unit) {
    val end = limit()
    var start = position()
    // Only the last reveal may start a glide, even with field commands in between.
    var last = end - 24
    while (last >= start && getInt(last + 4) >= 3) last -= 24
    while (start < end) {
        if (getInt(start + 4) >= 3) {
            field(getInt(start), getInt(start + 4) == 4)
            start += 24
        } else {
            position(start)
            do {
                start += 24
            } while (start < end && getInt(start + 4) < 3)
            limit(start)
            reveal(this, start > last)
            limit(end)
        }
    }
    position(end)
}
