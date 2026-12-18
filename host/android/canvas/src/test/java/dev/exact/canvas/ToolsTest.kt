package dev.exact.canvas

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], manifest = Config.NONE)
class ToolsTest {
    private fun envelope(outcome: String, reason: String = "", value: Any? = null, message: String = "") =
        JSONObject().put("outcome", outcome).put("certainty", "none").put("reason", reason).put("value", value ?: JSONObject.NULL).put("message", message)

    @Test fun anEnvelopeIsTheCallersValueOrAFailureOfItsKind() {
        assertEquals(Tools.Answer.Value(7), Tools.Answer.of("t", envelope("ok", value = 7)))
        assertEquals(Tools.Answer.Value(null), Tools.Answer.of("t", envelope("ok")))
        val kinds = mapOf("arguments" to Tools.Answer.Kind.INVALID_ARGUMENT, "unavailable" to Tools.Answer.Kind.DISABLED,
            "busy" to Tools.Answer.Kind.LIMIT_EXCEEDED, "cancelled" to Tools.Answer.Kind.CANCELLED, "person-required" to Tools.Answer.Kind.APP_UNKNOWN)
        for ((reason, kind) in kinds) {
            assertEquals(Tools.Answer.Failure(kind, "why"), Tools.Answer.of("t", envelope("refused", reason, message = "why")))
        }
        for (outcome in listOf("timeout", "superseded", "interrupted")) {
            assertEquals(Tools.Answer.Failure(Tools.Answer.Kind.APP_UNKNOWN, "t: $outcome"), Tools.Answer.of("t", envelope(outcome)))
        }
        // A tool that failed says why in what it returns; the door's sentence stands in for a blank one.
        assertEquals(Tools.Answer.Failure(Tools.Answer.Kind.APP_UNKNOWN, "No such book."),
            Tools.Answer.of("t", envelope("failed", value = "No such book.", message = "It failed.")))
        assertEquals(Tools.Answer.Failure(Tools.Answer.Kind.APP_UNKNOWN, "It failed."),
            Tools.Answer.of("t", envelope("failed", value = " ", message = "It failed.")))
        assertEquals(Tools.Answer.Failure(Tools.Answer.Kind.APP_UNKNOWN, "It failed."),
            Tools.Answer.of("t", envelope("failed", "background", value = "No such book.", message = "It failed.")))
    }

    /** A runner that answers `called` from [ends] once the clock passes [at], and records each request. */
    private class Runner(var at: Long = Long.MAX_VALUE, val end: JSONObject = JSONObject().put("outcome", "ok").put("value", 1)) {
        var clock = 0L
        val asked = mutableListOf<String>()
        val later = ArrayDeque<() -> Unit>()
        var gone = false
        fun ask(request: String): String? {
            asked += JSONObject(request).getString("op")
            if (gone) return null
            return if (JSONObject(request).getString("op") == "called" && clock >= at) end.toString() else "{\"call\":1,\"state\":\"running\"}"
        }
        fun follow() = Tools.Follow(1, ::ask, { delay, f -> clock += delay; later.addLast(f) }, { clock })
        fun run() { while (later.isNotEmpty()) later.removeFirst()() }
    }

    @Test fun aCallIsPolledUntilItEndsAndAnsweredWithItsEnvelope() {
        val runner = Runner(at = 200)
        var answer: JSONObject? = null
        runner.follow().start(Tools.Cancellation()) { answer = it }
        runner.run()
        assertEquals("ok", answer!!.getString("outcome"))
        assertEquals(List(5) { "called" }, runner.asked)
    }

    @Test fun aCallStillRunningAtItsBoundIsUncertainAndItsRunnerTold() {
        val runner = Runner()
        var answer: JSONObject? = null
        runner.follow().start(Tools.Cancellation()) { answer = it }
        runner.run()
        assertEquals("timeout", answer!!.getString("outcome"))
        assertEquals("uncertain", answer!!.getString("certainty"))
        assertEquals("cancel", runner.asked.last())
        assertTrue(runner.clock > Tools.END_MS)
    }

