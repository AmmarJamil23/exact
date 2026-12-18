// @exact/search-index on Android (LLP 1133.023 D4, §9): the mirror only, which the host keeps
// (`dev.exact.canvas.ContentIndex`), so its tool door resolves AppFunctions' entity parameters from the same entries.
package exact.searchindex

import dev.exact.canvas.ContentIndex
import dev.exact.canvas.ExactExtension
import dev.exact.canvas.ExtensionContext
import org.json.JSONArray
import org.json.JSONObject

class SearchIndexModule(context: ExtensionContext) : ExactExtension(context) {
    private val index get() = ContentIndex(context.application.filesDir)

    override fun later(name: String, args: JSONObject, reply: (JSONObject) -> Unit) {
        val refused = when (name) {
            "setContentIndex" -> index.set(args.optString("kind").takeIf { args.has("kind") }, args.optJSONArray("entries") ?: JSONArray(), args.opt("within"))
            "addContentIndexEntry" -> index.add(args.optJSONObject("description") ?: JSONObject(), args.opt("within"))
            "deleteContentIndexEntry" -> { index.delete(args.optString("id")); null }
            "contentIndexEntries" -> return reply(JSONObject().put("exact:answer", JSONArray(index.entries().map { JSONObject(it.toString()).apply { remove("within") } })))
            else -> return reply(JSONObject().put("error", "NotSupportedError"))
        }
        if (refused != null) return reply(JSONObject().put("error", refused))
        context.changed("search-index.contentIndexEntries")
        reply(JSONObject())
    }
}
