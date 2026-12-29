package com.thxrul.kokis.auth

import android.annotation.SuppressLint
import android.app.Activity
import android.app.Dialog
import android.content.Context
import android.graphics.Color
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView

/** Extracted YouTube Music and YouTube cookie lists. Deliberately redacts values in [toString]. */
class ExtractedCookies(
    val musicCookies: List<Pair<String, String>>,
    val youtubeCookies: List<Pair<String, String>>
) {
    override fun toString(): String {
        return "ExtractedCookies(musicCount=${musicCookies.size}, youtubeCount=${youtubeCookies.size})"
    }
}

/**
 * Isolated native modal `Dialog` hosting an Android `WebView` for YouTube Music sign-in.
 *
 * Security guarantees:
 * - Zero `addJavascriptInterface` calls (remote pages cannot reach Tauri IPC or native code).
 * - Navigation strictly allowlisted via [isAllowedLoginUrl].
 * - File access, content access, mixed content, and popup windows disabled.
 * - Cookies are NEVER logged or included in `onLoginReady`.
 */
class KokisLoginSheet(private val onLoginReady: () -> Unit) {

    private val mainHandler = Handler(Looper.getMainLooper())
    private var dialog: Dialog? = null
    private var webView: WebView? = null
    private var loginReadyEmitted: Boolean = false
    private var pendingCookieCheck: Runnable? = null

    /**
     * Opens (or replaces) the modal login sheet and loads [startUrl]. Must be called on UI thread.
     */
    @SuppressLint("SetJavaScriptEnabled")
    fun open(activity: Activity, startUrl: String) {
        require(isAllowedLoginStartUrl(startUrl)) {
            "Rejected login start URL: only HTTPS music.youtube.com is allowed"
        }
        if (activity.isFinishing || activity.isDestroyed) {
            throw IllegalStateException("Host activity is no longer active")
        }

        // Cleanly close any previously open sheet without wiping existing cookies.
        close(clearCookies = false)
        loginReadyEmitted = false

        val density = activity.resources.displayMetrics.density
        fun dp(value: Int): Int = (value * density + 0.5f).toInt()

        val root = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            fitsSystemWindows = true
            setBackgroundColor(Color.parseColor("#121212"))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        }