    @Test fun aRunnerGoneMidCallEndsItInterrupted() {
        val runner = Runner()
        var answer: JSONObject? = null
        runner.follow().start(Tools.Cancellation()) { answer = it }
        runner.gone = true
        runner.run()
        assertEquals("interrupted", answer!!.getString("outcome"))
    }

    @Test fun theCallersCancellationTellsTheRunnerAtOnce() {
        val runner = Runner(at = 1_000)
        val cancellation = Tools.Cancellation()
        runner.follow().start(cancellation) {}
        cancellation.cancel()
        runner.later.removeFirst()()
        // The cancel was queued behind the first poll, and asked before the next.
        assertEquals(listOf("called"), runner.asked.take(1))
        runner.run()
        assertTrue("cancel" in runner.asked)
        // One cancelled before the door has it is told as it is handed.
        val early = Runner(at = 0)
        early.follow().start(Tools.Cancellation().apply { cancel() }) {}
        assertEquals(listOf("cancel", "called"), early.asked)
    }

    @Test fun theMirrorKeepsEntriesByKindAndIdAndRefusesPastItsLimits() {
        val index = ContentIndex(RuntimeEnvironment.getApplication().filesDir)
        val book = { id: String -> JSONObject().put("id", id).put("title", "Book $id").put("url", "/book/$id") }
        assertNull(index.set("book", JSONArray().put(book("1")).put(book("2")), null))
        assertNull(index.add(book("3").put("kind", "shelf"), null))
        assertEquals("Book 2", index.entries()[1].getString("title"))
        assertEquals("TypeError", index.add(book("4").put("kind", "book").put("url", "//elsewhere"), null))
        assertEquals("QuotaExceededError", index.add(book("5").put("kind", "book").put("description", "x".repeat(1_024)), null))
        index.delete("2")
        assertEquals(listOf("1", "3"), index.entries().map { it.getString("id") })
    }

    @Test fun anExactIdWinsAndOnlyOneTitleOrDescriptionMayMatchWithinTheKind() {
        val index = ContentIndex(RuntimeEnvironment.getApplication().filesDir)
        val books = JSONArray("""
            [{"id":"1","title":"Other","description":"New edition","url":"/1"},
             {"id":"Other","title":"Café","url":"/2"}]
        """)
        assertNull(index.set("book", books, null))
        assertNull(index.set("shelf", JSONArray().put(books.getJSONObject(1)), null))
        val args = JSONObject().put("id", "Other").put("title", "CAFE").put("description", "edition")
        assertNull(index.resolve(args, mapOf("id" to "book", "title" to "book", "description" to "book")))
        assertEquals("Other", args.getString("id"))
        assertEquals("Other", args.getString("title"))
        assertEquals("1", args.getString("description"))
    }

    @Test fun ambiguousAndUnknownEntitiesAreRefusedBeforeDispatch() {
        val app = RuntimeEnvironment.getApplication()
        val books = JSONArray()
        for (i in 1..6) books.put(JSONObject().put("id", "$i").put("title", "Book $i").put("url", "/$i"))
        assertNull(ContentIndex(app.filesDir).set("book", books, null))
        fun refused(query: String, message: String) {
            var answer: Tools.Answer? = null
            Tools.call(app, "logPages", JSONObject().put("id", query).put("page", 3), "d", mapOf("id" to "book"), Tools.Cancellation()) { answer = it }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            assertEquals(Tools.Answer.Failure(Tools.Answer.Kind.INVALID_ARGUMENT, message), answer)
        }
        refused("book", "More than one book matches \"book\". Choose by title or id. Matches include Book 1, Book 2, Book 3, Book 4, Book 5.")
        refused("9", "No book matches \"9\". Give a title or id.")
    }
}
