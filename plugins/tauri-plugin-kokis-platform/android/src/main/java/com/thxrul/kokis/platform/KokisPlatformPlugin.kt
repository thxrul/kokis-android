package com.thxrul.kokis.platform

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

@InvokeArg
class TriggerHapticArgs {
    var style: String = ""
}

@InvokeArg
class SetSystemBarStyleArgs {
    var darkIcons: Boolean = false
}

@InvokeArg
class ConfigureLiquidGlassArgs {
    var enabled: Boolean = false
    var style: String = "off"
    var bottomInsetPx: Double = 0.0
}

@InvokeArg
class SetCanGoBackArgs {
    var canGoBack: Boolean = false
}

@InvokeArg
class ShareTrackArgs {
    var title: String = ""
    var artist: String = ""
    var url: String = ""
}

@InvokeArg
class AutomotiveItemArg {
    var id: String = ""
    var title: String = ""
    var subtitle: String = ""
    var kind: String = ""
    var artworkUrl: String? = null

    internal fun toData(): AutomotiveItemData = AutomotiveItemData(
        id = id,
        title = title,
        subtitle = subtitle,
        kind = kind,
        artworkUrl = artworkUrl
    )
}

@InvokeArg
class AutomotiveSectionArg {
    var id: String = ""
    var title: String = ""
    var items: List<AutomotiveItemArg> = emptyList()

    internal fun toData(): AutomotiveSectionData = AutomotiveSectionData(
        id = id,
        title = title,
        items = items.map { it.toData() }
    )
}

@InvokeArg
class SyncAutomotiveLibraryArgs {
    var sections: List<AutomotiveSectionArg> = emptyList()
}

/**
 * Tauri v2 Android platform-UX & Android Auto plugin (`com.thxrul.kokis.platform.KokisPlatformPlugin`).
 *
 * Implements native haptics, Material You / Dynamic Type / reduced-motion appearance reporting,
 * edge-to-edge system bar icon contrast, predictive back navigation, native track sharing, and
 * Android Auto browse-tree library synchronization.
 */
@TauriPlugin
class KokisPlatformPlugin(private val activity: Activity) : Plugin(activity) {

