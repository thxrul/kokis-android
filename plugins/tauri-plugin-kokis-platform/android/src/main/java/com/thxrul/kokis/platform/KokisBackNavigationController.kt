package com.thxrul.kokis.platform

import android.app.Activity
import android.os.Build
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.annotation.RequiresApi

/**
 * Predictive back navigation controller for Tauri's Android Activity.
 *
 * - API 33+ (`Build.VERSION_CODES.TIRAMISU`): registers an [OnBackInvokedCallback] at
 *   [OnBackInvokedDispatcher.PRIORITY_DEFAULT] ONLY while `canGoBack == true` and unregisters
 *   immediately when `canGoBack == false`, allowing Android's native predictive back-to-home
 *   animation to work at root screens.
 * - API 24–32: attaches an [OnBackPressedCallback] to `(activity as? ComponentActivity)` and
 *   toggles `isEnabled = canGoBack`.
 *
 * All methods must be called on the main/UI thread.
 */
class KokisBackNavigationController(
    private val activity: Activity,
    private val onBackRequested: () -> Unit
) {

    private var released: Boolean = false
    private var api33Callback: Any? = null
    private var api33Registered: Boolean = false
    private var legacyCallback: OnBackPressedCallback? = null

    /** Updates whether in-app back navigation should intercept the system back gesture/button. */
    fun setCanGoBack(canGoBack: Boolean) {
        if (released) return

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            updateApi33Callback(canGoBack)
        } else {
            updateLegacyCallback(canGoBack)
        }
    }

    /** Unregisters all back callbacks and prevents further registration. */
    fun release() {
        if (released) return
        released = true

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val callback = api33Callback
            if (api33Registered && callback != null) {
                try {
                    Api33BackHelper.unregister(activity, callback)
                } catch (_: RuntimeException) {
                    // Activity dispatcher may already be torn down.
                }
            }
            api33Registered = false
            api33Callback = null
        }

        legacyCallback?.let { cb ->
            cb.isEnabled = false
            cb.remove()
        }
        legacyCallback = null
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun updateApi33Callback(canGoBack: Boolean) {
        if (canGoBack) {
            if (!api33Registered) {
                val callback = api33Callback ?: Api33BackHelper.createCallback {
                    if (!released) {
                        onBackRequested()
                    }
                }.also { api33Callback = it }
                Api33BackHelper.register(activity, callback)
                api33Registered = true
            }
        } else if (api33Registered) {
            val callback = api33Callback
            if (callback != null) {
                try {
                    Api33BackHelper.unregister(activity, callback)
                } catch (_: RuntimeException) {
                    // Ignore if dispatcher already detached.
                }
            }
            api33Registered = false
        }
    }

    private fun updateLegacyCallback(canGoBack: Boolean) {
        val existing = legacyCallback
        if (existing != null) {
            existing.isEnabled = canGoBack
            return
        }

        val componentActivity = activity as? ComponentActivity ?: return
        val callback = object : OnBackPressedCallback(canGoBack) {
            override fun handleOnBackPressed() {
                if (!released) {
                    onBackRequested()
                }
            }
        }
        componentActivity.onBackPressedDispatcher.addCallback(callback)
        legacyCallback = callback
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private object Api33BackHelper {
        fun createCallback(onBack: () -> Unit): Any = OnBackInvokedCallback {
            onBack()
        }

        fun register(activity: Activity, callback: Any) {
            activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                callback as OnBackInvokedCallback
            )
        }

        fun unregister(activity: Activity, callback: Any) {
            activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(
                callback as OnBackInvokedCallback
            )
        }
    }
}
