package app.malakt.mobile

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.media.RingtoneManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import java.io.File
import org.json.JSONObject

class Alerts : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.data?.lastPathSegment ?: return
        val title = intent.getStringExtra("title") ?: return
        val manager = context.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) return
        Words.load(context.getSharedPreferences("profiles", 0))
        val clock = ".clock-" in id
        val channel = if (clock) "clock-end" else "due"
        val made = NotificationChannel(channel, if (clock) tr("タイマー") else tr("タスクの期限"), NotificationManager.IMPORTANCE_DEFAULT)
        if (clock) {
            made.setSound(null, null)
            manager.deleteNotificationChannel("clock")
        }
        manager.createNotificationChannel(made)
        val open = PendingIntent.getActivity(context, 0, Intent(context, Main::class.java), PendingIntent.FLAG_IMMUTABLE)
        val notice = Notification.Builder(context, channel).setContentTitle(title).setSmallIcon(R.drawable.icon).setContentIntent(open)
            .setAutoCancel(true).setVisibility(Notification.VISIBILITY_PRIVATE).build()
        manager.notify(id, 0, notice)
        val sound = intent.getStringExtra("sound").orEmpty()
        val heard = manager.getNotificationChannel(channel).importance >= NotificationManager.IMPORTANCE_DEFAULT
        if (clock && Chime.first(intent.getStringExtra("chime").orEmpty()) && heard && sound.isNotEmpty()) ring(context, sound)
    }

    private fun ring(context: Context, sound: String) {
        val told = goAsync()
        val player = MediaPlayer()
        var over = false
        val end = {
            if (!over) {
                over = true
                player.release()
                told.finish()
            }
        }
        try {
            player.setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION).build())
            val from = if (sound == USUAL) RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION) else Uri.fromFile(File(sound))
            player.setDataSource(context, from)
            player.setOnCompletionListener { end() }
            player.prepare()
            player.start()
            Handler(Looper.getMainLooper()).postDelayed({ end() }, 9_000)
        } catch (_: Exception) { end() }
    }

    companion object {
        const val USUAL = "usual"

        fun tell(context: Context, profile: String, rows: List<JSONObject>) {
            val manager = context.getSystemService(NotificationManager::class.java)
            if (rows.isEmpty() || !manager.areNotificationsEnabled()) return
            manager.createNotificationChannel(NotificationChannel("news", tr("新しい通知"), NotificationManager.IMPORTANCE_DEFAULT))
            for (row in rows) {
                val place = Uri.Builder().scheme("malakt").authority("notice").appendPath(profile).appendPath(row.text("id")).build()
                val front = Intent(context, Main::class.java).setData(place)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                val open = PendingIntent.getActivity(context, 0, front, PendingIntent.FLAG_IMMUTABLE)
                val notice = Notification.Builder(context, "news").setContentTitle(row.text("title")).setContentText(row.text("body"))
                    .setSmallIcon(R.drawable.icon).setContentIntent(open).setAutoCancel(true).setOnlyAlertOnce(true)
                    .setVisibility(Notification.VISIBILITY_PRIVATE).build()
                manager.notify("$profile.${row.text("id")}", 0, notice)
            }
        }

        fun told(intent: Intent?): Pair<String, String>? {
            val at = intent?.data?.takeIf { it.scheme == "malakt" && it.authority == "notice" }?.pathSegments ?: return null
            return if (at.size == 2) at[0] to at[1] else null
        }

        fun sounds(context: Context, profile: String) = File(context.filesDir, "alerts/$profile")

        private fun intent(context: Context, id: String) =
            Intent(context, Alerts::class.java).setData(Uri.Builder().scheme("malakt").authority("alert").appendPath(id).build())

        fun apply(context: Context, profile: String, rows: List<JSONObject>) {
            val prefs = context.getSharedPreferences("alerts", 0)
            val alarms = context.getSystemService(AlarmManager::class.java)
            val ids = mutableSetOf<String>()
            val times = JSONObject()
            val rings = JSONObject()
            for (row in rows) {
                val id = "$profile.${row.text("id")}"
                val at = row.getLong("at")
                val told = intent(context, id).putExtra("title", row.text("title")).putExtra("sound", row.text("sound")).putExtra("chime", row.text("chime"))
                val action = PendingIntent.getBroadcast(context, 0, told, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
                alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000L, action)
                ids.add(id)
                times.put(row.text("id"), at)
                rings.put(row.text("id"), json("sound" to row.text("sound"), "chime" to row.text("chime")))
            }
            for (id in prefs.getStringSet(profile, emptySet()).orEmpty() - ids) {
                PendingIntent.getBroadcast(context, 0, intent(context, id), PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE)?.let(alarms::cancel)
            }
            prefs.edit().putStringSet(profile, ids).putString("times.$profile", times.toString()).putString("rings.$profile", rings.toString()).apply()
            val used = rows.map { it.text("sound") }.toSet()
            sounds(context, profile).listFiles().orEmpty().filter { it.path !in used }.forEach(File::delete)
        }
    }
}

class RestartAlarms : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED) return
        val settings = context.getSharedPreferences("profiles", 0)
        Words.load(settings)
        val alerts = context.getSharedPreferences("alerts", 0)
        val now = System.currentTimeMillis() / 1000
        for (key in settings.all.keys.filter { it.startsWith("alerts.") && settings.getBoolean(it, false) }) {
            val profile = key.removePrefix("alerts.")
            val times = JSONObject(alerts.getString("times.$profile", "{}")!!)
            val rings = JSONObject(alerts.getString("rings.$profile", "{}")!!)
            val rows = times.keys().asSequence().filter { times.getLong(it) > now }.map { json("id" to it, "at" to times.getLong(it), "title" to if (it.startsWith("clock-")) tr("タイマーが終わりました") else tr("タスクの期限"), "sound" to rings.obj(it).text("sound"), "chime" to rings.obj(it).text("chime")) }
            Alerts.apply(context, profile, rows.toList())
        }
    }
}
