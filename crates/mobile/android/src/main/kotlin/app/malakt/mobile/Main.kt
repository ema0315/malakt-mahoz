package app.malakt.mobile

import android.app.KeyguardManager
import android.os.Bundle
import android.view.KeyEvent
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.activity.viewModels
import androidx.compose.runtime.SideEffect
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

private data class Dress(val secret: Boolean, val dark: Boolean)

class Main : ComponentActivity() {
    companion object {
        init { System.loadLibrary("malakt_mobile") }
        @JvmStatic external fun stopHttp()
        @JvmStatic external fun holdHttp(on: Boolean)
        @JvmStatic external fun call(path: String, input: String): String
    }

    val client by viewModels<Mobile>()
    private var pulse: Job? = null
    private var worn: Dress? = null
    private val verify = registerForActivityResult(StartActivityForResult()) { client.verified(it.resultCode == RESULT_OK) }

    fun authenticate(enable: Boolean?) = prove("") { client.authentication = client.profile to enable }

    fun confirm(what: String, then: () -> Unit) = prove(what) { client.proven = then }

    private fun prove(what: String, ready: () -> Unit) {
        val manager = getSystemService(KeyguardManager::class.java)
        val request = manager.createConfirmDeviceCredentialIntent("Malakt Mahoz", what)
        if (request == null || !manager.isDeviceSecure) {
            client.fail("端末に画面ロックが設定されていません")
            return
        }
        ready()
        verify.launch(request)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (!client.locked && client.layers.stack.isEmpty()) {
            if (event.isAltPressed && keyCode == KeyEvent.KEYCODE_DPAD_LEFT) return client.window.move(true)
            if (event.isAltPressed && keyCode == KeyEvent.KEYCODE_DPAD_RIGHT) return client.window.move(false)
            if (event.isCtrlPressed && client.shortcut(event.getUnicodeChar(0).toChar().lowercase())) return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        client.resetTimer()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        wear(dress())
        setContent {
            val next = dress()
            SideEffect { wear(next) }
            App(client)
        }
    }

    private fun dress() = Dress(client.lockEnabled || client.locked || client.sensitive, Look.dark)

    private fun wear(next: Dress) {
        if (next == worn) return
        worn = next
        val flag = WindowManager.LayoutParams.FLAG_SECURE
        if (next.secret) window.addFlags(flag) else window.clearFlags(flag)
        val clear = android.graphics.Color.TRANSPARENT
        val bar = if (next.dark) SystemBarStyle.dark(clear) else SystemBarStyle.light(clear, clear)
        enableEdgeToEdge(bar, bar)
    }

    override fun onResume() {
        super.onResume()
        BackgroundWork.visible = true
        client.resumed()
        pulse?.cancel()
        pulse = CoroutineScope(Dispatchers.Main).launch {
            while (isActive) {
                delay(30_000)
                client.pulse()
                client.renew()
            }
        }
    }

    override fun onPause() {
        pulse?.cancel()
        BackgroundWork.visible = false
        super.onPause()
    }

    override fun onStop() {
        if (!isChangingConfigurations) client.background()
        super.onStop()
    }
}
