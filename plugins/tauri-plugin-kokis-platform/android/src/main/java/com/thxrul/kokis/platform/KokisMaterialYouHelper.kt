package com.thxrul.kokis.platform

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.content.res.Resources
import android.os.Build
import android.provider.Settings
import android.view.HapticFeedbackConstants
import androidx.annotation.ColorRes
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsControllerCompat

/** Snapshot of Android system appearance, Material You accents, and accessibility flags. */
data class SystemAppearanceSnapshot(
    val materialYouSeedHex: String?,
    val materialYouPrimaryHex: String?,
    val materialYouSecondaryHex: String?,
    val materialYouTertiaryHex: String?,
    val dynamicTypeScale: Float,
    val reducedTransparency: Boolean,
    val reducedMotion: Boolean,
    val nativeGlassAvailable: Boolean,
    val darkMode: Boolean
)

/**
 * Helpers for reading Android Material You dynamic palette (API 31+), accessibility/appearance
 * traits, edge-to-edge system bar styling, and zero-permission view haptics.
 */
object KokisMaterialYouHelper {

    /**
     * Reads current Material You palette (API 31+, `null` on API 24–30), dark mode, reduced
     * motion (`ANIMATOR_DURATION_SCALE == 0f`), and clamped Dynamic Type (`fontScale`).
     */
    fun readSystemAppearance(
        context: Context,
        configuration: Configuration = context.resources.configuration
    ): SystemAppearanceSnapshot {
        val accent1: String?
        val accent2: String?
        val accent3: String?

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            accent1 = readColorHexOrNull(context, android.R.color.system_accent1_500)
            accent2 = readColorHexOrNull(context, android.R.color.system_accent2_500)
            accent3 = readColorHexOrNull(context, android.R.color.system_accent3_500)
        } else {
            accent1 = null
            accent2 = null
            accent3 = null
        }

        val darkMode =
            (configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES

        val animatorDurationScale = try {
            Settings.Global.getFloat(
                context.contentResolver,
                Settings.Global.ANIMATOR_DURATION_SCALE,
                1f
            )
        } catch (_: Exception) {
            1f
        }
        val reducedMotion = animatorDurationScale == 0f
        val dynamicTypeScale = clampDynamicTypeScale(configuration.fontScale)

        return SystemAppearanceSnapshot(
            materialYouSeedHex = accent1,
            materialYouPrimaryHex = accent1,
            materialYouSecondaryHex = accent2,
            materialYouTertiaryHex = accent3,
            dynamicTypeScale = dynamicTypeScale,
            reducedTransparency = false,
            reducedMotion = reducedMotion,
            nativeGlassAvailable = false,
            darkMode = darkMode
        )
    }

    /** Enables edge-to-edge layout so the WebView draws behind system status and nav bars. */
    fun applyEdgeToEdge(activity: Activity) {
        val window = activity.window ?: return
        WindowCompat.setDecorFitsSystemWindows(window, false)
    }

    /** Updates status bar and navigation bar icon contrast (`darkIcons = true` for light surfaces). */
    fun setSystemBarStyle(activity: Activity, darkIcons: Boolean) {
        val window = activity.window ?: return
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.isAppearanceLightStatusBars = darkIcons
        controller.isAppearanceLightNavigationBars = darkIcons
    }

    /**
     * Triggers native view haptic feedback for one of the 7 supported styles using
     * `decorView.performHapticFeedback(...)` (requires zero `VIBRATE` permission).
     */
    fun performHaptic(activity: Activity, style: String): Boolean {
        if (!isValidHapticStyle(style)) return false
        val decorView = activity.window?.decorView ?: return false

        val feedbackConstant = when (style) {
            "selection" -> HapticFeedbackConstants.CLOCK_TICK
            "light" -> HapticFeedbackConstants.CONTEXT_CLICK
            "medium" -> HapticFeedbackConstants.KEYBOARD_TAP
            "heavy" -> HapticFeedbackConstants.LONG_PRESS
            "success" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                HapticFeedbackConstants.CONFIRM
            } else {
                HapticFeedbackConstants.VIRTUAL_KEY
            }
            "warning" -> HapticFeedbackConstants.LONG_PRESS
            "error" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                HapticFeedbackConstants.REJECT
            } else {
                HapticFeedbackConstants.LONG_PRESS
            }
            else -> return false
        }

        return decorView.performHapticFeedback(feedbackConstant)
    }

    private fun readColorHexOrNull(context: Context, @ColorRes colorRes: Int): String? {
        return try {
            formatRgbHex(context.getColor(colorRes))
        } catch (_: Resources.NotFoundException) {
            null
        } catch (_: RuntimeException) {
            null
        }
    }
}
