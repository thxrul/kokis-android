package com.thxrul.kokis.audio

import android.content.Intent
import android.net.Uri
import android.os.Binder
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import java.io.File
import java.lang.ref.WeakReference
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

internal data class NowPlayingInfo(
    val id: String,
    val title: String,
    val artist: String,
    val album: String? = null,
    val artworkUrl: String? = null,
    val durationSeconds: Double? = null
)

internal data class AudioFxParams(
    val eqEnabled: Boolean = false,
    val eqPreset: String = "flat",
    val eqBands: List<Float> = List(EQ_BAND_COUNT) { 0f },
    val tempo: Double = 1.0,
    val pitch: Double = 1.0,
    val normalize: Boolean = false,
    val skipSilence: Boolean = false,
    val gapless: Boolean = true
)

internal data class AudioSnapshot(
    val positionSeconds: Double?,
    val durationSeconds: Double?,
    val paused: Boolean,
    val audioOutput: String = KokisPlaybackService.AUDIO_OUTPUT_NAME,
    val eofReached: Boolean,
    val muted: Boolean,
    val volume: Double,
    val streamError: String?
)

internal fun interface RemoteActionListener {
    fun onRemoteAction(action: String, positionSeconds: Double?)
}

/**
 * Media3 [MediaSessionService] hosting the single app-wide [ExoPlayer] instance for Kokis Mobile.
 *
 * Keeps background playback alive with audio focus, becoming-noisy pause, network wake lock,
 * lockscreen/Bluetooth AVRCP transport controls via [ForwardingPlayer], and API 28+ FX.
 */
@OptIn(markerClass = [UnstableApi::class])
class KokisPlaybackService : MediaSessionService() {

    inner class LocalBinder : Binder() {
        fun getService(): KokisPlaybackService = this@KokisPlaybackService
    }

    private val localBinder = LocalBinder()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val fxProcessor = KokisAudioFxProcessor()

    private var exoPlayer: ExoPlayer? = null
    private var mediaSession: MediaSession? = null

    private var volumePercent: Double = VOLUME_MAX
    private var muted: Boolean = false
    private var eofReached: Boolean = false
    private var lastStreamError: String? = null
    private var currentMetadata: NowPlayingInfo? = null
    private var metadataPendingForNextLoad: Boolean = false
    private var currentFx: AudioFxParams = AudioFxParams()

    private val playerListener = object : Player.Listener {
        override fun onAudioSessionIdChanged(audioSessionId: Int) {
            fxProcessor.attachToAudioSession(audioSessionId)
        }

        override fun onPlaybackStateChanged(playbackState: Int) {
            when (playbackState) {
                Player.STATE_ENDED -> eofReached = true
                Player.STATE_BUFFERING, Player.STATE_READY -> eofReached = false
                Player.STATE_IDLE -> Unit
            }
        }

        override fun onPlayerError(error: PlaybackException) {
            // Do not expose raw URLs or tokens in error strings; keep Media3 error code + message.
            val detail = error.localizedMessage?.takeIf { it.isNotBlank() }
            lastStreamError = if (detail != null) {
                "${error.errorCodeName}: $detail"
            } else {
                error.errorCodeName
            }
            Log.w(TAG, "ExoPlayer playback error: ${error.errorCodeName}", error)
        }
    }

