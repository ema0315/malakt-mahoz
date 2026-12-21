package app.malakt.mobile

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.webkit.*
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.*
import org.json.JSONObject
import org.json.JSONTokener
import java.net.URL
import java.time.LocalDate
import javax.net.ssl.HttpsURLConnection

@Composable
fun FolderSetting(m:Mobile){
    val context=LocalContext.current
    val prefs=context.getSharedPreferences("profiles",0)
    val key="downloads."+m.profile
    var name by remember {mutableStateOf(prefs.getString(key,"").orEmpty())}
    val picker=rememberLauncherForActivityResult(OpenDocumentTree()){uri->
        if(uri!=null)try {
            context.contentResolver.takePersistableUriPermission(uri,Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            prefs.edit().putString(key,uri.toString()).apply()
            name=uri.toString()
        } catch(e:Exception){m.error=e.message.orEmpty()}
    }
    Column{
        TextButton(onClick={picker.launch(null)}){Text("ダウンロードの保存先を選択")}
        Text(if(name.isEmpty())"毎回選択" else Uri.decode(Uri.parse(name).lastPathSegment.orEmpty()))
        Text("日付のフォルダには YYYY-MM-DD などを入力します。空欄ではフォルダを作りません。")
    }
}

private fun destination(context:Context,tree:Uri,pattern:String,name:String,type:String):Uri{
    val resolver=context.contentResolver
    val id=DocumentsContract.getTreeDocumentId(tree)
    var folder=DocumentsContract.buildDocumentUriUsingTree(tree,id)
    val date=LocalDate.now().toString().split("-")
    val sub=pattern.replace("YYYY",date[0]).replace("MM",date[1]).replace("DD",date[2]).filter {it.isLetterOrDigit() || it in "-_"}.take(60)
    if(sub.isNotEmpty()){
        val children=DocumentsContract.buildChildDocumentsUriUsingTree(tree,id)
        var found:Uri?=null
        resolver.query(children,arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME,DocumentsContract.Document.COLUMN_DOCUMENT_ID),null,null,null)?.use {cursor->
            while(cursor.moveToNext()) if(cursor.getString(0)==sub){
                found=DocumentsContract.buildDocumentUriUsingTree(tree,cursor.getString(1))
                break
            }
        }
        folder=found ?: DocumentsContract.createDocument(resolver,folder,DocumentsContract.Document.MIME_TYPE_DIR,sub) ?: error("フォルダーを作成できません")
    }
    return DocumentsContract.createDocument(resolver,folder,type,name) ?: error("ファイルを作成できません")
}

private fun validUrl(raw:String):Boolean{
    val uri=Uri.parse(raw)
    return uri.scheme=="https" && !uri.host.isNullOrEmpty() && uri.userInfo==null
}

internal fun sameDownloadOrigin(page:String?,url:String):Boolean {
    if(page==null || !validUrl(page) || !validUrl(url))return false
    return runCatching {
        val a=java.net.URI(page)
        val b=java.net.URI(url)
        a.host!=null && a.host.equals(b.host,true) && a.rawUserInfo==null && b.rawUserInfo==null &&
            (if(a.port==-1)443 else a.port)==(if(b.port==-1)443 else b.port)
    }.getOrDefault(false)
}

