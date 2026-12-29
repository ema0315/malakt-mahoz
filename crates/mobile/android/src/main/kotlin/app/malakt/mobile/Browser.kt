package app.malakt.mobile

import android.annotation.SuppressLint
import android.content.Context
import androidx.compose.ui.geometry.Rect
import android.content.Intent
import android.content.MutableContextWrapper
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.print.PrintAttributes
import android.print.PrintManager
import android.provider.DocumentsContract
import android.view.ViewGroup
import android.webkit.URLUtil
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.ScriptHandler
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.net.URL
import javax.net.ssl.HttpsURLConnection
import org.json.JSONObject

val HEARS by lazy { listOf(WebViewFeature.WEB_MESSAGE_LISTENER, WebViewFeature.DOCUMENT_START_SCRIPT).all(WebViewFeature::isFeatureSupported) }

fun passkeys(context: Context) = WebViewFeature.isFeatureSupported(WebViewFeature.WEB_AUTHENTICATION) &&
    context.packageManager.services(Intent("android.service.credentials.CredentialProviderService")).isNotEmpty()

private fun PackageManager.services(intent: Intent) =
    if (Build.VERSION.SDK_INT >= 33) queryIntentServices(intent, PackageManager.ResolveInfoFlags.of(0)) else queryIntentServices(intent, 0)

private const val SEARCH = "https://www.google.com/search?q="

fun webURL(text: String): Uri? =
    Uri.parse(text).takeIf { it.scheme.equals("https", true) && !it.host.isNullOrEmpty() && it.userInfo == null }

private fun typedURL(text: String): Uri? {
    val raw = text.trim()
    if (raw.isEmpty()) return null
    if ("://" in raw) return webURL(raw)
    if (raw.none { it.isWhitespace() } && '.' in raw) webURL("https://$raw")?.let { return it }
    return webURL(SEARCH + Uri.encode(raw))
}

fun sameSite(page: String?, url: String): Boolean {
    val from = webURL(page ?: return false) ?: return false
    val to = webURL(url) ?: return false
    fun port(uri: Uri) = if (uri.port == -1) 443 else uri.port
    return from.host.equals(to.host, true) && port(from) == port(to)
}

fun WebView.readToneAgain() {
    val font = settings.cursiveFontFamily
    settings.cursiveFontFamily = "serif"
    settings.cursiveFontFamily = font
}

fun browsing(context: Context, window: Window) = checkNotNull(window.terminal.web).wake(context)

@SuppressLint("SetJavaScriptEnabled", "RequiresFeature")
class Browsing(app: Context) {
    private val app = app
    private val context = MutableContextWrapper(app)
    var page by mutableStateOf<String?>(null)
        private set
    var title by mutableStateOf("")
        private set
    var loading by mutableStateOf(false)
        private set
    var progress by mutableFloatStateOf(0f)
        private set
    var back by mutableStateOf(false)
        private set
    var forward by mutableStateOf(false)
        private set
    var missing by mutableStateOf(false)
        private set
    var fault by mutableStateOf("")
    var offer by mutableStateOf<String?>(null)
        private set
    var signed by mutableStateOf(false)
    var busy by mutableStateOf(false)
    var finding by mutableStateOf(false)
    var away by mutableStateOf("")
        private set
    var moved: (String) -> Unit = {}
    private var asked = ""
    val aim get() = page ?: asked
    var watched = ""
        private set
    private var script: ScriptHandler? = null
    var heard: (String, String) -> Unit = { _, _ -> }

    private val profile = Cookies.current

