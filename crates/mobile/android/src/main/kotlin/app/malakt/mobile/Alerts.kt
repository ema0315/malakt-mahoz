package app.malakt.mobile

import android.Manifest
import android.app.*
import android.content.*
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import org.json.JSONObject

class Alerts : BroadcastReceiver() {
    override fun onReceive(context:Context,intent:Intent) {
        val id=intent.data?.lastPathSegment ?: return
        val title=intent.getStringExtra("title") ?: return
        val manager=context.getSystemService(NotificationManager::class.java)
        if(!manager.areNotificationsEnabled()) return
        val channel="due"
        manager.createNotificationChannel(NotificationChannel(channel,"タスクの期限",NotificationManager.IMPORTANCE_DEFAULT))
        val launch=PendingIntent.getActivity(context,0,Intent(context,Main::class.java),PendingIntent.FLAG_IMMUTABLE)
        val notification=Notification.Builder(context,channel).setContentTitle(title).setSmallIcon(R.drawable.icon)
            .setContentIntent(launch).setAutoCancel(true).setVisibility(Notification.VISIBILITY_PRIVATE).build()
        manager.notify(id,0,notification)
    }

    companion object {
        fun apply(context:Context,profile:String,rows:List<JSONObject>) {
            val prefs=context.getSharedPreferences("alerts",0)
            val alarms=context.getSystemService(AlarmManager::class.java)
            val ids=mutableSetOf<String>()
            fun intent(id:String)=Intent(context,Alerts::class.java).setData(Uri.Builder().scheme("malakt").authority("alert").appendPath(id).build())
            for(row in rows) {
                val id=profile+"."+row.text("id")
                val action=PendingIntent.getBroadcast(context,0,intent(id).putExtra("title",row.text("title")),PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
                alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP,row.getLong("at")*1000L,action)
                ids.add(id)
            }
            for(id in prefs.getStringSet(profile,emptySet()).orEmpty()-ids) {
                PendingIntent.getBroadcast(context,0,intent(id),PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE)?.let {alarms.cancel(it)}
            }
            val times=JSONObject()
            rows.forEach { row->times.put(row.text("id"),row.getLong("at")) }
            prefs.edit().putStringSet(profile,ids).putString("times.$profile",times.toString()).apply()
        }
    }
}

@Composable
fun AlertButton(m:Mobile,changed:Boolean) {
    val context=LocalContext.current
    val request=rememberLauncherForActivityResult(RequestPermission()) { if(it) m.schedule(true) else m.error="通知の許可が必要です" }
    val active=m.hasAlerts
    Text(if(active)"期限の通知を予約中です。時刻は端末の省電力設定によって前後します。" else "通知を有効にすると、保存した期限に合わせて予約を更新します。")
    OutlinedButton(onClick={
        when {
            active -> m.schedule(false)
            changed -> m.error="変更を保存してから予約してください"
            Build.VERSION.SDK_INT>=33 && context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)!=PackageManager.PERMISSION_GRANTED -> request.launch(Manifest.permission.POST_NOTIFICATIONS)
            else -> m.schedule(true)
        }
    }) {Text(if(active)"期限の通知を停止" else "期限の通知を予約")}
}

class RestartAlarms:BroadcastReceiver(){
    override fun onReceive(context:Context,intent:Intent){
        if(intent.action!=Intent.ACTION_BOOT_COMPLETED)return
        val settings=context.getSharedPreferences("profiles",0)
        val alerts=context.getSharedPreferences("alerts",0)
        val now=System.currentTimeMillis()/1000
        for(key in settings.all.keys.filter{it.startsWith("restart.") && settings.getBoolean(it,false)}){
            val id=key.removePrefix("restart.")
            if(!settings.getBoolean("alerts.$id",false))continue
            val times=JSONObject(alerts.getString("times.$id","{}").orEmpty())
            val rows=times.keys().asSequence().filter{times.getLong(it)>now}.map{
                JSONObject().put("id",it).put("at",times.getLong(it)).put("title","タスクの期限")
            }.toList()
            Alerts.apply(context,id,rows)
        }
    }
}

@Composable
fun StartupSettings(m:Mobile){
    val prefs=LocalContext.current.getSharedPreferences("profiles",0)
    val id=m.profile
    var enabled by remember {mutableStateOf(prefs.getBoolean("resume.$id",false))}
    var restart by remember {mutableStateOf(prefs.getBoolean("restart.$id",false))}
    androidx.compose.foundation.layout.Column {
        BackgroundSettings(m)
        Text("再起動時に期限通知の予約を復元")
        Switch(restart,{restart=it;prefs.edit().putBoolean("restart.$id",it).apply()})
        Text("端末の再起動時、予約していた期限通知をアプリ名と「タスクの期限」で復元します。アプリを開くと通常の通知設定に戻ります。")
        Text("起動時に前回の画面に戻る")
        Switch(enabled,{
            enabled=it
            val edit=prefs.edit().putBoolean("resume.$id",it)
            if(!it)edit.remove("lastTab.$id").remove("lastPage.$id").remove("windows.$id")
            edit.apply()
            if(it)m.saveWindows()
        })
        Text("ウィンドウの名前、順序、検索語、絞り込みと移動履歴を端末内に保存し、復元します。")
    }
}
