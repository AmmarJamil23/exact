package dev.exact.canvas

import android.annotation.SuppressLint
import android.app.Dialog
import android.graphics.Color
import android.graphics.Outline
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.Window
import android.view.WindowManager
import java.util.function.Consumer

/** A translucent menu's backdrop, as exact2 tells it after the menu's picture: its `backdrop-filter` blur, a standard
 * deviation in pixels, and the opaque ground (ARGB) to stand on where its window cannot blur what is behind it. */
internal class Backdrop(val blur: Float, val ground: Int) {
    /** The blur as the window manager takes it: a radius, from which SurfaceFlinger's blur takes the deviation as
     * Skia's does (sigma = 0.57735 r + 0.5, as [Player]'s backdrop converts it). */
    val radius: Int get() = Math.round(((blur - 0.5f) / 0.57735f).coerceAtLeast(1f))

    override fun equals(other: Any?) = other is Backdrop && other.blur == blur && other.ground == ground
    override fun hashCode() = 31 * blur.hashCode() + ground
}

/**
 * The window of a menu whose author wrote a translucent `background-color` and a `backdrop-filter` blur, from
 * Android 12 (LLP 1115.001 D10): the platform's own window background blur ([Window.setBackgroundBlurRadius]), which
 * blurs what is behind the window within its rounded background, as a CSS backdrop-filter blurs what is behind a box
 * within its border box. A [android.widget.PopupWindow] is no [Window] and has no such blur, so this menu's window
 * is a [Dialog]'s, made to stand where the popup would: a panel of the page's window
 * ([WindowManager.LayoutParams.TYPE_APPLICATION_PANEL], the popup's type), at exact2's frame, with the popup's motion
 * and shadow; Back, Escape and a tap outside go where the popup's go ([Surfaces.connectBack]).
 *
 * The blur is the system's to give: SurfaceFlinger turns cross-window blur off in battery saver, with tunnelled
 * video, by the developer option, and on devices that cannot afford it. While it is off the menu stands on its
 * opaque ground, so it looks as it does without the blur rather than showing the page sharp through it, the
 * platform's guidance for blurred windows; [WindowManager.addCrossWindowBlurEnabledListener] says when it changes.
 */
@android.annotation.TargetApi(31)
internal class Glass(
    activity: ExactActivity, pane: Pane, frame: IntArray, radius: Float, elevation: Float, motion: Int,
    cancellable: Boolean, outsideDismisses: Boolean, private var backdrop: Backdrop, dismissed: () -> Unit,
) : Consumer<Boolean> {
    val dialog = object : Dialog(activity, R.style.ExactMenuWindow) {
        @Deprecated("Called for legacy system Back")
        override fun onBackPressed() {
            val back = pane.legacyBack
            if (back != null) back() else @Suppress("DEPRECATION") super.onBackPressed()
        }

        // A press outside the menu, as the popup's touch interceptor takes it.
        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            val decor = window?.decorView ?: return super.onTouchEvent(event)
            val outside = event.action == MotionEvent.ACTION_OUTSIDE || event.action == MotionEvent.ACTION_DOWN &&
                (event.x < 0 || event.y < 0 || event.x >= decor.width || event.y >= decor.height)
            if (outside && outsideDismisses) dismiss()
            return outside || super.onTouchEvent(event)
        }
    }
    private val window: Window = dialog.window!!
    private val shape = GradientDrawable().apply { cornerRadius = radius }
    /** Whether the window blurs what is behind it now; else it stands on its ground. */
    var blurring = false
        private set
    private val watch = object : View.OnAttachStateChangeListener {
        override fun onViewAttachedToWindow(v: View) = window.windowManager.addCrossWindowBlurEnabledListener(this@Glass)
        override fun onViewDetachedFromWindow(v: View) = window.windowManager.removeCrossWindowBlurEnabledListener(this@Glass)
    }

    init {
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE)
        dialog.setContentView(pane, ViewGroup.LayoutParams(frame[2], frame[3]))
        dialog.setCancelable(cancellable)
        dialog.setCanceledOnTouchOutside(false)
        dialog.setOnDismissListener { dismissed() }
        window.setType(WindowManager.LayoutParams.TYPE_APPLICATION_PANEL)
        window.setFormat(PixelFormat.TRANSLUCENT)
        window.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
        window.addFlags(WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS)
        window.attributes = window.attributes.also {
            it.gravity = Gravity.LEFT or Gravity.TOP
            it.fitInsetsTypes = 0
            it.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            it.windowAnimations = motion
        }
        place(frame)
        // The window's background is the blur's shape (its corners round the blur); the shadow is cast from the same
        // shape as from an opaque menu, whatever the ground's alpha.
        window.setBackgroundDrawable(shape)
        window.setElevation(elevation)
        window.decorView.outlineProvider = object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) =
                outline.setRoundRect(0, 0, view.width, view.height, shape.cornerRadius)
        }
        pane.clipToOutline = true
        accept(window.windowManager.isCrossWindowBlurEnabled)
        window.decorView.addOnAttachStateChangeListener(watch)
    }

    /** Cross-window blur turned on or off: blur what is behind, or stand on the ground. */
    override fun accept(enabled: Boolean) {
        blurring = enabled
        shape.setColor(if (enabled) Color.TRANSPARENT else backdrop.ground)
        window.setBackgroundBlurRadius(if (enabled) backdrop.radius else 0)
    }

    /** The window at [frame]: x, y, width and height in the page's window, pixels. */
    fun place(frame: IntArray) {
        window.attributes = window.attributes.also { it.x = frame[0]; it.y = frame[1] }
        window.setLayout(frame[2], frame[3])
    }

    /** The same menu again: its corners or its backdrop (another scheme's ground) may be another. */
    fun update(radius: Float, backdrop: Backdrop?) {
        if (shape.cornerRadius != radius) { shape.cornerRadius = radius; window.decorView.invalidateOutline() }
        if (backdrop != null && backdrop != this.backdrop) { this.backdrop = backdrop; accept(blurring) }
    }
}
