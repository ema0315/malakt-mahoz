package app.malakt.mobile

import android.webkit.WebView
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import com.google.android.gms.tasks.Task
import com.google.mlkit.common.model.DownloadConditions
import com.google.mlkit.nl.languageid.LanguageIdentification
import com.google.mlkit.nl.translate.TranslateLanguage
import com.google.mlkit.nl.translate.Translation
import com.google.mlkit.nl.translate.TranslatorOptions
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.coroutines.suspendCoroutine
import org.json.JSONArray

// https://docs.cloud.google.com/translate/attribution
private const val DISCLAIMER = "THIS SERVICE MAY CONTAIN TRANSLATIONS POWERED BY GOOGLE. GOOGLE DISCLAIMS ALL WARRANTIES RELATED TO THE TRANSLATIONS, EXPRESS OR IMPLIED, INCLUDING ANY WARRANTIES OF ACCURACY, RELIABILITY, AND ANY IMPLIED WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT."

sealed interface Translated {
    data object Running : Translated
    data object Done : Translated
    class Failed(val why: String) : Translated
}

private class Untranslatable(message: String) : Exception(message)

private suspend fun <T> Task<T>.got(): T = suspendCoroutine { next ->
    addOnSuccessListener { next.resume(it) }.addOnFailureListener { next.resumeWithException(it) }
}

private suspend fun WebView.page(script: String, call: String): String =
    suspendCoroutine { next -> evaluateJavascript("$script;window.__malaktTranslation.$call") { next.resume(it) } }

// https://developers.google.com/ml-kit/language/identification/android
private suspend fun languageOf(text: String): String {
    val identifier = LanguageIdentification.getClient()
    val found = try { identifier.identifyLanguage(text).got() } finally { identifier.close() }
    if (found == "und") throw Untranslatable(tr("ページの言語を判定できませんでした"))
    return TranslateLanguage.fromLanguageTag(found.substringBefore('-')) ?: throw Untranslatable(tr("ページの言語の翻訳に対応していません"))
}

private fun target(code: String): String =
    code.takeUnless { it.equals("zh-hant", true) }?.let { TranslateLanguage.fromLanguageTag(it.substringBefore('-')) }
        ?: throw Untranslatable(tr("表示言語への翻訳に対応していません"))

// https://developers.google.com/ml-kit/language/translation/android
private suspend fun translated(texts: List<String>, to: String): List<String> {
    val into = target(to)
    val from = languageOf(texts.joinToString("\n"))
    if (from == into) throw Untranslatable(tr("ページは表示言語で書かれています"))
    val translator = Translation.getClient(TranslatorOptions.Builder().setSourceLanguage(from).setTargetLanguage(into).build())
    try {
        translator.downloadModelIfNeeded(DownloadConditions.Builder().build()).got()
        return texts.map { translator.translate(it).got() }
    } finally { translator.close() }
}

suspend fun translatePage(web: WebView, script: String, to: String, current: () -> Boolean): Translated {
    return try {
        val found = JSONArray(web.page(script, "take()"))
        val texts = List(found.length(), found::getString)
        if (texts.isNotEmpty()) {
            val out = translated(texts, to)
            if (current()) web.page(script, "put(${JSONArray(out)})")
        }
        Translated.Done
    } catch (cancelled: kotlin.coroutines.cancellation.CancellationException) {
        throw cancelled
    } catch (failure: Untranslatable) {
        Translated.Failed(failure.message.orEmpty())
    } catch (failure: Exception) {
        Translated.Failed(tr("翻訳できませんでした"))
    }
}

suspend fun restorePage(web: WebView, script: String) {
    web.page(script, "restore()")
}

@Composable
fun TranslationBar(m: Mobile, browsing: Browsing) {
    val shown = browsing.translation ?: return
    Line(Modifier.fillMaxWidth().bottomLine().padding(s(3), s(1)).testTag("browser-translation")) {
        Image(painterResource(if (C.dark) R.drawable.translated_by_google_dark else R.drawable.translated_by_google), "powered by Google Translate")
        Box(Modifier.weight(1f)) {
            if (shown == Translated.Running) Txt(tr("翻訳中"), size = Size.XS, color = C.mutedText)
            if (shown is Translated.Failed) Txt(shown.why, size = Size.XS, color = C.danger)
        }
        Btn(icon = "info", fill = Fill.Ghost, size = Big.S, tip = tr("翻訳の免責事項"), tag = "translation-disclaimer") {
            m.layers.dialog(tr("翻訳の免責事項")) { Txt(DISCLAIMER, size = Size.SM) }
        }
        if (shown is Translated.Failed) RemoveX(tr("閉じる"), "translation-close") { browsing.dismissTranslation() }
    }
}
