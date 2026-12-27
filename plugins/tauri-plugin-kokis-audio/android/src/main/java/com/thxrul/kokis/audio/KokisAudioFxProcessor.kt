package com.thxrul.kokis.audio

import android.media.audiofx.DynamicsProcessing
import android.os.Build
import android.util.Log
import androidx.annotation.RequiresApi

/**
 * Manages Android API 28+ [DynamicsProcessing] for Kokis's 10-band Pre-EQ and loudness limiter.
 *
 * Gracefully degrades on Android 7.0-8.1 (API 24-27) and on emulators/devices lacking
 * `DynamicsProcessing` audio effects support without interrupting playback.
 */
internal class KokisAudioFxProcessor {
    private var processor: DynamicsProcessing? = null
    private var currentSessionId: Int = 0
    private var eqEnabled: Boolean = false
    private var eqBands: FloatArray = FloatArray(EQ_BAND_COUNT)
    private var normalize: Boolean = false

    @Synchronized
    fun attachToAudioSession(audioSessionId: Int) {
        if (audioSessionId <= 0) {
            releaseInternal()
            currentSessionId = 0
            return
        }

        if (audioSessionId == currentSessionId && processor != null) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                applyToProcessorApi28()
            }
            return
        }

        releaseInternal()
        currentSessionId = audioSessionId

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && (eqEnabled || normalize)) {
            createAndApplyApi28(audioSessionId)
        }
    }

    @Synchronized
    fun applyFx(eqEnabled: Boolean, eqBands: List<Float>, normalize: Boolean) {
        this.eqEnabled = eqEnabled
        this.eqBands = sanitizeEqBands(eqBands)
        this.normalize = normalize

        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P || currentSessionId <= 0) {
            return
        }

        if (!this.eqEnabled && !this.normalize) {
            disableProcessorApi28()
            return
        }

        if (processor == null) {
            createAndApplyApi28(currentSessionId)
        } else {
            applyToProcessorApi28()
        }
    }

    @Synchronized
    fun release() {
        releaseInternal()
        currentSessionId = 0
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun createAndApplyApi28(audioSessionId: Int) {
        try {
            val config = DynamicsProcessing.Config.Builder(
                DynamicsProcessing.VARIANT_FAVOR_FREQUENCY_RESOLUTION,
                CHANNEL_COUNT,
                /* preEqInUse = */ true,
                /* preEqBandCount = */ EQ_BAND_COUNT,
                /* mbcInUse = */ false,
                /* mbcBandCount = */ 0,
                /* postEqInUse = */ false,
                /* postEqBandCount = */ 0,
                /* limiterInUse = */ true
            ).build()

            processor = DynamicsProcessing(/* priority = */ 0, audioSessionId, config)
            applyToProcessorApi28()
        } catch (ex: UnsupportedOperationException) {
            Log.w(TAG, "DynamicsProcessing unsupported on this device; bypassing FX", ex)
            releaseInternal()
        } catch (ex: RuntimeException) {
            Log.w(TAG, "Failed to initialize DynamicsProcessing on session $audioSessionId", ex)
            releaseInternal()
        }
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun applyToProcessorApi28() {
        val dp = processor ?: return
        try {
            val eq = DynamicsProcessing.Eq(
                /* inUse = */ true,
                /* enabled = */ eqEnabled,
                /* bandCount = */ EQ_BAND_COUNT
            )
            for (bandIndex in 0 until EQ_BAND_COUNT) {
                val gainDb = if (eqEnabled) eqBands[bandIndex] else 0f
                val band = DynamicsProcessing.EqBand(
                    /* enabled = */ eqEnabled,
                    /* cutoffFrequency = */ EQ_CENTER_FREQS_HZ[bandIndex],
                    /* gain = */ gainDb
                )
                eq.setBand(bandIndex, band)
            }
            dp.setPreEqAllChannelsTo(eq)

            val limiter = if (normalize) {
                DynamicsProcessing.Limiter(
                    /* inUse = */ true,
                    /* enabled = */ true,
                    /* linkGroup = */ 0,
                    /* attackTime = */ LIMITER_ATTACK_MS,
                    /* releaseTime = */ LIMITER_RELEASE_MS,
                    /* ratio = */ LIMITER_RATIO,
                    /* threshold = */ LIMITER_THRESHOLD_DB,
                    /* postGain = */ LIMITER_POST_GAIN_DB
                )
            } else {
                DynamicsProcessing.Limiter(
                    /* inUse = */ true,
                    /* enabled = */ false,
                    /* linkGroup = */ 0,
                    /* attackTime = */ LIMITER_ATTACK_MS,
                    /* releaseTime = */ LIMITER_RELEASE_MS,
                    /* ratio = */ 1f,
                    /* threshold = */ 0f,
                    /* postGain = */ 0f
                )
            }
            dp.setLimiterAllChannelsTo(limiter)

            dp.enabled = eqEnabled || normalize
        } catch (ex: UnsupportedOperationException) {
            Log.w(TAG, "DynamicsProcessing update unsupported; releasing effect", ex)
            releaseInternal()
        } catch (ex: RuntimeException) {
            Log.w(TAG, "DynamicsProcessing update failed; releasing effect", ex)
            releaseInternal()
        }
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun disableProcessorApi28() {
        val dp = processor ?: return
        try {
            val bypassedEq = DynamicsProcessing.Eq(true, false, EQ_BAND_COUNT)
            for (bandIndex in 0 until EQ_BAND_COUNT) {
                bypassedEq.setBand(
                    bandIndex,
                    DynamicsProcessing.EqBand(false, EQ_CENTER_FREQS_HZ[bandIndex], 0f)
                )
            }
            dp.setPreEqAllChannelsTo(bypassedEq)
            dp.setLimiterAllChannelsTo(
                DynamicsProcessing.Limiter(
                    true,
                    false,
                    0,
                    LIMITER_ATTACK_MS,
                    LIMITER_RELEASE_MS,
                    1f,
                    0f,
                    0f
                )
            )
            dp.enabled = false
        } catch (ex: RuntimeException) {
            Log.w(TAG, "Failed to disable DynamicsProcessing; releasing effect", ex)
            releaseInternal()
        }
    }

    private fun releaseInternal() {
        val existing = processor ?: return
        processor = null
        try {
            existing.enabled = false
        } catch (_: Throwable) {
            // Best-effort disable before release.
        }
        try {
            existing.release()
        } catch (_: Throwable) {
            // Best-effort native AudioEffect release.
        }
    }

    companion object {
        private const val TAG = "KokisAudioFx"
        private const val CHANNEL_COUNT = 2
        private const val LIMITER_ATTACK_MS = 2f
        private const val LIMITER_RELEASE_MS = 80f
        private const val LIMITER_RATIO = 4f
        private const val LIMITER_THRESHOLD_DB = -6f
        private const val LIMITER_POST_GAIN_DB = 3f
    }
}
