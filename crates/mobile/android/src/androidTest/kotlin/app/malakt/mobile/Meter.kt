package app.malakt.mobile

import android.os.SystemClock
import android.util.Printer

class Meter : Printer {
    var worst = 0L
        private set
    var stops = 0
        private set
    @Volatile private var since = 0L
    private var told = 0L

    fun isNewlyStuck(): Boolean {
        val from = since
        if (from == 0L || from == told || SystemClock.uptimeMillis() - from < 1000) return false
        told = from
        return true
    }

    override fun println(line: String) {
        val now = SystemClock.uptimeMillis()
        if (line.startsWith(">")) since = now
        else if (since > 0) {
            val time = now - since
            if (time >= 50) stops += 1
            worst = maxOf(worst, time)
            since = 0
        }
    }
}
