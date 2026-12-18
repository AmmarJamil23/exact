package dev.exact.canvas

import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Looper
import android.view.Gravity
import android.view.WindowManager
import android.widget.PopupWindow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** A menu with a `backdrop-filter` blur (LLP 1115.001 D10): a window that blurs what is behind it from Android 12,
 * standing on its ground where it cannot blur, and the popup as before for every other menu. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [33], manifest = Config.NONE)
class MenuGlassTest {
    private val ground = Color.rgb(243, 237, 247)

    private fun attached(): Pair<ExactActivity, Surfaces> {
        val activity = Robolectric.buildActivity(ExactActivity::class.java).get()
        val root = Root(activity)
        activity.setContentView(root)
        activity.windowManager.addView(activity.window.decorView, activity.window.attributes)
        shadowOf(Looper.getMainLooper()).idle()
        return activity to Surfaces(activity, root)
    }

    /** A menu's statement: serial 1 at (20, 100), 120 by 80, radius 16, elevation 3, an empty picture, then [tail]. */
    private fun menu(vararg tail: Int) = intArrayOf(1, Surfaces.MENU, Surfaces.BACK_DISMISSES or Surfaces.OUTSIDE_DISMISSES,
        20, 100, 120, 80, java.lang.Float.floatToIntBits(16f), java.lang.Float.floatToIntBits(3f), 0, *tail)

    private fun blurred(sigma: Float = 30f) = menu(java.lang.Float.floatToIntBits(sigma), ground)

    private fun shown(surfaces: Surfaces): Any =
        Surfaces::class.java.getDeclaredField("shown").apply { isAccessible = true }.get(surfaces)!!

    private fun field(shown: Any, name: String): Any? =
        shown.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(shown)

    private fun close(surfaces: Surfaces) = surfaces.told(intArrayOf(1, Surfaces.CLOSED, 0, 0, 0, 0, 0, 0, 0, 0), 0)

    @Test
    fun aBlurredMenuIsAPanelWindowAtItsFrameThatBlursOrStandsOnItsGround() {
        val (_, surfaces) = attached()
        surfaces.told(blurred(), 0)
        val s = shown(surfaces)
        assertNull("no popup", field(s, "popup"))
        val glass = field(s, "glass") as Glass
        assertTrue(glass.dialog.isShowing)
        val window = glass.dialog.window!!
        val params = window.attributes
        assertEquals("a panel of the page's window, as the popup is", WindowManager.LayoutParams.TYPE_APPLICATION_PANEL, params.type)
        assertEquals(Gravity.LEFT or Gravity.TOP, params.gravity)
        assertEquals(listOf(20, 100, 120, 80), listOf(params.x, params.y, params.width, params.height))
        assertEquals("not dimmed", 0, params.flags and WindowManager.LayoutParams.FLAG_DIM_BEHIND)
        assertEquals(R.style.ExactMenu_TopStart, params.windowAnimations)
        val shape = window.decorView.background as GradientDrawable
        assertEquals(16f, shape.cornerRadius)
        glass.accept(true)
        assertTrue(glass.blurring)
        assertEquals("blurring, the container's own translucent fill is all", Color.TRANSPARENT, shape.color!!.defaultColor)
        glass.accept(false)
        assertFalse(glass.blurring)
        assertEquals("cross-window blur off: the opaque ground", ground, shape.color!!.defaultColor)
        close(surfaces)
        assertFalse(glass.dialog.isShowing)
        assertFalse(surfaces.open)
    }

    @Test
    fun theSameBlurredMenuMovesItsWindowAndTakesANewGround() {
        val (_, surfaces) = attached()
        surfaces.told(blurred(), 0)
        val glass = field(shown(surfaces), "glass") as Glass
        glass.accept(false)
        val dark = Color.rgb(33, 31, 38)
        val moved = blurred().also { it[3] = 40; it[4] = 140; it[7] = java.lang.Float.floatToIntBits(12f); it[11] = dark }
        surfaces.told(moved, 0)
        assertEquals(listOf(40, 140), glass.dialog.window!!.attributes.let { listOf(it.x, it.y) })
        val shape = glass.dialog.window!!.decorView.background as GradientDrawable
        assertEquals(12f, shape.cornerRadius)
        assertEquals("another scheme's ground", dark, shape.color!!.defaultColor)
        close(surfaces)
    }

    @Test @Config(sdk = [30])
    fun beforeAndroid12ABlurredMenuIsThePopupOnItsGround() {
        val (_, surfaces) = attached()
        surfaces.told(blurred(), 0)
        val s = shown(surfaces)
        assertNull(field(s, "glass"))
        assertTrue((field(s, "popup") as PopupWindow).isShowing)
        assertEquals(ground, ((field(s, "pane") as Pane).background as ColorDrawable).color)
        close(surfaces)
    }

    @Test
    fun aMenuWithoutABackdropIsThePopupAsBefore() {
        val (_, surfaces) = attached()
        surfaces.told(menu(), 0)
        val s = shown(surfaces)
        assertNull(field(s, "glass"))
        assertTrue((field(s, "popup") as PopupWindow).isShowing)
        assertNull("no ground under its picture", (field(s, "pane") as Pane).background)
        close(surfaces)
    }

    @Test fun theBlurRadiusIsSkiasForTheDeviation() {
        // sigma = 0.57735 r + 0.5, as Player's backdrop and SurfaceFlinger convert it.
        assertEquals(51, Backdrop(30f, 0).radius)
        assertEquals("a small blur keeps a radius of one", 1, Backdrop(0.6f, 0).radius)
    }
}
