package app.malakt.mobile

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import org.json.JSONObject

class Alerts : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.data?.lastPathSegment ?: return
        val title = intent.getStringExtra("title") ?: return
        val manager = context.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) return
        val clock = ".clock-" in id
        val channel = if (clock) "clock" else "due"
        manager.createNotificationChannel(NotificationChannel(channel, if (clock) "タイマー" else "タスクの期限", NotificationManager.IMPORTANCE_DEFAULT))
        val open = PendingIntent.getActivity(context, 0, Intent(context, Main::class.java), PendingIntent.FLAG_IMMUTABLE)
        val notice = Notification.Builder(context, channel).setContentTitle(title).setSmallIcon(R.drawable.icon).setContentIntent(open)
            .setAutoCancel(true).setVisibility(Notification.VISIBILITY_PRIVATE).build()
        manager.notify(id, 0, notice)
    }

    companion object {
        private fun intent(context: Context, id: String) =
            Intent(context, Alerts::class.java).setData(Uri.Builder().scheme("malakt").authority("alert").appendPath(id).build())

        fun apply(context: Context, profile: String, rows: List<JSONObject>) {
            val prefs = context.getSharedPreferences("alerts", 0)
            val alarms = context.getSystemService(AlarmManager::class.java)
            val ids = mutableSetOf<String>()
            val times = JSONObject()
            for (row in rows) {
                val id = "$profile.${row.text("id")}"
                val at = row.getLong("at")
                val told = intent(context, id).putExtra("title", row.text("title"))
                val action = PendingIntent.getBroadcast(context, 0, told, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
                alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000L, action)
                ids.add(id)
                times.put(row.text("id"), at)
            }
            for (id in prefs.getStringSet(profile, emptySet()).orEmpty() - ids) {
                PendingIntent.getBroadcast(context, 0, intent(context, id), PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE)?.let(alarms::cancel)
            }
            prefs.edit().putStringSet(profile, ids).putString("times.$profile", times.toString()).apply()
        }
    }
}

class RestartAlarms : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED) return
        val settings = context.getSharedPreferences("profiles", 0)
        val alerts = context.getSharedPreferences("alerts", 0)
        val now = System.currentTimeMillis() / 1000
        for (key in settings.all.keys.filter { it.startsWith("alerts.") && settings.getBoolean(it, false) }) {
            val profile = key.removePrefix("alerts.")
            val times = JSONObject(alerts.getString("times.$profile", "{}")!!)
            val rows = times.keys().asSequence().filter { times.getLong(it) > now }.map { json("id" to it, "at" to times.getLong(it), "title" to if (it.startsWith("clock-")) "タイマーが終わりました" else "タスクの期限") }
            Alerts.apply(context, profile, rows.toList())
        }
    }
}
