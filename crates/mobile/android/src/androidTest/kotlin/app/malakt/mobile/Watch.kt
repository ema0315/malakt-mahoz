package app.malakt.mobile

import android.app.Instrumentation
import android.os.Bundle
import android.os.Looper
import android.os.Process
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.rules.TestRule
import org.junit.runner.Description
import org.junit.runners.model.Statement

private const val LIMIT = 120L

object Watch : TestRule {
    private val runner = InstrumentationRegistry.getInstrumentation()
    private val begun = File(runner.targetContext.filesDir, "tests-begun")
    private val earlier = if (InstrumentationRegistry.getArguments().getString("resume") == "true" && begun.exists()) begun.readLines().toSet() else emptySet()
    private val guard = Executors.newSingleThreadScheduledExecutor { Thread(it, "watch").apply { isDaemon = true } }

    init {
        if (earlier.isEmpty()) begun.delete()
    }

    override fun apply(base: Statement, described: Description) = object : Statement() {
        override fun evaluate() {
            val test = "${described.className}#${described.methodName}"
            if (test in earlier) return
            begun.appendText("$test\n")
            val tester = Thread.currentThread()
            val end = guard.schedule({ stop(described.methodName, tester) }, LIMIT, TimeUnit.SECONDS)
            try { base.evaluate() } finally { end.cancel(false) }
        }
    }

    fun <T> tellingWhereItIsStuck(meter: Meter, work: () -> T): T {
        val look = guard.scheduleWithFixedDelay({ if (meter.isNewlyStuck()) tell(stack(Looper.getMainLooper().thread)) }, 250, 250, TimeUnit.MILLISECONDS)
        try { return work() } finally { look.cancel(false) }
    }

    private fun stop(name: String, tester: Thread) {
        try {
            tell("\nStuck $LIMIT $name\n")
            repeat(3) {
                tell(stack(Looper.getMainLooper().thread))
                Thread.sleep(500)
            }
            tell(stack(tester))
            val others = Thread.getAllStackTraces().filter { (_, lines) -> lines.any { it.className.startsWith("app.malakt.") } }.keys
            for (thread in others - setOf(Looper.getMainLooper().thread, tester, Thread.currentThread())) tell(stack(thread))
            Thread.sleep(1_000)
        } finally {
            Process.killProcess(Process.myPid())
        }
    }

    private fun stack(thread: Thread) = thread.stackTrace.joinToString("", "\n${thread.name} ${thread.state}\n") { "    at $it\n" }

    private fun tell(text: String) = runner.sendStatus(0, Bundle().apply { putString(Instrumentation.REPORT_KEY_STREAMRESULT, text) })
}