    val web = WebView(context).apply {
        Cookies.attach(this, profile)
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        settings.domStorageEnabled = true
        settings.javaScriptEnabled = true
        settings.useWideViewPort = true
        settings.loadWithOverviewMode = true
        settings.builtInZoomControls = true
        settings.displayZoomControls = false
        if (passkeys(app)) WebSettingsCompat.setWebAuthenticationSupport(settings, WebSettingsCompat.WEB_AUTHENTICATION_SUPPORT_FOR_BROWSER)
        else if (HEARS) WebViewCompat.addDocumentStartJavaScript(this, "delete window.PublicKeyCredential", setOf("*"))
        if (HEARS) WebViewCompat.addWebMessageListener(this, "ipc", setOf("*")) { _, message, from, top, _ ->
            val site = webURL(from.toString())?.host?.lowercase()
            if (top && site != null && message.type == WebMessageCompat.TYPE_STRING) message.data?.let { heard(site, it) }
        }
        webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                Cookies.saw(profile, request.url)
                return null
            }

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (webURL(request.url.toString()) == null) return request.isForMainFrame || request.url.scheme != "about"
                if (request.isForMainFrame && request.hasGesture() && !request.isRedirect) tell(request.url.toString())
                return false
            }

            override fun onPageStarted(view: WebView, url: String, icon: Bitmap?) {
                loading = true
                fault = ""
                read(url)
            }

            override fun doUpdateVisitedHistory(view: WebView, url: String, again: Boolean) {
                read(url)
                Cookies.soon()
            }

            override fun onPageFinished(view: WebView, url: String) {
                loading = false
                read(url)
                Cookies.soon()
            }

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (request.isForMainFrame) fault = error.description?.toString().orEmpty().ifEmpty { tr("ページを開けませんでした") }
            }
        }
        webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView, percent: Int) { this@Browsing.progress = percent / 100f }
            override fun onReceivedTitle(view: WebView, text: String?) { this@Browsing.title = text.orEmpty() }
        }
        setDownloadListener { url, _, _, _, _ -> if (webURL(url) != null) offer(url) }
        setFindListener { _, count, done -> if (done) missing = count == 0 }
    }

    private fun read(url: String) {
        page = url.takeIf { webURL(it) != null }
        back = web.canGoBack()
        forward = web.canGoForward()
    }

    fun hold(activity: Context, dark: Boolean) {
        context.baseContext = activity.toned(dark)
        web.readToneAgain()
    }

    fun release() {
        (web.parent as? ViewGroup)?.removeView(web)
        context.baseContext = app
    }

    fun go(text: String) {
        val url = typedURL(text)
        if (url == null) {
            fault = tr("HTTPS の URL を入力してください")
            return
        }
        tell(url.toString())
        show(url.toString())
    }

    private fun tell(url: String) {
        asked = url
        moved(url)
    }

    fun visit(url: String) {
        if (webURL(url) == null) away = url
        else if (url == asked || url == page) away = ""
        else show(url)
    }

    fun step(by: Int) {
        val past = web.copyBackForwardList()
        past.getItemAtIndex(past.currentIndex + by)?.let { tell(it.url) }
        web.goBackOrForward(by)
    }

    fun shut() {
        release()
        web.destroy()
    }

    private fun show(url: String) {
        away = ""
        fault = ""
        offer = null
        asked = url
        loading = true
        Cookies.first { if (asked == url) web.loadUrl(url) }
    }

    fun again() {
        if (aim.isNotEmpty()) show(aim)
    }

    fun print(activity: Context) {
        val name = title.ifEmpty { page.orEmpty() }
        activity.getSystemService(PrintManager::class.java).print(name, web.createPrintDocumentAdapter(name), PrintAttributes.Builder().build())
    }

    fun offer(url: String?) {
        signed = false
        offer = url
    }

    fun find(text: String) {
        if (text.isEmpty()) {
            missing = false
            web.clearMatches()
        } else web.findAllAsync(text)
    }

    fun watch(script: String) {
        if (script.isEmpty() || script == watched) return
        watched = script
        if (!HEARS) return
        this.script?.remove()
        this.script = WebViewCompat.addDocumentStartJavaScript(web, "if (window === window.top) { $script }", setOf("*"))
        web.evaluateJavascript(script, null)
    }

    suspend fun save(m: Mobile, place: suspend (String, String) -> Uri): String {
        val url = offer ?: return ""
        val cookie = if (signed && sameSite(page, url)) Cookies.jar(profile).getCookie(url) else null
        busy = true
        val profile = m.profile
        val id = m.fetched.run(profile, "start", "url" to url, "name" to URLUtil.guessFileName(url, null, null))
        try {
            return offMain {
                val link = URL(url).openConnection() as HttpsURLConnection
                try {
                    link.instanceFollowRedirects = false
                    if (!cookie.isNullOrEmpty()) link.setRequestProperty("Cookie", cookie)
                    link.connectTimeout = 15_000
                    link.readTimeout = 30_000
                    check(link.responseCode == 200) { tr("ダウンロードできませんでした") }
                    val type = link.contentType?.substringBefore(';')?.trim().orEmpty().ifEmpty { "application/octet-stream" }
                    val name = URLUtil.guessFileName(url, link.getHeaderField("Content-Disposition"), type)
                    val to = place(name, type)
                    val size = link.inputStream.use { from -> checkNotNull(app.contentResolver.openOutputStream(to, "wt")).use { from.copyTo(it) } }
                    Saved(name, to, size)
                } finally { link.disconnect() }
            }.let { saved ->
                m.fetched.run(profile, "done", "id" to id, "name" to saved.name, "size" to saved.size, "place" to saved.place.toString())
                offer = null
                saved.name
            }
        } catch (failure: Exception) {
            m.fetched.run(profile, "failed", "id" to id, "why" to (failure.message ?: tr("ダウンロードできませんでした")))
            throw failure
        } finally { busy = false }
    }
}

private class Saved(val name: String, val place: Uri, val size: Long)

