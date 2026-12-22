package app.malakt.mobile

import android.app.Application
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.IBinder
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

private const val PERIOD = 15 * 60_000L
private const val PULSE = 30_000L

fun clockText(at: Long): String {
    val day = SimpleDateFormat("yyyyMMdd", Locale.JAPAN)
    val today = day.format(Date(at)) == day.format(Date())
    return SimpleDateFormat(if (today) "H:mm" else "M/d H:mm", Locale.JAPAN).format(Date(at))
}

class Ran(val name: String, val ok: Boolean, val at: Long) {
    val time get() = clockText(at)
}

object BackgroundWork {
    const val id = 19743
    var active by mutableStateOf(false)
    var visible = false
    private var running = false
    private var turns by mutableIntStateOf(0)
    private val processing = mutableSetOf<String>()
    private val labels = linkedMapOf(
        "tick" to "定時・繰り返し", "daily" to "毎日の声かけ", "routine" to "ルーティン", "watch" to "GitHub の通知", "release" to "更新の確認",
        "alerts" to "期限通知", "settings" to "設定の読み込み",
    )

    private fun prefs(context: Context) = context.getSharedPreferences("profiles", 0)

    fun begin(target: String) = processing.add(target)

    fun finish(target: String) {
        processing.remove(target)
    }

    fun record(context: Context, target: String, job: String, ok: Boolean, why: String = "") {
        prefs(context).edit().putLong("checked.$target.$job", System.currentTimeMillis()).putBoolean("ok.$target.$job", ok)
            .apply { if (ok || why.isBlank()) remove("why.$target.$job") else putString("why.$target.$job", why) }.apply()
        turns++
    }

    fun fault(context: Context, target: String, job: String): String {
        turns
        return prefs(context).getString("why.$target.$job", "")!!
    }

    fun dismiss(context: Context, target: String, job: String) {
        prefs(context).edit().remove("why.$target.$job").apply()
        turns++
    }

    fun history(context: Context, target: String): List<Ran> {
        val prefs = prefs(context)
        return labels.mapNotNull { (job, name) ->
            val at = prefs.getLong("checked.$target.$job", 0)
            if (at == 0L) null else Ran(name, prefs.getBoolean("ok.$target.$job", false), at)
        }
    }

    fun allowed(context: Context, target: String): Boolean {
        val prefs = prefs(context)
        return prefs.getString("current", "data") == target && prefs.getBoolean("background.$target", false) &&
            !prefs.getBoolean("lock.$target", false) && !context.getSystemService(KeyguardManager::class.java).isDeviceLocked
    }

    fun schedule(context: Context): Boolean {
        val prefs = prefs(context)
        val target = prefs.getString("current", "data")!!
        val scheduler = context.getSystemService(JobScheduler::class.java)
        if (!prefs.getBoolean("background.$target", false) || prefs.getBoolean("lock.$target", false)) {
            scheduler.cancel(id)
            stop(context)
            return true
        }
        if (scheduler.getPendingJob(id) != null) return true
        val job = JobInfo.Builder(id, ComponentName(context, PeriodicWork::class.java)).setPeriodic(PERIOD).setPersisted(true).build()
        return scheduler.schedule(job) == JobScheduler.RESULT_SUCCESS
    }

    fun stop(context: Context) {
        context.stopService(Intent(context, ActiveWork::class.java))
    }

    suspend fun perform(app: Application, manual: Boolean = false): Boolean {
        val target = prefs(app).getString("current", "data")!!
        if (running || target in processing || !allowed(app, target)) return false
        val finished = { ok: Boolean ->
            prefs(app).edit().putLong("backgroundDate.$target", System.currentTimeMillis()).putBoolean("backgroundOK.$target", ok).apply()
        }
        var step = "settings"
        running = true
        return try {
            val m = Mobile(app, true)
            m.loadJobs()
            if (!allowed(app, target)) return false
            record(app, target, step, true)
            val ok = m.pulse(manual)
            currentCoroutineContext().ensureActive()
            if (!allowed(app, target)) return false
            if (m.hasAlerts) {
                step = "alerts"
                m.updateAlarms(true)
                record(app, target, step, true)
            }
            if (!allowed(app, target)) return false
            finished(ok)
            ok
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Exception) {
            if (allowed(app, target)) {
                record(app, target, step, false)
                finished(false)
            }
            false
        } finally { running = false }
    }
}

class PeriodicWork : JobService() {
    private var job: Job? = null

    override fun onStartJob(params: JobParameters): Boolean {
        if (BackgroundWork.visible || BackgroundWork.active) return false
        job = CoroutineScope(Dispatchers.Main).launch {
            BackgroundWork.perform(application)
            if (isActive) jobFinished(params, false)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        job?.cancel()
        return false
    }
}

class ActiveWork : Service() {
    private var job: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == "stop") {
            stopSelf()
            return START_NOT_STICKY
        }
        startForeground(BackgroundWork.id, notice())
        BackgroundWork.active = true
        job?.cancel()
        job = CoroutineScope(Dispatchers.Main).launch {
            while (isActive) {
                if (!BackgroundWork.visible) BackgroundWork.perform(application)
                delay(PULSE)
            }
        }
        return START_NOT_STICKY
    }

    private fun notice(): Notification {
        val channel = "maintenance"
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(channel, "常駐", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, Main::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, ActiveWork::class.java).setAction("stop"), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, channel).setContentTitle("常駐中").setSmallIcon(R.drawable.icon).setOngoing(true).setContentIntent(open)
            .addAction(Notification.Action.Builder(null, "停止", stop).build()).build()
    }

    override fun onDestroy() {
        job?.cancel()
        BackgroundWork.active = false
        super.onDestroy()
    }
}
