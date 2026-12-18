package dev.exact.canvas

import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import org.json.JSONObject

/**
 * The tool door on Android (LLP 1133.023 D7, D8): what an AppFunctions caller's call of a faced tool reaches. The app's
 * generated `AppFunctionService` (`host/android/appfunctions.mjs`) hands each call here, and the session's runner runs
 * it as an invocation of origin `tool` through the `android` door (`runner/src/runner/calls.rs`), in the host that
 * runs, or one [Headless] boots for it with no activity. The door polls the call by id until it ends, and answers LLP
 * 1111 D4's envelope, which [Answer.of] reads for the caller. A caller's cancellation, the coroutine the service runs
 * the function in being cancelled, refuses the call before the runner has it, and tells the runner at once after: a
 * call still waiting is dropped, and one that runs finishes, since what it started is the app's to finish.
 *
 * [ContentIndex] resolves entity parameters before the runner sees the call. [withdrawn] keeps each function's
 * enabled state in line with its tool's `available when`.
 *
 * [App functions](https://developer.android.com/ai/appfunctions)
 */
object Tools {
    /** How long a call waits for its session to boot, and then for its end, as on Apple (`ExactTools.swift`). */
    const val BOOT_MS = 20_000L
    const val END_MS = 15_000L
    /** How often a call that runs is asked after. */
    const val POLL_MS = 50L

    /** The AppFunctions id of each tool the generated service offers, by tool name: its `exact.app.ExactToolFunctions`,
     * which the build writes beside the service; none in an APK with no faced tool. */
    private val ids: Map<String, String> by lazy {
        val type = try { Class.forName("exact.app.ExactToolFunctions") } catch (_: ClassNotFoundException) { return@lazy emptyMap() }
        (type.getDeclaredConstructor().newInstance() as ToolFunctions).ids
    }

    /** A call's cancellation by its caller, on any thread. */
    class Cancellation {
        @Volatile var isCancelled = false
            private set
        /** Tells the runner, once it has the call. */
        @Volatile internal var tell: (() -> Unit)? = null
        fun cancel() {
            if (isCancelled) return
            isCancelled = true
            tell?.invoke()
        }
    }

    /**
     * What a caller is answered: the tool's value, or a failure of a [kind] the generated service throws as the
     * matching `AppFunctionException`, with a sentence for the caller.
     */
    sealed class Answer {
        data class Value(val value: Any?) : Answer()
        data class Failure(val kind: Kind, val message: String) : Answer()

        enum class Kind { INVALID_ARGUMENT, DISABLED, LIMIT_EXCEEDED, CANCELLED, APP_UNKNOWN }

        companion object {
            /** The envelope [envelope] (LLP 1111 D4) as the caller's answer: `ok`'s value; a refusal by its reason;
             * any other outcome the app's failure, where a tool that failed (`fails when`) says why in the string it
             * returns, as Apple's door speaks it. */
            fun of(tool: String, envelope: JSONObject): Answer {
                val outcome = envelope.optString("outcome", "failed")
                val reason = envelope.optString("reason")
                if (outcome == "ok") return Value(envelope.opt("value").takeUnless { it == JSONObject.NULL })
                val said = if (outcome == "failed" && reason.isEmpty()) (envelope.opt("value") as? String)?.takeIf { it.isNotBlank() } else null
                val message = said ?: envelope.optString("message").ifEmpty { "$tool: $outcome" }
                val kind = when {
                    outcome != "refused" -> Kind.APP_UNKNOWN
                    reason == "arguments" -> Kind.INVALID_ARGUMENT
                    reason == "unavailable" -> Kind.DISABLED
                    reason == "busy" -> Kind.LIMIT_EXCEEDED
                    reason == "cancelled" -> Kind.CANCELLED
                    else -> Kind.APP_UNKNOWN
                }
                return Failure(kind, message)
            }
        }
    }

    private val main = Handler(Looper.getMainLooper())