    private val appContext = activity.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val ioExecutor: ExecutorService = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "kokis-platform-io").apply { isDaemon = true }
    }

    private val backController = KokisBackNavigationController(activity) {
        emitBackRequested()
    }

    private val autoBrowseTree = KokisAutoBrowseTree(appContext)
    private val automotivePlayListener = AutomotivePlayListener { id, kind ->
        emitAutomotivePlay(id, kind)
    }

    @Volatile
    private var lastAppearanceSnapshot: SystemAppearanceSnapshot? = null

    init {
        autoBrowseTree.setPlayListener(automotivePlayListener)
    }

    override fun load(webView: WebView) {
        super.load(webView)
        activity.runOnUiThread {
            KokisMaterialYouHelper.applyEdgeToEdge(activity)
            lastAppearanceSnapshot = KokisMaterialYouHelper.readSystemAppearance(activity)
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        val snapshot = KokisMaterialYouHelper.readSystemAppearance(activity, newConfig)
        lastAppearanceSnapshot = snapshot
        emitSystemAppearanceChanged(snapshot)
    }

    override fun onResume(activity: AppCompatActivity) {
        super.onResume(activity)
        val snapshot = KokisMaterialYouHelper.readSystemAppearance(this.activity)
        val previous = lastAppearanceSnapshot
        if (previous != null && previous != snapshot) {
            lastAppearanceSnapshot = snapshot
            emitSystemAppearanceChanged(snapshot)
        } else if (previous == null) {
            lastAppearanceSnapshot = snapshot
        }
    }

    override fun onDestroy(activity: AppCompatActivity) {
        super.onDestroy(activity)
        autoBrowseTree.clearPlayListener(automotivePlayListener)
        if (Looper.myLooper() == Looper.getMainLooper()) {
            backController.release()
        } else {
            mainHandler.post {
                backController.release()
            }
        }
        ioExecutor.shutdown()
    }

    @Command
    fun triggerHaptic(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(TriggerHapticArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid triggerHaptic arguments")
            return
        }

        if (!isValidHapticStyle(args.style)) {
            invoke.reject("Invalid haptic style")
            return
        }

        activity.runOnUiThread {
            try {
                KokisMaterialYouHelper.performHaptic(activity, args.style)
                invoke.resolve(okResponse())
            } catch (_: Exception) {
                invoke.reject("Failed to trigger haptic feedback")
            }
        }
    }

    @Command
    fun getSystemAppearance(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                val snapshot = KokisMaterialYouHelper.readSystemAppearance(activity)
                lastAppearanceSnapshot = snapshot
                invoke.resolve(appearanceToJsObject(snapshot))
            } catch (_: Exception) {
                invoke.reject("Failed to read system appearance")
            }
        }
    }

    @Command
    fun setSystemBarStyle(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SetSystemBarStyleArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid setSystemBarStyle arguments")
            return
        }

        activity.runOnUiThread {
            try {
                KokisMaterialYouHelper.applyEdgeToEdge(activity)
                KokisMaterialYouHelper.setSystemBarStyle(activity, args.darkIcons)
                invoke.resolve(okResponse())
            } catch (_: Exception) {
                invoke.reject("Failed to update system bar style")
            }
        }
    }

    @Command
    fun configureLiquidGlass(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(ConfigureLiquidGlassArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid configureLiquidGlass arguments")
            return
        }

        if (!isValidGlassStyle(args.style)) {
            invoke.reject("Invalid liquid glass style")
            return
        }
        if (!isValidGlassBottomInset(args.bottomInsetPx)) {
            invoke.reject("Invalid liquid glass bottom inset")
            return
        }

        // Native Liquid Glass is an iOS-only surface; Android always reports unavailable.
        val result = JSObject().apply {
            put("applied", false)
            put("nativeGlassAvailable", false)
        }
        invoke.resolve(result)
    }

    @Command
    fun setCanGoBack(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SetCanGoBackArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid setCanGoBack arguments")
            return
        }

        activity.runOnUiThread {
            try {
                backController.setCanGoBack(args.canGoBack)
                invoke.resolve(okResponse())
            } catch (_: Exception) {
                invoke.reject("Failed to update back navigation state")
            }
        }
    }

    @Command
    fun shareTrack(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(ShareTrackArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid shareTrack arguments")
            return
        }

        if (!isValidShareText(args.title, MAX_SHARE_TITLE_CHARS, allowEmpty = false)) {
            invoke.reject("Invalid share track title")
            return
        }
        if (!isValidShareText(args.artist, MAX_SHARE_ARTIST_CHARS, allowEmpty = true)) {
            invoke.reject("Invalid share track artist")
            return
        }
        if (!isAllowedShareUrl(args.url)) {
            invoke.reject("Rejected share URL: only HTTPS YouTube and YouTube Music URLs are allowed")
            return
        }

        val cleanTitle = args.title.trim()
        val cleanArtist = args.artist.trim()
        val headline = if (cleanArtist.isNotEmpty()) {
            "$cleanTitle — $cleanArtist"
        } else {
            cleanTitle
        }
        val shareBody = "$headline\n${args.url}"

        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed) {
                invoke.resolve(shareResponse(shared = false))
                return@runOnUiThread
            }
            try {
                val sendIntent = Intent(Intent.ACTION_SEND).apply {
                    type = "text/plain"
                    putExtra(Intent.EXTRA_SUBJECT, headline)
                    putExtra(Intent.EXTRA_TEXT, shareBody)
                }
                val chooser = Intent.createChooser(sendIntent, cleanTitle)
                activity.startActivity(chooser)
                invoke.resolve(shareResponse(shared = true))
            } catch (_: ActivityNotFoundException) {
                invoke.resolve(shareResponse(shared = false))
            } catch (_: Exception) {
                invoke.reject("Failed to open Android share sheet")
            }
        }
    }

    @Command
    fun syncAutomotiveLibrary(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SyncAutomotiveLibraryArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid syncAutomotiveLibrary arguments")
            return
        }

        val rawSections = args.sections.map { it.toData() }
        val sanitized = sanitizeAutomotiveSections(rawSections)

        runOnIoThread(invoke) {
            try {
                autoBrowseTree.updateSections(sanitized)
                invoke.resolve(okResponse())
            } catch (_: Exception) {
                invoke.reject("Failed to synchronize Android Auto library")
            }
        }
    }

    private fun runOnIoThread(invoke: Invoke, block: () -> Unit) {
        try {
            ioExecutor.execute(block)
        } catch (_: RejectedExecutionException) {
            invoke.reject("Platform plugin has been shut down")
        }
    }

    private fun emitBackRequested() {
        val payload = JSObject().apply {
            put("triggered", true)
        }
        mainHandler.post {
            trigger(BACK_REQUESTED_EVENT, payload)
        }
    }

    private fun emitSystemAppearanceChanged(snapshot: SystemAppearanceSnapshot) {
        val payload = appearanceToJsObject(snapshot)
        mainHandler.post {
            trigger(SYSTEM_APPEARANCE_CHANGED_EVENT, payload)
        }
    }

    private fun emitAutomotivePlay(id: String, kind: String) {
        if (!isValidAutomotiveId(id) || kind !in VALID_AUTOMOTIVE_KINDS) {
            return
        }
        val payload = JSObject().apply {
            put("id", id)
            put("kind", kind)
        }
        mainHandler.post {
            trigger(AUTOMOTIVE_PLAY_EVENT, payload)
        }
    }

    private fun appearanceToJsObject(snapshot: SystemAppearanceSnapshot): JSObject {
        return JSObject().apply {
            putNullableString("materialYouSeedHex", snapshot.materialYouSeedHex)
            putNullableString("materialYouPrimaryHex", snapshot.materialYouPrimaryHex)
            putNullableString("materialYouSecondaryHex", snapshot.materialYouSecondaryHex)
            putNullableString("materialYouTertiaryHex", snapshot.materialYouTertiaryHex)
            put("dynamicTypeScale", clampDynamicTypeScale(snapshot.dynamicTypeScale).toDouble())
            put("reducedTransparency", snapshot.reducedTransparency)
            put("reducedMotion", snapshot.reducedMotion)
            put("nativeGlassAvailable", snapshot.nativeGlassAvailable)
            put("darkMode", snapshot.darkMode)
        }
    }

    private fun JSObject.putNullableString(key: String, value: String?) {
        if (value != null) {
            put(key, value)
        } else {
            put(key, JSONObject.NULL)
        }
    }

    private fun okResponse(): JSObject = JSObject().apply {
        put("ok", true)
    }

    private fun shareResponse(shared: Boolean): JSObject = JSObject().apply {
        put("shared", shared)
    }

    companion object {
        private const val BACK_REQUESTED_EVENT = "back-requested"
        private const val SYSTEM_APPEARANCE_CHANGED_EVENT = "system-appearance-changed"
        private const val AUTOMOTIVE_PLAY_EVENT = "automotive-play"
    }
}