    /**
     * Wraps [ExoPlayer] for [MediaSession] so lockscreen, notification, and Bluetooth AVRCP
     * controls keep Next/Previous enabled for Kokis's JS/Rust queue even while ExoPlayer holds
     * a single active stream item, and forwards external transport actions as `remote-action`.
     */
    private inner class KokisSessionPlayer(player: ExoPlayer) : ForwardingPlayer(player) {
        override fun getAvailableCommands(): Player.Commands {
            return super.getAvailableCommands()
                .buildUpon()
                .addAll(
                    COMMAND_PLAY_PAUSE,
                    COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM,
                    COMMAND_SEEK_TO_NEXT,
                    COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                    COMMAND_SEEK_TO_PREVIOUS,
                    COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                    COMMAND_STOP
                )
                .build()
        }

        override fun isCommandAvailable(command: Int): Boolean {
            return when (command) {
                COMMAND_PLAY_PAUSE,
                COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM,
                COMMAND_SEEK_TO_NEXT,
                COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                COMMAND_SEEK_TO_PREVIOUS,
                COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                COMMAND_STOP -> true
                else -> super.isCommandAvailable(command)
            }
        }

        override fun hasNextMediaItem(): Boolean = true

        override fun hasPreviousMediaItem(): Boolean = true

        override fun seekToNext() {
            dispatchRemoteAction("next", null)
        }

        override fun seekToNextMediaItem() {
            dispatchRemoteAction("next", null)
        }

        override fun seekToPrevious() {
            dispatchRemoteAction("previous", null)
        }

        override fun seekToPreviousMediaItem() {
            dispatchRemoteAction("previous", null)
        }

        override fun play() {
            super.play()
            dispatchRemoteAction("play", null)
        }

        override fun pause() {
            super.pause()
            dispatchRemoteAction("pause", null)
        }

        override fun setPlayWhenReady(playWhenReady: Boolean) {
            val changed = super.getPlayWhenReady() != playWhenReady
            super.setPlayWhenReady(playWhenReady)
            if (changed) {
                dispatchRemoteAction(if (playWhenReady) "play" else "pause", null)
            }
        }

        override fun seekTo(positionMs: Long) {
            val clampedMs = positionMs.coerceAtLeast(0L)
            eofReached = false
            super.seekTo(clampedMs)
            dispatchRemoteAction("seek", clampedMs / 1000.0)
        }

        override fun seekTo(mediaItemIndex: Int, positionMs: Long) {
            val clampedMs = positionMs.coerceAtLeast(0L)
            eofReached = false
            super.seekTo(mediaItemIndex, clampedMs)
            dispatchRemoteAction("seek", clampedMs / 1000.0)
        }

        override fun stop() {
            super.stop()
            dispatchRemoteAction("stop", null)
        }
    }

