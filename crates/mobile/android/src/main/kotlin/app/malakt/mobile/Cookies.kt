package app.malakt.mobile

import android.net.Uri
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import androidx.webkit.CookieManagerCompat
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.time.Instant
import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.util.concurrent.ConcurrentHashMap
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.yield
import org.json.JSONArray
import org.json.JSONObject

data class Kept(
    val name: String,
    val value: String,
    val domain: String,
    val path: String,
    val expires: Long? = null,
    val secure: Boolean = false,
    val http: Boolean = false,
    val same: String = "",
) {
    val key get() = Triple(domain, path, name)
    val url get() = "https://${domain.removePrefix(".")}$path"

    fun row() = json("name" to name, "value" to value, "domain" to domain, "path" to path, "expires" to (expires ?: JSONObject.NULL), "secure" to secure, "http" to http, "same" to same)

    fun line(): String {
        val parts = mutableListOf(if (name.isEmpty()) value else "$name=$value", "Path=$path")
        if (domain.startsWith(".")) parts += "Domain=$domain"
        expires?.let { parts += "Expires=" + DateTimeFormatter.RFC_1123_DATE_TIME.format(Instant.ofEpochSecond(it).atZone(ZoneOffset.UTC)) }
        if (secure) parts += "Secure"
        if (http) parts += "HttpOnly"
        if (same == "lax" || same == "strict" || same == "none" && secure) parts += "SameSite=$same"
        return parts.joinToString("; ")
    }

    fun gone() = copy(value = "", expires = 0).line()

    companion object {
        fun read(row: JSONObject) = Kept(
            row.text("name"), row.text("value"), row.text("domain"), row.text("path"),
            if (row.isNull("expires")) null else row.getLong("expires"),
            row.optBoolean("secure"), row.optBoolean("http"), row.text("same"),
        )

        fun parse(line: String): Kept? {
            val parts = line.split("; ")
            val pair = parts.first()
            val cut = pair.indexOf('=')
            var kept = Kept(if (cut < 0) "" else pair.take(cut), pair.substring(cut + 1), "", "")
            for (part in parts.drop(1)) {
                val key = part.substringBefore('=')
                val value = part.substringAfter('=', "")
                kept = when (key) {
                    "domain" -> kept.copy(domain = value)
                    "path" -> kept.copy(path = value)
                    "expires" -> kept.copy(expires = ZonedDateTime.parse(value, DateTimeFormatter.RFC_1123_DATE_TIME).toEpochSecond())
                    "secure" -> kept.copy(secure = true)
                    "httponly" -> kept.copy(http = true)
                    "samesite" -> kept.copy(same = value)
                    else -> kept
                }
            }
            return kept.takeIf { it.domain.isNotEmpty() }
        }
    }
}

object Cookies {
    private var app: Mobile? = null
    val current get() = app?.profile ?: "data"
    private val launch = (1..Int.MAX_VALUE).random()
    private val seen = ConcurrentHashMap<String, MutableSet<String>>()
    private val one = Mutex()
    private var waiting: Job? = null

    private val profiles get() = WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)

    fun separate(profile: String) = mirrors(profile) && profiles

    fun attach(web: WebView, profile: String) {
        if (separate(profile)) WebViewCompat.setProfile(web, profile)
    }

    fun jar(profile: String): CookieManager =
        if (separate(profile)) ProfileStore.getInstance().getOrCreateProfile(profile).cookieManager else CookieManager.getInstance()

    fun erase(profile: String) {
        val storage = if (separate(profile)) ProfileStore.getInstance().getOrCreateProfile(profile).webStorage else WebStorage.getInstance()
        storage.deleteAllData()
        jar(profile).apply { removeAllCookies { flush() } }
    }

    fun saw(profile: String, url: Uri) {
        val host = url.host
        if (!mirrors(profile) || url.scheme != "https" || host.isNullOrEmpty()) return
        seen.getOrPut(profile) { ConcurrentHashMap.newKeySet() }.add("https://$host${url.encodedPath.orEmpty().ifEmpty { "/" }}")
    }

    fun bind(m: Mobile?) {
        app = m
    }

    fun first(load: () -> Unit) {
        val m = app
        if (m == null || !m.mirrored) load()
        else m.run { try { sync(m) } finally { load() } }
    }

    private fun keep(m: Mobile, profile: String): MutableSet<String> {
        val key = "cookies.seen.$profile"
        val visited = seen.getOrPut(profile) { ConcurrentHashMap.newKeySet() }
        visited.addAll(m.prefs.getStringSet(key, emptySet()).orEmpty())
        m.prefs.edit().putStringSet(key, HashSet(visited)).apply()
        return visited
    }

    fun soon() {
        val m = app ?: return
        if (!m.mirrored) return
        keep(m, m.profile)
        waiting?.cancel()
        waiting = m.scope.launch {
            delay(1000)
            m.scope.launch { sync(m) }
        }
    }

    suspend fun sync(m: Mobile) = one.withLock {
        try { swap(m) }
        catch (cancelled: CancellationException) { throw cancelled }
        catch (_: Away) {}
        catch (failure: Exception) { m.fail(failure, tr("操作できませんでした")) }
    }

    private suspend fun swap(m: Mobile) {
        val target = m.profile
        fun ready() = m.profile == target && m.mirrored && m.writes && !m.locked && m.far.optBoolean("open")
        if (!ready() || !separate(target) || !WebViewFeature.isFeatureSupported(WebViewFeature.GET_COOKIE_INFO)) return
        val jar = jar(target)
        val visited = keep(m, target)
        val asked = HashSet(visited)
        val places = m.send(far("cookie_places"), target).rows("places").map { Kept("", "", it.text("domain"), it.text("path")).url }
        if (!ready()) return
        val urls = asked + places
        val here = read(jar, urls)
        val said = m.send(far("cookies", "cookies" to JSONArray(here.values.map { it.row() }), "run" to launch), target)
        if (!ready()) return
        val gone = said.rows("delete").map(Kept::read)
        val given = said.rows("set").map(Kept::read)
        val current = read(jar, (gone + given).map { it.url })
        fun untouched(cookie: Kept) = current[cookie.key] == here[cookie.key]
        for (cookie in gone.filter(::untouched)) put(jar, cookie.url, cookie.gone())
        val set = given.filter(::untouched)
        for (cookie in set) put(jar, cookie.url, cookie.line())
        jar.flush()
        val now = read(jar, set.map { it.url })
        val lost = set.filter { now[it.key]?.value != it.value }.map { it.key }.toSet()
        val base = said.obj("base")
        val marks = base.rows("marks").filterNot { Triple(it.text("domain"), it.text("path"), it.text("name")) in lost }
        if (!ready()) return
        val applied = JSONArray(set.mapNotNull { now[it.key]?.row() })
        m.send(far("cookies_kept", "base" to base.with("marks" to JSONArray(marks)), "applied" to applied), target)
        visited.removeAll(asked)
        m.prefs.edit().putStringSet("cookies.seen.$target", HashSet(visited)).apply()
    }

    private suspend fun read(jar: CookieManager, urls: Collection<String>): Map<Triple<String, String, String>, Kept> {
        val found = LinkedHashMap<Triple<String, String, String>, Kept>()
        for ((at, url) in urls.withIndex()) {
            for (line in CookieManagerCompat.getCookieInfo(jar, url)) Kept.parse(line)?.let { found[it.key] = it }
            if (at % 50 == 49) yield()
        }
        return found
    }

    private suspend fun put(jar: CookieManager, url: String, line: String) = suspendCancellableCoroutine { next ->
        jar.setCookie(url, line) { next.resume(Unit) }
    }
}