@Composable
fun BrowserPane(m:Mobile,initial:String="",insert:((String)->Unit)?=null) {
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    val target=m.profile
    val jobs=m.home.optJSONObject("jobs") ?: JSONObject()
    var address by remember {mutableStateOf(initial.split(Regex("\\s+")).firstOrNull {it.startsWith("https://")}.orEmpty())}
    var note by remember {mutableStateOf("")}
    var host by remember {mutableStateOf("")}
    var loading by remember {mutableStateOf(false)}
    var busy by remember {mutableStateOf(false)}
    var pending by remember {mutableStateOf("")}
    var pendingLogin by remember {mutableStateOf(false)}
    var useLogin by remember(address,host,loading) {mutableStateOf(false)}
    val web=remember(target){
        WebView(context).apply {
            settings.allowFileAccess=false
            settings.allowContentAccess=false
            settings.mixedContentMode=WebSettings.MIXED_CONTENT_NEVER_ALLOW
            settings.domStorageEnabled=true
            settings.javaScriptEnabled=true
            webViewClient=object:WebViewClient(){
                override fun shouldOverrideUrlLoading(view:WebView,request:WebResourceRequest)=!validUrl(request.url.toString())
                override fun onPageStarted(view:WebView,url:String,icon:android.graphics.Bitmap?){loading=true;host=""}
                override fun onPageFinished(view:WebView,url:String){
                    loading=false
                    if(validUrl(url)){address=url;host=Uri.parse(url).host.orEmpty().lowercase()}
                }
            }
            setDownloadListener {url,_,_,_,_->address=url;note="保存を押して保存先を選択してください"}
        }
    }
    DisposableEffect(web){onDispose{web.stopLoading();web.destroy()}}
    fun open(){
        val url=address.trim().let {if(it.contains("://"))it else "https://$it"}
        if(!validUrl(url)){note="認証情報を含まない HTTPS URL を指定してください";return}
        note=""
        web.loadUrl(url)
    }
    fun download(url:String,file:Uri?,folder:Uri?,login:Boolean) {
        if(busy || m.locked || target!=m.profile || !validUrl(url))return
        if(login && !sameDownloadOrigin(web.url,url)){note="同じサイトのファイルを選んでください";return}
        val cookie=if(login)CookieManager.getInstance().getCookie(url) else null
        busy=true
        scope.launch{
            try {
                withContext(Dispatchers.IO) {
                    val connection=URL(url).openConnection() as HttpsURLConnection
                    try{
                        connection.instanceFollowRedirects=false
                        if(!cookie.isNullOrEmpty())connection.setRequestProperty("Cookie",cookie)
                        connection.connectTimeout=15000
                        connection.readTimeout=30000
                        require(connection.responseCode==200){"ダウンロードできません。直接取得できる URL を指定してください"}
                        val type=connection.contentType?.substringBefore(';') ?: "application/octet-stream"
                        val dest=file ?: destination(context,requireNotNull(folder),jobs.text("pattern"),URLUtil.guessFileName(url,null,type),type)
                        connection.inputStream.use {input->
                            requireNotNull(context.contentResolver.openOutputStream(dest,"wt")).use {out->input.copyTo(out)}
                        }
                    }finally{connection.disconnect()}
                }
                note="保存しました"
            }catch(e:Exception){note=e.message.orEmpty()}finally{busy=false}
        }
    }
    val picker=rememberLauncherForActivityResult(CreateDocument("application/octet-stream")){uri->if(uri!=null)download(pending,uri,null,pendingLogin)}
    fun save(){
        if(!validUrl(address)){note="保存するファイルの HTTPS URL を指定してください";return}
        val tree=context.getSharedPreferences("profiles",0).getString("downloads.$target",null)
        pendingLogin=useLogin
        useLogin=false
        if(jobs.optBoolean("ask",true) || tree==null){
            pending=address
            picker.launch(URLUtil.guessFileName(address,null,null))
        }else download(address,null,Uri.parse(tree),pendingLogin)
    }
    val permitted=jobs.optBoolean(if(host=="slack.com" || host.endsWith(".slack.com"))"slack" else "links")
    fun quote(){
        if(host.isEmpty() || m.locked || m.profile!=target || (insert!=null && !permitted))return
        val url=web.url ?: return
        if(Uri.parse(url).host?.lowercase()!=host)return
        web.evaluateJavascript("(window.getSelection().toString() || document.body.innerText).slice(0,4000)"){raw->
            if(m.locked || m.profile!=target || web.url!=url)return@evaluateJavascript
            val text=runCatching {JSONTokener(raw).nextValue() as? String}.getOrNull() ?: return@evaluateJavascript
            if(insert!=null)insert("引用（$host）\n$text")
            else if(jobs.optBoolean("browser"))scope.launch{
                try{
                    val v=JSONObject().put("source","browser").put("app",host).put("title",web.title.orEmpty()).put("body",text)
                    val result=m.send(native("incoming").put("command","capture").put("values",v),target)
                    note=if(result.optBoolean("changed"))"最近の外部通知に追加しました" else "新しく一致するルールがありません"
                    if(result.optBoolean("changed"))m.refresh()
                }catch(e:Exception){note=e.message.orEmpty()}
            }
        }
    }
    Column(Modifier.fillMaxSize().padding(8.dp)){
        if(loading || busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        if(host.isEmpty() && !loading)Text("HTTPS の URL を入力して開きます。ファイルの URL を入力して保存することもできます。")
        AndroidView(factory={web},modifier=Modifier.weight(1f).fillMaxWidth())
        if(insert==null && !loading && sameDownloadOrigin(web.url,address))Row(verticalAlignment=androidx.compose.ui.Alignment.CenterVertically){
            Checkbox(useLogin,{useLogin=it})
            Text("今回の保存にこのサイトのログインを使う",style=MaterialTheme.typography.bodySmall)
        }
        if(note.isNotEmpty())Text(note)
        Row{
            TextButton(onClick={web.goBack()},enabled=host.isNotEmpty() && web.canGoBack()){Text("戻る")}
            TextButton(onClick={web.goForward()},enabled=host.isNotEmpty() && web.canGoForward()){Text("進む")}
            Spacer(Modifier.weight(1f))
            if(insert!=null)TextButton(onClick={quote()},enabled=permitted && host.isNotEmpty()){Text("選択範囲か本文を引用")}
            else {
                if(jobs.optBoolean("browser"))TextButton(onClick={quote()},enabled=host.isNotEmpty()){Text("通知に取込")}
                Button(onClick={save()},enabled=!busy){Text("保存")}
            }
        }
        Row{
            OutlinedTextField(address,{address=it},label={Text("HTTPS URL")},singleLine=true,modifier=Modifier.weight(1f),
                keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Uri,imeAction=ImeAction.Go),keyboardActions=KeyboardActions(onGo={open()}))
            Button(onClick={open()}){Text("開く")}
        }
    }
}
