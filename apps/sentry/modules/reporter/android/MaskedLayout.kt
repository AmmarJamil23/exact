package exact.local.reporter

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import io.sentry.Attachment
import java.io.ByteArrayOutputStream

// draw only the selected shapes. a screenshot of the host canvas could include unmasked text.
private fun png(layout: ReportLayout): ByteArray? {
    val bitmap = Bitmap.createBitmap(layout.width.toInt(), layout.height.toInt(), Bitmap.Config.ARGB_8888)
    return try {
        val canvas = Canvas(bitmap)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        canvas.drawColor(Color.WHITE)
        for (box in layout.boxes) {
            if (box.width !in 1..layout.width || box.height !in 1..layout.height ||
                box.x !in 0..(layout.width - box.width) || box.y !in 0..(layout.height - box.height) ||
                box.radius !in 0L..9L
            ) return null
            paint.color = Color.BLACK or box.color.toInt()
            val radius = box.radius.toFloat()
            canvas.drawRoundRect(
                box.x.toFloat(), box.y.toFloat(), (box.x + box.width).toFloat(), (box.y + box.height).toFloat(),
                radius, radius, paint,
            )
        }
        val bytes = ByteArrayOutputStream()
        if (bitmap.compress(Bitmap.CompressFormat.PNG, 100, bytes)) bytes.toByteArray() else null
    } finally {
        bitmap.recycle()
    }
}

internal fun layoutFiles(details: ReportContext, nativeTree: Boolean): List<Attachment> {
    val layout = details.layout ?: return emptyList()
    if (layout.width !in 1L..640L || layout.height !in 1L..640L || layout.boxes.size !in 1..64 ||
        layout.hierarchy.size !in 1..16384 || details.attachments.size > 2 ||
        details.attachments.any { it.filename == "view-hierarchy.json" || it.filename == "screenshot.png" }
    ) return emptyList()
    var remaining = 128 * 1024 - details.attachments.sumOf { it.data.size }
    return buildList {
        if (!nativeTree && layout.hierarchy.size <= remaining) {
            add(Attachment(layout.hierarchy, "view-hierarchy.json", "application/json", "event.view_hierarchy", false))
            remaining -= layout.hierarchy.size
        }
        if (remaining > 0) {
            val image = png(layout)
            if (image != null && image.size <= remaining) add(Attachment(image, "screenshot.png", "image/png"))
        }
    }
}