    /**
     * Call [tool] with [args] as the face compiled with [digest] hands it, and answer on the main thread. [entities]
     * names each entity parameter's kind, checked against [ContentIndex]. Any thread.
     */
    fun call(
        context: Context, tool: String, args: JSONObject, digest: String, entities: Map<String, String>,
        cancellation: Cancellation, reply: (Answer) -> Unit,
    ) {
        val started = SystemClock.elapsedRealtime()
        val answer = { envelope: JSONObject -> reply(Answer.of(tool, envelope)) }
        if (entities.isNotEmpty()) {
            ContentIndex(context.applicationContext.filesDir).resolve(args, entities)?.let { message ->
                main.post { answer(refusal("arguments", message)) }
                return
            }
        }
        main.post {
            if (cancellation.isCancelled) return@post answer(dropped)
            val cold = !Exact.live
            val live = { !cancellation.isCancelled && SystemClock.elapsedRealtime() - started < BOOT_MS }
            Headless.session(context, live) { ok ->
                when {
                    cancellation.isCancelled -> answer(dropped)
                    !ok -> answer(refusal("busy", "The app did not start in time."))
                    else -> {
                        val hidden = Exact.reader?.get()?.resumedAndDrawn() != true
                        val request = JSONObject().put("op", "call").put("tool", tool).put("args", args).put("digest", digest)
                            .put("cold", cold).put("hidden", hidden)
                        val handed = Exact.tool(request.toString(), input = true)?.let { runCatching { JSONObject(it) }.getOrNull() }
                        val id = handed?.takeIf { it.has("call") }?.optLong("call")
                        if (id == null) answer(refusal("unavailable", handed?.optString("error")?.ifEmpty { null } ?: "The app refused the call."))
                        else Follow(id, { Exact.tool(it) }, { delay, f -> main.postDelayed(f, delay) }, SystemClock::elapsedRealtime)
                            .start(cancellation, answer)
                    }
                }
            }
        }
    }

    private val dropped get() = refusal("cancelled", "Its caller cancelled it before it ran.")

    private fun refusal(reason: String, message: String) =
        JSONObject().put("outcome", "refused").put("certainty", "none").put("reason", reason).put("message", message)

    /**
     * Follows call [id], which the runner holds, through [ask] until it ends: polled every [POLL_MS] by [later], and
     * answered `timeout` [END_MS] after it was handed ([now]). [ask] answers null once no host runs, or an error once
     * the runner that holds the call is gone (a dev loop's reload): the call then ends `interrupted`, as LLP 1111 D4
     * says of a reload.
     */
    class Follow(
        private val id: Long,
        private val ask: (String) -> String?,
        private val later: (Long, () -> Unit) -> Unit,
        private val now: () -> Long,
    ) {
        private val handed = now()

        fun start(cancellation: Cancellation, answer: (JSONObject) -> Unit) {
            val cancel = JSONObject().put("op", "cancel").put("id", id).toString()
            cancellation.tell = { later(0) { ask(cancel) } }
            if (cancellation.isCancelled) ask(cancel)
            poll(cancellation, answer)
        }

        private fun poll(cancellation: Cancellation, answer: (JSONObject) -> Unit) {
            val polled = ask(JSONObject().put("op", "called").put("id", id).toString())?.let { runCatching { JSONObject(it) }.getOrNull() }
            val end = { envelope: JSONObject -> cancellation.tell = null; answer(envelope) }
            when {
                polled == null || polled.has("error") -> end(JSONObject().put("outcome", "interrupted").put("certainty", "uncertain").put("reason", "")
                    .put("message", "The app was reloaded while it ran: it may or may not have taken effect. Read before calling again."))
                polled.has("outcome") -> end(polled)
                now() - handed > END_MS -> {
                    // Its caller is answered now: what it started runs on, with no caller behind it.
                    ask(JSONObject().put("op", "cancel").put("id", id).toString())
                    end(JSONObject().put("outcome", "timeout").put("certainty", "uncertain").put("reason", "")
                        .put("message", "It may or may not have taken effect: read before calling again."))
                }
                else -> later(POLL_MS) { poll(cancellation, answer) }
            }
        }
    }

    /** The runner's `android` door tools whose `available when` is false now, a JSON array, which it tells when that
     * changes ([Native.toolsWithdrawn]): their functions disabled, the others back to the state they declare (enabled).
     * The state persists across launches, so the first turn of each tells it again. Main thread. */
    internal fun withdrawn(names: String) {
        if (Build.VERSION.SDK_INT < 36 || ids.isEmpty()) return
        val array = runCatching { org.json.JSONArray(names) }.getOrNull() ?: return
        val withdrawn = (0 until array.length()).map { array.getString(it) }.toSet()
        val context = Extensions.application ?: return
        val manager = context.getSystemService(android.app.appfunctions.AppFunctionManager::class.java) ?: return
        for ((tool, id) in ids) {
            val state = if (tool in withdrawn) android.app.appfunctions.AppFunctionManager.APP_FUNCTION_STATE_DISABLED
                else android.app.appfunctions.AppFunctionManager.APP_FUNCTION_STATE_DEFAULT
            manager.setAppFunctionEnabled(id, state, context.mainExecutor, object : android.os.OutcomeReceiver<Void, Exception> {
                override fun onResult(result: Void?) {}
                override fun onError(error: Exception) { android.util.Log.w("exact", "tools: $tool's enabled state: ${error.message}") }
            })
        }
    }
}

/** What the build writes beside an app's generated `AppFunctionService` (`exact.app.ExactToolFunctions`): each faced
 * tool's AppFunctions id, by tool name. */
interface ToolFunctions {
    val ids: Map<String, String>
}