private fun folder(context: Context, tree: Uri, sub: String): Uri {
    val root = DocumentsContract.getTreeDocumentId(tree)
    val whole = DocumentsContract.buildDocumentUriUsingTree(tree, root)
    if (sub.isEmpty()) return whole
    val columns = arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_DOCUMENT_ID)
    context.contentResolver.query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, root), columns, null, null, null)?.use { rows ->
        while (rows.moveToNext()) if (rows.getString(0) == sub) return DocumentsContract.buildDocumentUriUsingTree(tree, rows.getString(1))
    }
    return DocumentsContract.createDocument(context.contentResolver, whole, DocumentsContract.Document.MIME_TYPE_DIR, sub) ?: error(tr("フォルダーを作成できませんでした"))
}

@Composable
fun Browser(m: Mobile, window: Window, pane: Web, modifier: Modifier, solo: Terminal? = null) {
    val context = LocalContext.current
    val browsing = remember(pane) { pane.wake(context) }
    val focus = remember { FocusRequester() }
    val manager = LocalFocusManager.current
    var typing by remember(window) { mutableStateOf<String?>(null) }
    LaunchedEffect(browsing.title) { window.entitle(Place("browser"), browsing.title) }
    val lan = rememberLan()
    LaunchedEffect(browsing, browsing.fault) {
        if (browsing.fault.isNotEmpty() && context.needsLan(listOf(browsing.aim))) lan { if (context.mayUseLan()) browsing.again() }
    }
    val notices = m.base.obj("jobs").text("notices")
    LaunchedEffect(browsing, notices) {
        browsing.heard = m::hear
        browsing.watch(notices)
    }
    val pick = rememberLauncherForActivityResult(CreateDocument("application/octet-stream")) { uri ->
        if (uri != null) m.run {
            runCatching { context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
            browsing.save(m) { _, _ -> uri }
        }
    }
    fun save() {
        val url = browsing.offer ?: return
        val jobs = m.base.obj("jobs")
        val tree = m.prefs.getString("downloads.${m.profile}", null)
        if (jobs.optBoolean("ask", true) || tree.isNullOrEmpty()) pick.launch(URLUtil.guessFileName(url, null, null))
        else m.run {
            val name = browsing.save(m) { name, type ->
                DocumentsContract.createDocument(context.contentResolver, folder(context, Uri.parse(tree), jobs.text("folder")), type, name) ?: error(tr("ファイルを作成できませんでした"))
            }
        }
    }
    Column(modifier.testTag("browser-page")) {
        val field: @Composable RowScope.() -> Unit = {
            Entry(
                typing ?: browsing.away.ifEmpty { browsing.page.orEmpty() }, { typing = it }, Modifier.weight(1f).padding(horizontal = s(1)), tr("URL を入力、または検索"), "URL", "browser-url",
                small = true, focus = focus, all = true, kind = KeyboardType.Uri, action = ImeAction.Go, leave = { typing = null },
            ) {
                typing?.takeIf { it.isNotBlank() }?.let(browsing::go)
                manager.clearFocus()
            }
        }
        val reload: @Composable () -> Unit = {
            if (browsing.loading) Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("読み込みを止める"), tag = "browser-stop") { browsing.web.stopLoading() }
            else Btn(icon = "rotate-cw", fill = Fill.Ghost, size = Big.S, tip = tr("読み込み直す"), tag = "browser-reload", enabled = browsing.page != null || browsing.fault.isNotEmpty()) { browsing.again() }
        }
        if (solo != null) TopRow(m, solo, browsing) {
            field()
            reload()
        }
        else Snug {
            Line(Modifier.fillMaxWidth().height(maxOf(s(9), TOUCH)).padding(horizontal = 4.dp), 0.dp) {
                if (typing == null) {
                    Btn(icon = "arrow-left", fill = Fill.Ghost, size = Big.S, tip = tr("戻る"), tag = "browser-back", enabled = browsing.back) { browsing.step(-1) }
                    Btn(icon = "arrow-right", fill = Fill.Ghost, size = Big.S, tip = tr("進む"), tag = "browser-forward", enabled = browsing.forward) { browsing.step(1) }
                    reload()
                }
                field()
                Btn(icon = "external-link", fill = Fill.Ghost, size = Big.S, tip = tr("ブラウザで開く"), tag = "browser-external", enabled = browsing.page != null) { browsing.page?.let(m::browse) }
                FetchedButton(m)
                Btn(icon = "ellipsis", fill = Fill.Ghost, size = Big.S, tip = tr("操作"), tag = "browser-menu", enabled = browsing.page != null, place = { at -> pageMenu(m, browsing, context, at) }) {}
            }
        }
        val progress by animateFloatAsState(if (browsing.loading) browsing.progress else 0f, if (Look.still || !browsing.loading) snap() else tween(200), label = "progress")
        Box(Modifier.fillMaxWidth().height(2.dp)) { Box(Modifier.fillMaxWidth(progress).fillMaxHeight().background(C.primary)) }
        browsing.offer?.let { url ->
            Line(Modifier.fillMaxWidth().bottomLine().padding(s(3), s(1))) {
                Icon("file-down", size = rem(.875f), tint = C.mutedText)
                Txt(Uri.parse(url).lastPathSegment ?: Uri.parse(url).host.orEmpty(), Modifier.weight(1f), Size.XS, lines = 1)
                if (sameSite(browsing.page, url)) Chip(tr("ログインを使う"), browsing.signed, tag = "download-signed") { browsing.signed = !browsing.signed }
                Btn(tr("保存"), fill = Fill.Primary, size = Big.S, tag = "download-save", busy = browsing.busy) { save() }
                RemoveX(tr("閉じる"), "download-close") { browsing.offer(null) }
            }
        }
        if (browsing.finding) FindBar(browsing)
        Box(Modifier.fillMaxWidth().weight(1f), Alignment.Center) {
            if (browsing.away.isNotEmpty()) Column(Modifier.padding(s(4)), Arrangement.spacedBy(s(2)), Alignment.CenterHorizontally) {
                Icon("monitor", size = s(8), tint = C.mutedText)
                if (browsing.away.startsWith("artifact:")) Btn(tr("アーティファクトを開く"), "panels-top-left", fill = Fill.Ghost, size = Big.S, tag = "browser-artifact") {
                    m.run { m.go(m.send(native("page_link", "url" to browsing.away))) }
                }
                else Txt(tr("PC で開くページです"), align = TextAlign.Center)
            }
            else if (browsing.fault.isNotEmpty()) Column(Modifier.padding(s(4)), Arrangement.spacedBy(s(2)), Alignment.CenterHorizontally) {
                Txt(browsing.fault, color = C.danger, align = TextAlign.Center)
                Btn(tr("もう一度開く"), "rotate-cw", fill = Fill.Ghost, size = Big.S, tag = "browser-retry") { browsing.again() }
            }
            else if (browsing.page == null && !browsing.loading) Box(Modifier.fillMaxSize().tap { focus.requestFocus() }, Alignment.Center) { Icon("globe", size = s(8), tint = C.mutedText) }
            else key(browsing) {
                val device = isSystemInDarkTheme()
                AndroidView(
                    modifier = Modifier.fillMaxSize().clipToBounds().testTag("browser-view"),
                    factory = { activity ->
                        browsing.release()
                        browsing.hold(activity, device)
                        FrameLayout(activity).apply { addView(browsing.web, FrameLayout.LayoutParams(-1, -1)) }
                    },
                    update = { browsing.hold(it.context, device) },
                    onRelease = { browsing.release() },
                )
            }
        }
    }
}

