package exact.android

import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.text.TextRunShaper
import android.icu.text.BreakIterator
import android.os.Build
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale

// A mark's origin can overshoot the line. Keep the excess in its x offset.
internal fun glyphAdvance(pen: Float, nextX: Float, total: Float): Float =
    (minOf(nextX, total) - pen).coerceAtLeast(0f)

// Match signed steps so a glyph can step back after an overhanging mark.
internal fun glyphSources(
    start: Int, length: Int, rtl: Boolean, glyphs: FloatArray, units: FloatArray?,
): IntArray {
    val count = glyphs.size
    val sources = IntArray(count)
    fun estimate(i: Int): Int {
        val offset = (i.toLong() * length / count).toInt()
        return start + if (rtl) length - 1 - offset else offset
    }
    fun fallback() = sources.apply { for (i in indices) this[i] = estimate(i) }
    if (units == null) return fallback()
    var i = 0
    for (unit in if (rtl) units.indices.reversed() else units.indices) {
        val next = start + unit
        var remaining = units[unit]
        while (i < count && remaining != 0f) {
            // Only estimate a shared origin, bounded by the neighboring sources.
            sources[i] = if (glyphs[i] == 0f && i > 0) {
                val prev = sources[i - 1]
                estimate(i).coerceIn(minOf(prev, next), maxOf(prev, next))
            } else next
            remaining -= glyphs[i++]
        }
        if (remaining != 0f) return fallback()
    }
    if (i == count) return sources
    // Only a trailing mark has no following cluster to belong to.
    if (i == 0 || glyphs.indexOfLast { it != 0f } >= i) return fallback()
    sources.fill(sources[i - 1], i)
    return sources
}

/** Session-owned shaping bridge for exact-text-android (LLP 1186.003). */
class Tier2Shaper(private val fontRegistry: ExactFontRegistry? = null) {
    private fun makePaint(faceKey: String, sizePx: Float, weight: Int, langTag: String): Paint {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.textSize = sizePx
        val isItalic = faceKey.contains(":italic")
        paint.typeface = when {
            faceKey.startsWith("stack:") -> fontRegistry?.resolveStackKeyTypeface(faceKey, weight, isItalic)
            faceKey.startsWith("family:") -> {
                val rawName = faceKey.removePrefix("family:").substringBefore(':')
                fontRegistry?.resolveTypefaceByName(rawName, weight, isItalic)
            }
            else -> null
        } ?: run {
            val baseFamily = when {
                faceKey.startsWith("serif") -> Typeface.SERIF
                faceKey.startsWith("monospace") -> Typeface.MONOSPACE
                else -> Typeface.SANS_SERIF
            }
            Typeface.create(baseFamily, weight.coerceIn(100, 900), isItalic)
        }
        if (langTag.isNotEmpty()) paint.textLocale = Locale.forLanguageTag(langTag)
        return paint
    }

    /** The result is read by `exact_text_android::decode_packed_run`. */
    fun shapeRun(
        context: String,
        targetStart: Int,
        targetLen: Int,
        faceKey: String,
        sizePx: Float,
        weight: Int,
        isRtl: Boolean,
        langTag: String,
    ): ByteArray {
        val safeStart = targetStart.coerceIn(0, context.length)
        val safeLen = targetLen.coerceIn(0, context.length - safeStart)
        val paint = makePaint(faceKey, sizePx, weight, langTag)
        fun measure(units: FloatArray) = paint.getTextRunAdvances(
            context.toCharArray(), safeStart, safeLen, 0, context.length, isRtl, units, 0,
        )

        if (Build.VERSION.SDK_INT >= 31 && safeLen > 0) {
            val shaped = TextRunShaper.shapeTextRun(
                context,
                safeStart,
                safeLen,
                0,
                context.length,
                0f,
                0f,
                isRtl,
                paint,
            )
            val count = shaped.glyphCount()
            val gIds = IntArray(count)
            val faces = linkedMapOf<String, Int>()
            val gFaces = IntArray(count)
            val gAdv = FloatArray(count)
            val gXOff = FloatArray(count) { shaped.getGlyphX(it) }
            val gYOff = FloatArray(count)
            val totalAdvance = shaped.advance
            fun nextX(i: Int) = gXOff.getOrElse(i + 1) { totalAdvance }
            for (i in 0 until count) {
                val font = shaped.getFont(i)
                val axes = font.axes?.takeIf { it.isNotEmpty() }?.joinToString(",") { axis ->
                    "'${axis.tag}' ${axis.styleValue}"
                }
                val path = font.file?.absolutePath
                val key = if (path == null && font.ttcIndex == 0 && axes == null) faceKey
                    else "${path ?: faceKey}#${font.ttcIndex}"
                gFaces[i] = faces.getOrPut(if (axes == null) key else "$key?$axes") { faces.size }
                gIds[i] = shaped.getGlyphId(i)
                gYOff[i] = -shaped.getGlyphY(i)
                gAdv[i] = nextX(i) - if (i == 0) 0f else gXOff[i]
            }
            val units = if (count in 1 until safeLen) FloatArray(safeLen).also { measure(it) } else null
            val gUtf16 = glyphSources(safeStart, safeLen, isRtl, gAdv, units)
            // Only the drawing pen must move monotonically.
            var pen = 0f
            for (i in gIds.indices) {
                gAdv[i] = glyphAdvance(pen, nextX(i), totalAdvance)
                gXOff[i] -= pen
                pen += gAdv[i]
            }
            return packRun(totalAdvance, faces.keys, gIds, gFaces, gAdv, gXOff, gYOff, gUtf16)
        }

        // Pre-API-31 fallback: per-code-unit advances from `Paint.getTextRunAdvances`.
        val advances = FloatArray(safeLen)
        val total = if (safeLen > 0) measure(advances) else 0f
        return packRun(
            total, listOf(faceKey), IntArray(safeLen) { context[safeStart + it].code },
            IntArray(safeLen), advances, FloatArray(safeLen), FloatArray(safeLen),
            IntArray(safeLen) { safeStart + it },
        )
    }