        val headerBar = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.parseColor("#1C1C1E"))
            setPadding(dp(16), dp(12), dp(12), dp(12))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }

        val titleView = TextView(activity).apply {
            text = DIALOG_TITLE
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            layoutParams = LinearLayout.LayoutParams(
                0,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                1f
            )
        }

        val closeButton = Button(activity).apply {
            text = "Cancel"
            isAllCaps = false
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.TRANSPARENT)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener {
                close(clearCookies = false)
            }
        }

        headerBar.addView(titleView)
        headerBar.addView(closeButton)
        root.addView(headerBar)

        val loginWebView = WebView(activity).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f
            )
            // Security: NEVER call addJavascriptInterface on this WebView.
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            settings.setSupportMultipleWindows(false)
            settings.javaScriptCanOpenWindowsAutomatically = false
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                settings.safeBrowsingEnabled = true
            }
        }

        val cookieManager = CookieManager.getInstance()
        cookieManager.setAcceptCookie(true)
        cookieManager.setAcceptThirdPartyCookies(loginWebView, true)

        loginWebView.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(
                view: WebView?,
                request: WebResourceRequest?
            ): Boolean {
                val targetUrl = request?.url?.toString() ?: return true
                return !isAllowedLoginUrl(targetUrl)
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                super.onPageFinished(view, url)
                if (url != null && isAllowedLoginStartUrl(url)) {
                    scheduleSettledCookieProbe(attempt = 0)
                }
            }
        }

        root.addView(loginWebView)

        val modalDialog = Dialog(activity, android.R.style.Theme_DeviceDefault_NoActionBar).apply {
            setContentView(root)
            setCancelable(true)
            setCanceledOnTouchOutside(false)
            window?.apply {
                setLayout(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
                addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS)
            }
            setOnKeyListener { _, keyCode, event ->
                if (keyCode == KeyEvent.KEYCODE_BACK && event.action == KeyEvent.ACTION_UP) {
                    val activeView = webView
                    if (activeView != null && activeView.canGoBack()) {
                        activeView.goBack()
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            setOnDismissListener {
                cleanupViewsAfterDismiss(clearCache = false)
            }
        }

        this.webView = loginWebView
        this.dialog = modalDialog

        modalDialog.show()
        loginWebView.loadUrl(startUrl)
    }

    /**
     * Flushes `CookieManager` and returns parsed cookies for `music.youtube.com` and
     * `www.youtube.com`. Cookie values are never logged.
     */
    fun extractCookies(): ExtractedCookies {
        val cookieManager = CookieManager.getInstance()
        cookieManager.flush()
        val musicCookies = parseCookieHeader(cookieManager.getCookie(MUSIC_ORIGIN))
        val youtubeCookies = parseCookieHeader(cookieManager.getCookie(YOUTUBE_ORIGIN))
        return ExtractedCookies(
            musicCookies = musicCookies,
            youtubeCookies = youtubeCookies
        )
    }

    /**
     * Dismisses any open login dialog, destroys the isolated WebView, and when [clearCookies] is
     * true removes all cookies, WebStorage, and WebView cache. Must be called on UI thread.
     */
    fun close(clearCookies: Boolean) {
        cancelPendingCookieProbe()

        val activeDialog = dialog
        dialog = null
        if (activeDialog != null) {
            // Detach listener so cleanup runs deterministically with our clearCache flag.
            activeDialog.setOnDismissListener(null)
            try {
                if (activeDialog.isShowing) {
                    activeDialog.dismiss()
                }
            } catch (_: IllegalArgumentException) {
                // Activity window may already be detached.
            }
        }

        cleanupViewsAfterDismiss(clearCache = clearCookies)
        loginReadyEmitted = false

        if (clearCookies) {
            wipeWebViewStorage()
        }
    }

    /**
     * Closes any open login dialog and wipes all WebView cookies, cache, and storage.
     * Must be called on UI thread.
     */
    fun clearAllLoginData(@Suppress("UNUSED_PARAMETER") context: Context) {
        close(clearCookies = true)
    }

    private fun scheduleSettledCookieProbe(attempt: Int) {
        if (loginReadyEmitted || dialog == null) return
        cancelPendingCookieProbe()

        if (checkSettledCookiesNow()) {
            return
        }

        if (attempt >= MAX_COOKIE_PROBE_ATTEMPTS) return

        val runnable = Runnable {
            pendingCookieCheck = null
            if (!loginReadyEmitted && dialog != null) {
                scheduleSettledCookieProbe(attempt + 1)
            }
        }
        pendingCookieCheck = runnable
        mainHandler.postDelayed(runnable, COOKIE_PROBE_INTERVAL_MS)
    }

    private fun checkSettledCookiesNow(): Boolean {
        if (loginReadyEmitted) return true
        val cookieManager = CookieManager.getInstance()
        val musicCookies = parseCookieHeader(cookieManager.getCookie(MUSIC_ORIGIN))
        val youtubeCookies = parseCookieHeader(cookieManager.getCookie(YOUTUBE_ORIGIN))
        val combined = ArrayList<Pair<String, String>>(musicCookies.size + youtubeCookies.size).apply {
            addAll(musicCookies)
            addAll(youtubeCookies)
        }
        if (hasSettledSessionCookies(combined)) {
            loginReadyEmitted = true
            cancelPendingCookieProbe()
            onLoginReady()
            return true
        }
        return false
    }

    private fun cancelPendingCookieProbe() {
        pendingCookieCheck?.let { mainHandler.removeCallbacks(it) }
        pendingCookieCheck = null
    }

    private fun cleanupViewsAfterDismiss(clearCache: Boolean) {
        cancelPendingCookieProbe()
        dialog = null
        val activeView = webView ?: return
        webView = null
        try {
            activeView.stopLoading()
            activeView.webViewClient = WebViewClient()
            (activeView.parent as? ViewGroup)?.removeView(activeView)
            activeView.clearHistory()
            if (clearCache) {
                activeView.clearCache(true)
            }
            activeView.destroy()
        } catch (_: Throwable) {
            // Best-effort WebView teardown.
        }
    }

    private fun wipeWebViewStorage() {
        try {
            val cookieManager = CookieManager.getInstance()
            cookieManager.removeSessionCookies(null)
            cookieManager.removeAllCookies {
                try {
                    cookieManager.flush()
                } catch (_: Throwable) {
                }
            }
            cookieManager.flush()
        } catch (_: Throwable) {
        }

        try {
            WebStorage.getInstance().deleteAllData()
        } catch (_: Throwable) {
        }
    }

    companion object {
        private const val DIALOG_TITLE = "Sign in to YouTube Music"
        private const val MUSIC_ORIGIN = "https://music.youtube.com/"
        private const val YOUTUBE_ORIGIN = "https://www.youtube.com/"
        private const val MAX_COOKIE_PROBE_ATTEMPTS = 6
        private const val COOKIE_PROBE_INTERVAL_MS = 400L
    }
}
