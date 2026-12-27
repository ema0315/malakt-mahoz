package app.malakt.mobile

import android.webkit.CookieManager
import androidx.test.platform.app.InstrumentationRegistry
import androidx.webkit.CookieManagerCompat
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Test

class CookiesTest {
    @Test
    fun a_synced_cookie_is_read_back_with_the_same_attributes() {
        val expires = System.currentTimeMillis() / 1000 + 86_400
        val shared = Kept("q7xk", "k3f9", ".q7xk2mvp.example", "/", expires, secure = true, http = true, same = "lax")
        val own = Kept("z8m2", "p4w1", "q7xk2mvp.example", "/", secure = true)
        val set = CountDownLatch(2)
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            for (cookie in listOf(shared, own)) CookieManager.getInstance().setCookie(cookie.url, cookie.line()) { set.countDown() }
        }
        assertTrue(set.await(2, TimeUnit.SECONDS))
        var read = emptyList<Kept>()
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            read = CookieManagerCompat.getCookieInfo(CookieManager.getInstance(), shared.url).mapNotNull(Kept::parse)
            for (cookie in listOf(shared, own)) CookieManager.getInstance().setCookie(cookie.url, cookie.gone())
        }
        assertEquals(setOf(shared, own), read.toSet())
    }
}
