package app.malakt.mobile

import android.app.*
import android.app.job.*
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.IBinder
import androidx.compose.runtime.*
import androidx.compose.material3.*
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.*
import java.text.DateFormat
import java.util.Date

object BackgroundWork {
    const val id=19743
    var active by mutableStateOf(false)
    var visible=false
    private var running=false
    private val processing=mutableSetOf<String>()
    fun begin(target:String)=processing.add(target)
    fun finish(target:String){processing.remove(target)}
    private val labels=mapOf("tick" to "定時・繰り返し","daily" to "毎日の声かけ","routine" to "ルーティン","watch" to "GitHub の通知","release" to "更新の確認","alerts" to "期限通知","settings" to "設定の読み込み")
    fun record(context:Context,target:String,command:String,ok:Boolean){
        context.getSharedPreferences("profiles",0).edit().putLong("checked.$target.$command",System.currentTimeMillis()).putBoolean("ok.$target.$command",ok).apply()
    }
    fun history(context:Context,target:String):List<String>{
        val prefs=context.getSharedPreferences("profiles",0)
        return labels.mapNotNull {(job,label)->
            val at=prefs.getLong("checked.$target.$job",0)
            if(at==0L)null else label+(if(prefs.getBoolean("ok.$target.$job",false))"　確認済み　" else "　失敗　")+DateFormat.getDateTimeInstance().format(Date(at))
        }
    }
    fun allowed(context:Context,target:String):Boolean {
        val prefs=context.getSharedPreferences("profiles",0)
        return prefs.getString("current","data")==target && prefs.getBoolean("background.$target",false)
            && !prefs.getBoolean("lock.$target",false) && !context.getSystemService(KeyguardManager::class.java).isDeviceLocked
    }
    fun schedule(context:Context):Boolean {
        val prefs=context.getSharedPreferences("profiles",0)
        val target=prefs.getString("current","data")!!
        val scheduler=context.getSystemService(JobScheduler::class.java)
        if(!prefs.getBoolean("background.$target",false) || prefs.getBoolean("lock.$target",false)){
            scheduler.cancel(id)
            stop(context)
            return true
        }
        if(scheduler.getPendingJob(id)!=null)return true
        val job=JobInfo.Builder(id,ComponentName(context,PeriodicWork::class.java))
            .setPeriodic(15*60_000L).setPersisted(true).build()
        return scheduler.schedule(job)==JobScheduler.RESULT_SUCCESS
    }
    fun stop(context:Context) {context.stopService(Intent(context,ActiveWork::class.java))}
    suspend fun perform(app:Application,manual:Boolean=false):Boolean {
        val prefs=app.getSharedPreferences("profiles",0)
        val target=prefs.getString("current","data")!!
        if(running || target in processing || !allowed(app,target))return false
        var step="settings"
        running=true
        return try{
            val m=Mobile(app,worker=true)
            val jobs=m.send(native("job").put("command","settings"))
            if(!allowed(app,target))return false
            record(app,target,step,true)
            m.home=org.json.JSONObject().put("jobs",jobs)
            val ok=m.pulse(manual)
            currentCoroutineContext().ensureActive()
            if(!allowed(app,target))return false
            if(m.hasAlerts){
                step="alerts"
                m.updateAlarms(true)
                record(app,target,step,true)
            }
            if(!allowed(app,target))return false
            prefs.edit().putLong("backgroundDate.$target",System.currentTimeMillis()).putBoolean("backgroundOK.$target",ok).apply()
            ok
        }catch(e:CancellationException){throw e}
        catch(_:Exception){
            if(allowed(app,target)){
                record(app,target,step,false)
                prefs.edit().putLong("backgroundDate.$target",System.currentTimeMillis()).putBoolean("backgroundOK.$target",false).apply()
            }
            false
        }
        finally{running=false}
    }
}

class PeriodicWork:JobService(){
    private var job:Job?=null
    override fun onStartJob(params:JobParameters):Boolean{
        if(BackgroundWork.visible || BackgroundWork.active)return false
        job=CoroutineScope(Dispatchers.Main).launch {
            BackgroundWork.perform(application)
            if(isActive)jobFinished(params,false)
        }
        return true
    }
    override fun onStopJob(params:JobParameters):Boolean{
        job?.cancel()
        return false
    }
}