    override fun onCreate() {
        super.onCreate()

        val audioAttributes = AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
            .build()

        val httpFactory = DefaultHttpDataSource.Factory()
            .setConnectTimeoutMs(HTTP_CONNECT_TIMEOUT_MS)
            .setReadTimeoutMs(HTTP_READ_TIMEOUT_MS)
            .setAllowCrossProtocolRedirects(false)

        val dataSourceFactory = DefaultDataSource.Factory(this, httpFactory)
        val mediaSourceFactory = DefaultMediaSourceFactory(this, dataSourceFactory)

        val player = ExoPlayer.Builder(this)
            .setMediaSourceFactory(mediaSourceFactory)
            .setAudioAttributes(audioAttributes, /* handleAudioFocus = */ true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()

        player.addListener(playerListener)
        fxProcessor.attachToAudioSession(player.audioSessionId)

        val sessionPlayer = KokisSessionPlayer(player)
        val session = MediaSession.Builder(this, sessionPlayer)
            .setId(MEDIA_SESSION_ID)
            .build()

        exoPlayer = player
        mediaSession = session
        setActiveInstance(this)
    }

    override fun onBind(intent: Intent?): IBinder? {
        if (intent?.action == ACTION_LOCAL_BIND) {
            return localBinder
        }
        return super.onBind(intent)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? {
        return mediaSession
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        val player = exoPlayer
        if (player == null ||
            !player.playWhenReady ||
            player.mediaItemCount == 0 ||
            player.playbackState == Player.STATE_ENDED
        ) {
            stopSelf()
        }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        clearActiveInstance(this)
        fxProcessor.release()
        mediaSession?.release()
        mediaSession = null
        exoPlayer?.let { player ->
            player.removeListener(playerListener)
            player.release()
        }
        exoPlayer = null
        super.onDestroy()
    }

    internal fun loadUrl(url: String, metadata: NowPlayingInfo?, startPaused: Boolean) {
        require(isAllowedLoopbackUrl(url)) {
            "Rejected non-loopback or malformed stream URL"
        }
        runOnMainSync {
            val player = requirePlayerOnMain()
            val effectiveMeta = resolveMetadataForLoad(metadata)
            eofReached = false
            lastStreamError = null

            val item = MediaItem.Builder()
                .setMediaId(effectiveMeta?.id?.takeIf { it.isNotBlank() } ?: "kokis-stream")
                .setUri(Uri.parse(url))
                .setMediaMetadata(buildMediaMetadata(effectiveMeta))
                .build()

            player.setMediaItem(item)
            applyVolumeOnMain(player)
            applyFxOnMain(player, currentFx)
            player.prepare()
            player.playWhenReady = !startPaused
        }
    }

    internal fun loadFile(path: String, metadata: NowPlayingInfo?, startPaused: Boolean) {
        require(isValidLocalFilePath(path)) {
            "Rejected invalid local audio file path"
        }
        val file = File(path)
        require(file.exists() && file.isFile && file.canRead()) {
            "Local audio file does not exist or is unreadable"
        }
        runOnMainSync {
            val player = requirePlayerOnMain()
            val effectiveMeta = resolveMetadataForLoad(metadata)
            eofReached = false
            lastStreamError = null

            val item = MediaItem.Builder()
                .setMediaId(effectiveMeta?.id?.takeIf { it.isNotBlank() } ?: file.name)
                .setUri(Uri.fromFile(file))
                .setMediaMetadata(buildMediaMetadata(effectiveMeta))
                .build()

            player.setMediaItem(item)
            applyVolumeOnMain(player)
            applyFxOnMain(player, currentFx)
            player.prepare()
            player.playWhenReady = !startPaused
        }
    }

    internal fun updateMetadata(metadata: NowPlayingInfo) {
        runOnMainSync {
            currentMetadata = metadata
            metadataPendingForNextLoad = true
            val player = exoPlayer ?: return@runOnMainSync
            val currentItem = player.currentMediaItem ?: return@runOnMainSync
            val updated = currentItem.buildUpon()
                .setMediaId(metadata.id.takeIf { it.isNotBlank() } ?: currentItem.mediaId)
                .setMediaMetadata(buildMediaMetadata(metadata))
                .build()
            player.replaceMediaItem(player.currentMediaItemIndex, updated)
        }
    }

    internal fun stopPlayback() {
        runOnMainSync {
            val player = exoPlayer ?: return@runOnMainSync
            player.stop()
            player.clearMediaItems()
            eofReached = false
            lastStreamError = null
            currentMetadata = null
            metadataPendingForNextLoad = false
        }
    }

    internal fun setPaused(paused: Boolean) {
        runOnMainSync {
            val player = exoPlayer ?: return@runOnMainSync
            if (!paused && player.playbackState != Player.STATE_ENDED) {
                eofReached = false
            }
            player.playWhenReady = !paused
        }
    }

    internal fun seekToSeconds(seconds: Double) {
        require(seconds.isFinite()) { "Seek position must be finite" }
        val targetMs = (seconds.coerceAtLeast(0.0) * 1000.0).toLong()
        runOnMainSync {
            val player = exoPlayer ?: return@runOnMainSync
            eofReached = false
            player.seekTo(targetMs)
        }
    }

    internal fun setVolumePercent(volume: Double) {
        val clamped = clampVolume(volume)
        runOnMainSync {
            volumePercent = clamped
            exoPlayer?.let { applyVolumeOnMain(it) }
        }
    }

    internal fun setMuted(isMuted: Boolean) {
        runOnMainSync {
            muted = isMuted
            exoPlayer?.let { applyVolumeOnMain(it) }
        }
    }

    internal fun applyFx(fx: AudioFxParams) {
        val sanitized = AudioFxParams(
            eqEnabled = fx.eqEnabled,
            eqPreset = fx.eqPreset,
            eqBands = sanitizeEqBands(fx.eqBands).toList(),
            tempo = clampTempo(fx.tempo),
            pitch = clampPitch(fx.pitch),
            normalize = fx.normalize,
            skipSilence = fx.skipSilence,
            gapless = fx.gapless
        )
        runOnMainSync {
            currentFx = sanitized
            exoPlayer?.let { applyFxOnMain(it, sanitized) }
        }
    }

    internal fun captureSnapshot(): AudioSnapshot {
        return runOnMainSync {
            val player = exoPlayer
            if (player == null) {
                return@runOnMainSync AudioSnapshot(
                    positionSeconds = null,
                    durationSeconds = currentMetadata?.durationSeconds?.takeIf { it.isFinite() && it >= 0.0 },
                    paused = true,
                    audioOutput = AUDIO_OUTPUT_NAME,
                    eofReached = false,
                    muted = muted,
                    volume = volumePercent,
                    streamError = lastStreamError
                )
            }

            val state = player.playbackState
            val posSeconds = if (state == Player.STATE_IDLE || player.mediaItemCount == 0) {
                null
            } else {
                val posMs = player.currentPosition
                if (posMs >= 0L) posMs / 1000.0 else null
            }

            val durMs = player.duration
            val durSeconds = if (durMs != C.TIME_UNSET && durMs > 0L) {
                durMs / 1000.0
            } else {
                currentMetadata?.durationSeconds?.takeIf { it.isFinite() && it > 0.0 }
            }

            val isEnded = eofReached || state == Player.STATE_ENDED
            val isPaused = !player.playWhenReady || state == Player.STATE_IDLE || state == Player.STATE_ENDED

            AudioSnapshot(
                positionSeconds = posSeconds,
                durationSeconds = durSeconds,
                paused = isPaused,
                audioOutput = AUDIO_OUTPUT_NAME,
                eofReached = isEnded,
                muted = muted,
                volume = volumePercent,
                streamError = lastStreamError
            )
        }
    }

    private fun requirePlayerOnMain(): ExoPlayer {
        return exoPlayer ?: throw IllegalStateException("ExoPlayer is not initialized")
    }

    private fun resolveMetadataForLoad(incoming: NowPlayingInfo?): NowPlayingInfo? {
        if (incoming != null) {
            currentMetadata = incoming
            metadataPendingForNextLoad = false
            return incoming
        }
        if (metadataPendingForNextLoad) {
            metadataPendingForNextLoad = false
            return currentMetadata
        }
        currentMetadata = null
        return null
    }

    private fun buildMediaMetadata(info: NowPlayingInfo?): MediaMetadata {
        val builder = MediaMetadata.Builder()
        if (info != null) {
            builder.setTitle(info.title)
            builder.setDisplayTitle(info.title)
            builder.setArtist(info.artist)
            if (!info.album.isNullOrBlank()) {
                builder.setAlbumTitle(info.album)
            }
            if (isAllowedArtworkUrl(info.artworkUrl)) {
                builder.setArtworkUri(Uri.parse(info.artworkUrl))
            }
        }
        return builder.build()
    }

    private fun applyVolumeOnMain(player: ExoPlayer) {
        player.volume = if (muted) 0f else (volumePercent / 100.0).toFloat().coerceIn(0f, 1f)
    }

    private fun applyFxOnMain(player: ExoPlayer, fx: AudioFxParams) {
        player.playbackParameters = PlaybackParameters(
            clampTempo(fx.tempo).toFloat(),
            clampPitch(fx.pitch).toFloat()
        )
        player.skipSilenceEnabled = fx.skipSilence
        fxProcessor.applyFx(
            eqEnabled = fx.eqEnabled,
            eqBands = fx.eqBands,
            normalize = fx.normalize
        )
    }

    private fun <T> runOnMainSync(block: () -> T): T {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return block()
        }
        val resultRef = AtomicReference<T?>()
        val errorRef = AtomicReference<Throwable?>()
        val latch = CountDownLatch(1)
        mainHandler.post {
            try {
                resultRef.set(block())
            } catch (t: Throwable) {
                errorRef.set(t)
            } finally {
                latch.countDown()
            }
        }
        val completed = latch.await(MAIN_LOOPER_TIMEOUT_MS, TimeUnit.MILLISECONDS)
        if (!completed) {
            throw IllegalStateException("Timed out waiting for Android audio main thread")
        }
        errorRef.get()?.let { throw it }
        @Suppress("UNCHECKED_CAST")
        return resultRef.get() as T
    }

    companion object {
        private const val TAG = "KokisPlaybackService"
        private const val MEDIA_SESSION_ID = "kokis_playback_session"
        private const val HTTP_CONNECT_TIMEOUT_MS = 15_000
        private const val HTTP_READ_TIMEOUT_MS = 15_000
        private const val MAIN_LOOPER_TIMEOUT_MS = 5_000L

        const val AUDIO_OUTPUT_NAME: String = "android-media3"
        const val ACTION_LOCAL_BIND: String = "com.thxrul.kokis.audio.ACTION_LOCAL_BIND"

        private val lock = Any()
        private var activeServiceRef: WeakReference<KokisPlaybackService>? = null
        private var remoteActionListenerRef: WeakReference<RemoteActionListener>? = null

        internal fun activeInstance(): KokisPlaybackService? = synchronized(lock) {
            activeServiceRef?.get()
        }

        private fun setActiveInstance(service: KokisPlaybackService) = synchronized(lock) {
            activeServiceRef = WeakReference(service)
        }

        private fun clearActiveInstance(service: KokisPlaybackService) = synchronized(lock) {
            if (activeServiceRef?.get() === service) {
                activeServiceRef = null
            }
        }

        internal fun setRemoteActionListener(listener: RemoteActionListener) = synchronized(lock) {
            remoteActionListenerRef = WeakReference(listener)
        }

        internal fun clearRemoteActionListener(listener: RemoteActionListener) = synchronized(lock) {
            if (remoteActionListenerRef?.get() === listener) {
                remoteActionListenerRef = null
            }
        }

        internal fun dispatchRemoteAction(action: String, positionSeconds: Double?) {
            val listener = synchronized(lock) { remoteActionListenerRef?.get() }
            listener?.onRemoteAction(action, positionSeconds)
        }
    }
}
