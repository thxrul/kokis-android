package com.thxrul.kokis.audio

import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.io.File

@InvokeArg
class NowPlayingMetadataArgs {
    var id: String = ""
    var title: String = ""
    var artist: String = ""
    var album: String? = null
    var artworkUrl: String? = null
    var durationSeconds: Double? = null

    internal fun toInfo(): NowPlayingInfo = NowPlayingInfo(
        id = id,
        title = title,
        artist = artist,
        album = album,
        artworkUrl = artworkUrl,
        durationSeconds = durationSeconds?.takeIf { it.isFinite() && it >= 0.0 }
    )
}

@InvokeArg
class LoadUrlArgs {
    var url: String = ""
    var metadata: NowPlayingMetadataArgs? = null
    var startPaused: Boolean = false
}

@InvokeArg
class LoadFileArgs {
    var path: String = ""
    var metadata: NowPlayingMetadataArgs? = null
    var startPaused: Boolean = false
}

@InvokeArg
class UpdateMetadataArgs {
    var metadata: NowPlayingMetadataArgs? = null
}

@InvokeArg
class PauseArgs {
    var paused: Boolean = false
}

@InvokeArg
class SeekArgs {
    var seconds: Double = 0.0
}

@InvokeArg
class SetVolumeArgs {
    var volume: Double = VOLUME_MAX
}

@InvokeArg
class SetMuteArgs {
    var muted: Boolean = false
}

@InvokeArg
class ApplyFxArgs {
    var eqEnabled: Boolean = false
    var eqPreset: String = "flat"
    var eqBands: List<Float> = emptyList()
    var tempo: Double = 1.0
    var pitch: Double = 1.0
    var normalize: Boolean = false
    var skipSilence: Boolean = false
    var gapless: Boolean = true

    internal fun toFxParams(): AudioFxParams = AudioFxParams(
        eqEnabled = eqEnabled,
        eqPreset = eqPreset,
        eqBands = sanitizeEqBands(eqBands).toList(),
        tempo = clampTempo(tempo),
        pitch = clampPitch(pitch),
        normalize = normalize,
        skipSilence = skipSilence,
        gapless = gapless
    )
}

/**
 * Tauri v2 Android audio plugin bridging Rust's `tauri-plugin-kokis-audio` commands to
 * [KokisPlaybackService] (Media3 / ExoPlayer + MediaSessionService + DynamicsProcessing).
 */
@TauriPlugin
class KokisAudioPlugin(private val activity: Activity) : Plugin(activity) {

    private val appContext: Context = activity.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val stateLock = Any()

    private data class PendingServiceCall(
        val invoke: Invoke,
        val action: (KokisPlaybackService) -> Unit
    )

    private var boundService: KokisPlaybackService? = null
    private var isBound: Boolean = false
    private var isBinding: Boolean = false
    private val pendingActions = ArrayDeque<PendingServiceCall>()

    // Cached state replayed when KokisPlaybackService is started lazily on first playback.
    private var cachedVolume: Double = VOLUME_MAX
    private var cachedMuted: Boolean = false
    private var cachedFx: AudioFxParams = AudioFxParams()
    private var cachedMetadata: NowPlayingInfo? = null

    private val remoteActionListener = RemoteActionListener { action, positionSeconds ->
        emitRemoteAction(action, positionSeconds)
    }

    private val serviceConnection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
            val localBinder = service as? KokisPlaybackService.LocalBinder ?: return
            val playbackService = localBinder.getService()
            val queued: List<PendingServiceCall>
            val volumeToApply: Double
            val mutedToApply: Boolean
            val fxToApply: AudioFxParams
            val metadataToApply: NowPlayingInfo?

            synchronized(stateLock) {
                boundService = playbackService
                isBound = true
                isBinding = false
                volumeToApply = cachedVolume
                mutedToApply = cachedMuted
                fxToApply = cachedFx
                metadataToApply = cachedMetadata
                queued = pendingActions.toList()
                pendingActions.clear()
            }

            try {
                playbackService.setVolumePercent(volumeToApply)
                playbackService.setMuted(mutedToApply)
                playbackService.applyFx(fxToApply)
                if (metadataToApply != null) {
                    playbackService.updateMetadata(metadataToApply)
                }
            } catch (ex: Throwable) {
                Log.w(TAG, "Failed to replay cached audio state on service connect", ex)
            }