class ActiveWork:Service(){
    private var job:Job?=null
    override fun onBind(intent:Intent?):IBinder?=null
    override fun onStartCommand(intent:Intent?,flags:Int,startId:Int):Int{
        if(intent?.action=="stop"){
            stopSelf()
            return START_NOT_STICKY
        }
        val channel="maintenance"
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(channel,"自動処理",NotificationManager.IMPORTANCE_LOW))
        val open=PendingIntent.getActivity(this,0,Intent(this,Main::class.java),PendingIntent.FLAG_IMMUTABLE)
        val stop=PendingIntent.getService(this,1,Intent(this,ActiveWork::class.java).setAction("stop"),PendingIntent.FLAG_IMMUTABLE)
        val notice=Notification.Builder(this,channel).setContentTitle("自動処理を実行中")
            .setContentText("定時タスクと bot を確認します。端末ロック中は休止します。")
            .setSmallIcon(R.drawable.icon).setOngoing(true).setContentIntent(open)
            .addAction(Notification.Action.Builder(null,"停止",stop).build()).build()
        startForeground(BackgroundWork.id,notice)
        BackgroundWork.active=true
        job?.cancel()
        job=CoroutineScope(Dispatchers.Main).launch {
            while(isActive){
                if(!BackgroundWork.visible)BackgroundWork.perform(application)
                delay(30_000)
            }
        }
        return START_NOT_STICKY
    }
    override fun onDestroy(){
        job?.cancel()
        BackgroundWork.active=false
        super.onDestroy()
    }
}

@Composable
fun BackgroundSettings(m:Mobile){
    val context=LocalContext.current
    val prefs=context.getSharedPreferences("profiles",0)
    val target=m.profile
    var enabled by remember(target){mutableStateOf(prefs.getBoolean("background.$target",false))}
    var status by remember(target){mutableStateOf("")}
    val scope=rememberCoroutineScope()
    var checking by remember(target){mutableStateOf(false)}
    var history by remember(target){mutableStateOf(BackgroundWork.history(context,target))}
    Text("バックグラウンドで自動処理")
    Switch(enabled,{value->
        enabled=value
        prefs.edit().putBoolean("background.$target",value).apply()
        status=if(BackgroundWork.schedule(context))"" else "自動処理を予約できませんでした"
    })
    Text("選択中のプロファイルで定時タスク・繰り返し・期限通知を更新します。有効な bot の声かけ、ルーティン、外部サービスの確認では通信料や API 料金がかかります。通常は15分以上の間隔で OS が実行します。画面ロックを設定すると休止します。",style=MaterialTheme.typography.bodySmall)
    if(enabled && m.lockEnabled) Text("画面ロック設定中は休止しています。")
    if(enabled && !m.lockEnabled){
        TextButton(enabled=!checking,onClick={
            checking=true
            scope.launch {
                try {
                    val ok=BackgroundWork.perform(m.getApplication<Application>(),manual=true)
                    if(m.profile==target && !m.locked){
                        history=BackgroundWork.history(context,target)
                        status=if(ok)"定時タスクと実行時刻を迎えた処理を確認しました" else "未完了の処理があります。実行状況と設定を確認してください。"
                        m.refresh()
                    }
                }finally {checking=false}
            }
        }) {Text(if(checking)"確認中…" else "今すぐ確認")}
        Text("今すぐ確認では、有効な処理のうち実行時刻を迎えたものを実行します。",style=MaterialTheme.typography.bodySmall)
        TextButton(onClick={
            if(BackgroundWork.active)BackgroundWork.stop(context)
            else runCatching {context.startForegroundService(Intent(context,ActiveWork::class.java))}.onFailure {status="常駐処理を開始できませんでした"}
        }){Text(if(BackgroundWork.active)"常駐を停止して定期実行に戻る" else "通知を表示して常駐する")}
    }
    history.forEach { Text(it,style=MaterialTheme.typography.bodySmall) }
    val at=prefs.getLong("backgroundDate.$target",0)
    if(at>0)Text((if(prefs.getBoolean("backgroundOK.$target",false))"前回の実行　" else "一部の処理に失敗　")+DateFormat.getDateTimeInstance().format(Date(at)))
    if(status.isNotEmpty())Text(status)
}