    private fun packRun(
        totalAdvance: Float,
        faces: Collection<String>,
        gIds: IntArray,
        gFaces: IntArray,
        gAdv: FloatArray,
        gXOff: FloatArray,
        gYOff: FloatArray,
        gUtf16: IntArray,
    ): ByteArray {
        val out = ByteArrayOutputStream(32 + gIds.size * 22)
        val scratch = ByteBuffer.allocate(24).order(ByteOrder.LITTLE_ENDIAN)
        scratch.putFloat(totalAdvance)
        scratch.putInt(faces.size)
        out.write(scratch.array(), 0, 8)
        for (f in faces) {
            val utf8 = f.toByteArray(Charsets.UTF_8)
            scratch.clear()
            scratch.putShort(utf8.size.toShort())
            out.write(scratch.array(), 0, 2)
            out.write(utf8)
        }
        scratch.clear()
        scratch.putInt(gIds.size)
        out.write(scratch.array(), 0, 4)
        for (i in gIds.indices) {
            scratch.clear()
            scratch.putInt(gIds[i])
            scratch.putShort(gFaces[i].toShort())
            scratch.putFloat(gAdv[i])
            scratch.putFloat(gXOff[i])
            scratch.putFloat(gYOff[i])
            scratch.putInt(gUtf16[i])
            out.write(scratch.array(), 0, 22)
        }
        return out.toByteArray()
    }

    /** Returns `[ascent, descent, leading, xHeight]` in pixels (positive magnitudes). */
    fun fontMetrics(faceKey: String, sizePx: Float, weight: Int): FloatArray {
        val paint = makePaint(faceKey, sizePx, weight, "")
        val fm = paint.fontMetrics
        val ascent = (-fm.ascent).coerceAtLeast(0f)
        val descent = fm.descent.coerceAtLeast(0f)
        val leading = fm.leading.coerceAtLeast(0f)
        val xHeight = ascent * 0.52f
        return floatArrayOf(ascent, descent, leading, xHeight)
    }

    /** Returns sorted UTF-8 byte boundary offsets from Android ICU `BreakIterator`. */
    fun wordBoundaries(text: String, langTag: String): IntArray {
        val locale = if (langTag.isNotEmpty()) Locale.forLanguageTag(langTag) else Locale.getDefault()
        val iter = BreakIterator.getLineInstance(locale)
        iter.setText(text)
        // Precompute UTF-16 index -> UTF-8 byte offset map.
        val u16ToUtf8 = IntArray(text.length + 1)
        var bytePos = 0
        var i = 0
        while (i < text.length) {
            u16ToUtf8[i] = bytePos
            val cp = text.codePointAt(i)
            val uLen = Character.charCount(cp)
            val bLen = when {
                cp <= 0x7F -> 1
                cp <= 0x7FF -> 2
                cp <= 0xFFFF -> 3
                else -> 4
            }
            if (uLen == 2 && i + 1 < text.length) {
                u16ToUtf8[i + 1] = bytePos
            }
            bytePos += bLen
            i += uLen
        }
        u16ToUtf8[text.length] = bytePos

        val out = ArrayList<Int>()
        var boundary = iter.first()
        while (boundary != BreakIterator.DONE) {
            if (boundary in 0..text.length) {
                out.add(u16ToUtf8[boundary])
            }
            boundary = iter.next()
        }
        return out.toIntArray()
    }
}