            for (call in queued) {
                call.action(playbackService)
            }
        }

        override fun onServiceDisconnected(name: ComponentName?) {
            synchronized(stateLock) {
                boundService = null
                isBound = false
                isBinding = false
            }
        }
    }

    init {
        KokisPlaybackService.setRemoteActionListener(remoteActionListener)
    }

    @Command
    fun loadUrl(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(LoadUrlArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid loadUrl arguments: ${ex.message}", ex)
            return
        }

        if (!isAllowedLoopbackUrl(args.url)) {
            invoke.reject("Rejected stream URL: only http://127.0.0.1:<port>/stream/... is allowed")
            return
        }

        val info = args.metadata?.toInfo()
        synchronized(stateLock) {
            if (info != null) {
                cachedMetadata = info
            }
        }

        ensureServiceAndRun(startForeground = !args.startPaused, invoke = invoke) { service ->
            try {
                service.loadUrl(args.url, info, args.startPaused)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to load stream URL: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun loadFile(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(LoadFileArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid loadFile arguments: ${ex.message}", ex)
            return
        }

        if (!isValidLocalFilePath(args.path)) {
            invoke.reject("Rejected invalid local audio file path")
            return
        }
        val file = File(args.path)
        if (!file.exists() || !file.isFile || !file.canRead()) {
            invoke.reject("Local audio file does not exist or is unreadable")
            return
        }

        val info = args.metadata?.toInfo()
        synchronized(stateLock) {
            if (info != null) {
                cachedMetadata = info
            }
        }

        ensureServiceAndRun(startForeground = !args.startPaused, invoke = invoke) { service ->
            try {
                service.loadFile(args.path, info, args.startPaused)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to load local audio file: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun updateMetadata(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(UpdateMetadataArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid updateMetadata arguments: ${ex.message}", ex)
            return
        }

        val metadata = args.metadata?.toInfo()
        if (metadata == null) {
            invoke.reject("Missing metadata payload")
            return
        }

        synchronized(stateLock) {
            cachedMetadata = metadata
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.updateMetadata(metadata)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to update metadata: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun stop(invoke: Invoke) {
        synchronized(stateLock) {
            cachedMetadata = null
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.stopPlayback()
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to stop playback: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun pause(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(PauseArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid pause arguments: ${ex.message}", ex)
            return
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.setPaused(args.paused)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to update pause state: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun seek(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SeekArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid seek arguments: ${ex.message}", ex)
            return
        }

        if (!args.seconds.isFinite() || args.seconds < 0.0) {
            invoke.reject("Seek seconds must be finite and non-negative")
            return
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.seekToSeconds(args.seconds)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to seek: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun setVolume(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SetVolumeArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid setVolume arguments: ${ex.message}", ex)
            return
        }

        if (!args.volume.isFinite()) {
            invoke.reject("Volume must be finite")
            return
        }

        val clamped = clampVolume(args.volume)
        synchronized(stateLock) {
            cachedVolume = clamped
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.setVolumePercent(clamped)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to set volume: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun setMute(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SetMuteArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid setMute arguments: ${ex.message}", ex)
            return
        }

        synchronized(stateLock) {
            cachedMuted = args.muted
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.setMuted(args.muted)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to set mute state: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun applyFx(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(ApplyFxArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid applyFx arguments: ${ex.message}", ex)
            return
        }

        val fx = args.toFxParams()
        synchronized(stateLock) {
            cachedFx = fx
        }

        val service = activeServiceOrNull()
        if (service == null) {
            invoke.resolve(okResponse())
            return
        }

        mainHandler.post {
            try {
                service.applyFx(fx)
                invoke.resolve(okResponse())
            } catch (ex: Exception) {
                invoke.reject("Failed to apply audio FX: ${ex.message}", ex)
            }
        }
    }

    @Command
    fun getSnapshot(invoke: Invoke) {
        val service = activeServiceOrNull()
        if (service == null) {
            val idleSnapshot = synchronized(stateLock) {
                AudioSnapshot(
                    positionSeconds = null,
                    durationSeconds = cachedMetadata?.durationSeconds,
                    paused = true,
                    audioOutput = KokisPlaybackService.AUDIO_OUTPUT_NAME,
                    eofReached = false,
                    muted = cachedMuted,
                    volume = cachedVolume,
                    streamError = null
                )
            }
            invoke.resolve(snapshotToJsObject(idleSnapshot))
            return
        }

        mainHandler.post {
            try {
                val snapshot = service.captureSnapshot()
                invoke.resolve(snapshotToJsObject(snapshot))
            } catch (ex: Exception) {
                invoke.reject("Failed to capture audio snapshot: ${ex.message}", ex)
            }
        }
    }

    override fun onDestroy(activity: AppCompatActivity) {
        super.onDestroy(activity)
        cleanupBindingWithoutStoppingPlayback()
    }

    private fun cleanupBindingWithoutStoppingPlayback() {
        KokisPlaybackService.clearRemoteActionListener(remoteActionListener)
        val shouldUnbind: Boolean
        val dropped: List<PendingServiceCall>
        synchronized(stateLock) {
            shouldUnbind = isBound || isBinding
            isBound = false
            isBinding = false
            boundService = null
            dropped = pendingActions.toList()
            pendingActions.clear()
        }
        for (call in dropped) {
            call.invoke.reject("Audio plugin detached before playback service connected")
        }
        if (shouldUnbind) {
            try {
                appContext.unbindService(serviceConnection)
            } catch (_: IllegalArgumentException) {
                // Service was already unbound by the system.
            }
        }
    }

    private fun activeServiceOrNull(): KokisPlaybackService? {
        synchronized(stateLock) {
            boundService?.let { return it }
        }
        return KokisPlaybackService.activeInstance()
    }

    private fun ensureServiceAndRun(
        startForeground: Boolean,
        invoke: Invoke,
        action: (KokisPlaybackService) -> Unit
    ) {
        val existing = activeServiceOrNull()
        if (existing != null) {
            mainHandler.post { action(existing) }
            return
        }

        val pendingCall = PendingServiceCall(invoke, action)
        var shouldStartAndBind = false
        synchronized(stateLock) {
            val rechecked = boundService ?: KokisPlaybackService.activeInstance()
            if (rechecked != null) {
                mainHandler.post { action(rechecked) }
                return
            }
            pendingActions.addLast(pendingCall)
            if (!isBinding) {
                isBinding = true
                shouldStartAndBind = true
            }
        }

        if (!shouldStartAndBind) {
            return
        }

        try {
            val startIntent = Intent(appContext, KokisPlaybackService::class.java)
            if (startForeground) {
                try {
                    ContextCompat.startForegroundService(appContext, startIntent)
                } catch (ex: RuntimeException) {
                    // Fallback when Android 12+ background FGS restrictions apply.
                    Log.w(TAG, "startForegroundService failed; falling back to startService", ex)
                    appContext.startService(startIntent)
                }
            } else {
                appContext.startService(startIntent)
            }

            val bindIntent = Intent(appContext, KokisPlaybackService::class.java)
                .setAction(KokisPlaybackService.ACTION_LOCAL_BIND)
            val bound = appContext.bindService(
                bindIntent,
                serviceConnection,
                Context.BIND_AUTO_CREATE
            )
            if (!bound) {
                failPendingActions("Failed to bind KokisPlaybackService")
            }
        } catch (ex: Exception) {
            failPendingActions("Failed to start KokisPlaybackService: ${ex.message}", ex)
        }
    }

    private fun failPendingActions(message: String, cause: Exception? = null) {
        val failed: List<PendingServiceCall>
        synchronized(stateLock) {
            isBinding = false
            failed = pendingActions.toList()
            pendingActions.clear()
        }
        Log.e(TAG, message, cause)
        for (call in failed) {
            call.invoke.reject(message, cause)
        }
    }

    private fun emitRemoteAction(action: String, positionSeconds: Double?) {
        val payload = JSObject().apply {
            put("action", action)
            if (positionSeconds != null && positionSeconds.isFinite()) {
                put("positionSeconds", positionSeconds)
            } else {
                put("positionSeconds", JSONObject.NULL)
            }
        }
        mainHandler.post {
            trigger(REMOTE_ACTION_EVENT, payload)
        }
    }

    private fun snapshotToJsObject(snapshot: AudioSnapshot): JSObject {
        return JSObject().apply {
            val pos = snapshot.positionSeconds
            if (pos != null && pos.isFinite()) {
                put("positionSeconds", pos)
            } else {
                put("positionSeconds", JSONObject.NULL)
            }

            val dur = snapshot.durationSeconds
            if (dur != null && dur.isFinite()) {
                put("durationSeconds", dur)
            } else {
                put("durationSeconds", JSONObject.NULL)
            }

            put("paused", snapshot.paused)
            put("audioOutput", snapshot.audioOutput)
            put("eofReached", snapshot.eofReached)
            put("muted", snapshot.muted)
            put("volume", clampVolume(snapshot.volume))

            val err = snapshot.streamError
            if (err != null) {
                put("streamError", err)
            } else {
                put("streamError", JSONObject.NULL)
            }
        }
    }

    private fun okResponse(): JSObject = JSObject().apply {
        put("ok", true)
    }

    companion object {
        private const val TAG = "KokisAudioPlugin"
        private const val REMOTE_ACTION_EVENT = "remote-action"
    }
}
