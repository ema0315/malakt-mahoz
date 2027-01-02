package app.malakt.mobile

import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

object Cookies {
    private var app: Mobile? = null
    val current get() = app?.profile ?: "data"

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

    fun bind(m: Mobile?) {
        app = m
    }
}
