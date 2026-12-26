package app.malakt.mobile

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import java.net.InetAddress

fun onLan(url: String): Boolean {
    val host = Uri.parse(url).host?.trim('[', ']')?.lowercase().orEmpty()
    if (host.isEmpty() || host == "localhost") return false
    if (':' in host) return Regex("f[cd].*|fe[89ab].*").matches(host)
    val parts = host.split('.').map { it.toIntOrNull() }
    if (parts.size != 4 || null in parts) return '.' !in host || host.endsWith(".local") || host.endsWith(".ts.net")
    val (first, second) = parts.map { it ?: 0 }
    return when (first) {
        10 -> true
        100 -> second in 64..127
        169 -> second == 254
        172 -> second in 16..31
        192 -> second == 168
        else -> false
    }
}

fun reachesLan(url: String, look: (String) -> List<String> = ::addresses): Boolean {
    if (onLan(url)) return true
    val host = Uri.parse(url).host?.takeIf { '.' in it }?.takeIf { url.startsWith("http") } ?: return false
    return look(host).any { onLan(if (':' in it) "http://[$it]" else "http://$it") }
}

private fun addresses(host: String): List<String> =
    runCatching { InetAddress.getAllByName(host).mapNotNull { it.hostAddress?.substringBefore('%') } }.getOrDefault(emptyList())

fun Context.mayUseLan() = checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

suspend fun Context.needsLan(urls: List<String>) = !mayUseLan() && offMain { urls.any { reachesLan(it) } }

@Composable
fun AskWhenOnLan(m: Mobile) {
    val lan = rememberLan()
    val context = LocalContext.current
    val saved = m.connections.endpoints
    LaunchedEffect(saved) {
        if (m.connections.paired && !context.mayUseLan() || context.needsLan(saved)) lan {}
    }
}

@Composable
fun rememberLan(): (() -> Unit) -> Unit {
    val context = LocalContext.current
    var next by remember { mutableStateOf<(() -> Unit)?>(null) }
    val ask = rememberLauncherForActivityResult(RequestPermission()) {
        next?.invoke()
        next = null
    }
    return { work ->
        if (context.mayUseLan()) work()
        else {
            next = work
            ask.launch(Manifest.permission.ACCESS_LOCAL_NETWORK)
        }
    }
}
