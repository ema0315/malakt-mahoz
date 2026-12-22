package app.malakt.mobile

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

data class Answer(val task: String, val comment: String, val bot: String)

fun Mobile.answering(id: String): List<JSONObject> = answers.filter { it.task == id }.mapNotNull { bot(it.bot) }

fun Mobile.said(id: String, done: JSONObject) {
    arrange(id, true)
    for (bot in done.strings("calls")) answer(Answer(id, done.text("id"), bot))
}

private fun Mobile.answer(one: Answer) {
    if (one in answers) return
    val target = profile
    answers.add(one)
    scope.launch {
        try {
            val talk = talk(one.bot)
            val served = talk.served()
            val config = served.config ?: error("${served.name} の接続を設定してください")
            send(native("answer", "comment" to one.comment, "bot" to one.bot, "values" to talk.fields(served, config)), target)
            if (target == profile && !locked) load()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (failure: Exception) { if (target == profile) fail(failure.message.orEmpty()) }
        finally { if (target == profile) answers.remove(one) }
    }
}