fun pageMenu(m: Mobile, browsing: Browsing, context: Context, at: Rect) {
    m.run {
        val translation = m.send(native("page_menu", "url" to browsing.page.orEmpty()))
        m.layers.menu(at, choices(m, browsing, context, translation), Corner.TopRight)
    }
}

private fun choices(m: Mobile, browsing: Browsing, context: Context, translation: JSONObject) = listOf(
    Choice(tr("ページ内を検索"), "search") { browsing.finding = true },
    Choice(translation.text("name"), "languages") { browsing.go(translation.text("to")) },
    Choice(tr("印刷"), "printer") { m.attempt { browsing.print(context) } },
    Choice(tr("URL をコピー"), "copy") { m.copy(browsing.page.orEmpty()) },
    Choice(tr("保存"), "file-down") { browsing.offer(browsing.page) },
)

@Composable
private fun FindBar(browsing: Browsing) {
    val focus = remember { FocusRequester() }
    var text by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Snug {
        Line(Modifier.fillMaxWidth().height(maxOf(s(9), TOUCH)).topLine().padding(horizontal = 4.dp), 0.dp) {
            Entry(
                text, {
                    text = it
                    browsing.find(it)
                },
                Modifier.weight(1f).padding(horizontal = s(1)), tr("ページ内を検索"), tag = "browser-find", icon = "search", small = true, focus = focus, action = ImeAction.Search,
            ) { browsing.web.findNext(true) }
            if (browsing.missing) Txt(tr("見つかりません"), size = Size.XS, color = C.danger)
            Btn(icon = "chevron-up", fill = Fill.Ghost, size = Big.S, tip = tr("前を検索"), tag = "browser-find-previous") { browsing.web.findNext(false) }
            Btn(icon = "chevron-down", fill = Fill.Ghost, size = Big.S, tip = tr("次を検索"), tag = "browser-find-next") { browsing.web.findNext(true) }
            Btn(icon = "x", fill = Fill.Ghost, size = Big.S, tip = tr("閉じる"), tag = "browser-find-close") {
                browsing.find("")
                browsing.finding = false
            }
        }
    }
}
