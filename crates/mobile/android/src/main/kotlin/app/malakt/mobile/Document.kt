package app.malakt.mobile

import android.util.Base64
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.zIndex
import android.view.ViewOutlineProvider
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import org.json.JSONObject

private const val origin="https://artifact.invalid/"
private const val policy="default-src 'none'; img-src 'self' data: blob:; media-src 'self' data: blob:; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; frame-src 'self'; base-uri 'none'; form-action 'none'; worker-src 'none'"

private class LocalFiles(document: JSONObject): WebViewClient() {
    private val cache = document.text("cache")
    private val assets = document.rows("assets").associateBy { it.text("name") }

    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) =
        request.isForMainFrame || !request.url.toString().startsWith(origin)

    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val uri=request.url
        if (uri.scheme=="data" || uri.scheme=="blob" || uri.scheme=="about") return null
        val file=if(uri.toString().startsWith(origin)) assets[uri.path?.removePrefix("/")] else null
        if(file==null) return WebResourceResponse("text/plain","utf-8",403,"Blocked",emptyMap(),byteArrayOf().inputStream())
        val slot=file.text("slot").toUIntOrNull()
        val stream=if(slot==null) Base64.decode(file.text("data"),Base64.DEFAULT).inputStream()
            else runCatching {java.io.File(cache,slot.toString()).inputStream()}.getOrNull()
                ?: return WebResourceResponse("text/plain","utf-8",404,"Missing",emptyMap(),byteArrayOf().inputStream())
        val headers=mapOf("Content-Security-Policy" to policy,"Cache-Control" to "no-store")
        return WebResourceResponse(file.text("mime").substringBefore(';'),"utf-8",200,"OK",headers,stream)
    }
}

@Composable
fun DocumentPreview(document: JSONObject, close: ()->Unit) {
    var scripts by remember { mutableStateOf(false) }
    Dialog(onDismissRequest=close,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        Surface(Modifier.fillMaxSize()) {
            Column {
                Surface(Modifier.fillMaxWidth().zIndex(1f)) {
                    Column {
                        Row(Modifier.fillMaxWidth().padding(horizontal=16.dp),verticalAlignment=Alignment.CenterVertically) {
                            Text("プレビュー",Modifier.weight(1f),style=MaterialTheme.typography.titleMedium)
                            TextButton(onClick=close) { Text("プレビューを閉じる") }
                        }
                        Row(Modifier.fillMaxWidth().padding(horizontal=16.dp),verticalAlignment=Alignment.CenterVertically) {
                            Text("信頼できる文書のスクリプトを実行",Modifier.weight(1f),style=MaterialTheme.typography.bodySmall)
                            Switch(scripts,{scripts=it})
                        }
                    }
                }
                key(scripts) {
                    AndroidView(modifier=Modifier.fillMaxWidth().weight(1f).clipToBounds(),factory={ctx ->
                        WebView(ctx).apply {
                            outlineProvider=ViewOutlineProvider.BOUNDS
                            clipToOutline=true
                            settings.allowFileAccess=false
                            settings.allowContentAccess=false
                            settings.blockNetworkLoads=true
                            settings.domStorageEnabled=false
                            settings.javaScriptEnabled=scripts
                            settings.setSupportMultipleWindows(false)
                            webViewClient=LocalFiles(document)
                            val head="""<meta http-equiv="Content-Security-Policy" content="$policy"><meta name="viewport" content="width=device-width,initial-scale=1">"""
                            loadDataWithBaseURL(origin,head+document.text("html"),"text/html","utf-8",null)
                        }
                    },onRelease={it.stopLoading();it.destroy()})
                }
            }
        }
    }
}
