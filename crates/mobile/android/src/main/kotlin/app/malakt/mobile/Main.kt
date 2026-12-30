package app.malakt.mobile

import android.Manifest
import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.drawable.ColorDrawable
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.View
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

class Main : ComponentActivity() {
    companion object {
        init {
            System.loadLibrary("malakt_mobile")
            Words.load()
        }
        var offersAi = true
        var usesLan: (Context) -> Boolean = { Build.VERSION.SDK_INT < 37 || it.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED }
        @JvmStatic external fun stopHttp()
        @JvmStatic external fun holdHttp(on: Boolean)
        @JvmStatic external fun call(path: String, input: String): String
    }

    val client by viewModels<Mobile>()
    private var pulse: Job? = null
    private val verify = registerForActivityResult(StartActivityForResult()) { client.verified(it.resultCode == RESULT_OK) }

    fun authenticate(enable: Boolean?) = prove("") { client.authentication = client.profile to enable }

    fun confirm(what: String, then: () -> Unit) = prove(what) { client.proven = then }

    var owner: (String) -> Boolean = ::prompt

    private fun prove(what: String, ready: () -> Unit) {
        if (owner(what)) ready()
    }

    private fun prompt(what: String): Boolean {
        val manager = getSystemService(KeyguardManager::class.java)
        val request = manager.createConfirmDeviceCredentialIntent("Malakt Mahoz", what)
        if (request == null || !manager.isDeviceSecure) {
            client.fail(tr("端末に画面ロックが設定されていません"), aloud = true)
            return false
        }
        verify.launch(request)
        return true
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
        enableEdgeToEdge()
        setContent {
            val protect = client.sensitive
            val dark = Look.dark
            SideEffect {
                val flag = WindowManager.LayoutParams.FLAG_SECURE
                if (protect) window.addFlags(flag) else window.clearFlags(flag)
                val clear = android.graphics.Color.TRANSPARENT
                val bar = if (dark) SystemBarStyle.dark(clear) else SystemBarStyle.light(clear, clear)
                enableEdgeToEdge(bar, bar)
            }
            App(client)
        }
        reachEdges()
        if (savedInstanceState == null) {
            ring(intent)
            if (offersAi) {
                if (client.untouched) client.offerLook()
                client.offerAi()
                client.tutorialOffered = true
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        ring(intent)
    }

    private fun ring(intent: Intent?) {
        Alerts.told(intent)?.let { (profile, id) -> client.opens(profile, id) }
    }

    override fun onConfigurationChanged(now: Configuration) {
        super.onConfigurationChanged(now)
        setTheme(R.style.Malakt)
        window.setBackgroundDrawable(ColorDrawable(getColor(R.color.paper)))
    }

    private fun reachEdges() {
        (findViewById<View>(android.R.id.content).parent as? View)?.fitsSystemWindows = false
    }

    override fun onResume() {
        super.onResume()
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
        client.remember()
        super.onPause()
    }

    override fun onStop() {
        if (!isChangingConfigurations) client.background()
        super.onStop()
    }
}
