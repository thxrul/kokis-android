package com.thxrul.kokis.audio

import java.net.URI
import java.net.URISyntaxException

/** Exact 10-band EQ center frequencies shared with Rust (`EQ_FREQUENCIES_HZ`). */
val EQ_CENTER_FREQS_HZ: FloatArray = floatArrayOf(
    31f,
    62f,
    125f,
    250f,
    500f,
    1000f,
    2000f,
    4000f,
    8000f,
    16000f
)

const val EQ_BAND_COUNT: Int = 10
const val EQ_MIN_DB: Float = -12f
const val EQ_MAX_DB: Float = 12f
const val TEMPO_MIN: Double = 0.5
const val TEMPO_MAX: Double = 2.0
const val PITCH_MIN: Double = 0.5
const val PITCH_MAX: Double = 2.0
const val VOLUME_MIN: Double = 0.0
const val VOLUME_MAX: Double = 100.0

private const val MAX_URL_LENGTH: Int = 2048
private const val LOOPBACK_PREFIX: String = "http://127.0.0.1:"
private const val STREAM_PATH_PREFIX: String = "/stream/"

/** Exact 9-host HTTPS allowlist for remote album artwork matching CSP and Rust validation. */
val ALLOWED_ARTWORK_HOSTS: Set<String> = setOf(
    "lh3.googleusercontent.com",
    "i.ytimg.com",
    "is1-ssl.mzstatic.com",
    "is2-ssl.mzstatic.com",
    "is3-ssl.mzstatic.com",
    "is4-ssl.mzstatic.com",
    "is5-ssl.mzstatic.com",
    "cdn-images.dzcdn.net",
    "e-cdns-images.dzcdn.net"
)

private fun containsForbiddenUrlChars(raw: String): Boolean {
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F || ch == '\\' || ch.isWhitespace()) {
            return true
        }
    }
    return false
}

private fun isSafeStreamSegmentChar(ch: Char): Boolean {
    return (ch in 'a'..'z') ||
        (ch in 'A'..'Z') ||
        (ch in '0'..'9') ||
        ch == '-' ||
        ch == '_'
}

/**
 * Strictly validates that [raw] targets Rust's local `LoopbackStreamProxy`:
 * `http://127.0.0.1:<port>/stream/<token>/<seq>`
 *
 * Rejects non-loopback hosts, HTTPS or other schemes, userinfo, missing/invalid ports,
 * query/fragment suffixes, control/whitespace characters, percent-encoding, and path traversal.
 */
fun isAllowedLoopbackUrl(raw: String): Boolean {
    if (raw.isEmpty() || raw.length > MAX_URL_LENGTH) return false
    if (containsForbiddenUrlChars(raw)) return false
    if (!raw.startsWith(LOOPBACK_PREFIX)) return false

    val uri = try {
        URI(raw)
    } catch (_: URISyntaxException) {
        return false
    }

    if (uri.scheme != "http") return false
    if (uri.rawUserInfo != null) return false
    if (uri.host != "127.0.0.1") return false
    val port = uri.port
    if (port !in 1..65535) return false
    if (uri.rawAuthority != "127.0.0.1:$port") return false
    if (uri.rawQuery != null || uri.rawFragment != null) return false

    val rawPath = uri.rawPath ?: return false
    if (!rawPath.startsWith(STREAM_PATH_PREFIX) || rawPath.length <= STREAM_PATH_PREFIX.length) {
        return false
    }

    val remainder = rawPath.removePrefix(STREAM_PATH_PREFIX)
    val segments = remainder.split('/')
    if (segments.isEmpty()) return false
    for (segment in segments) {
        if (segment.isEmpty() || segment == "." || segment == "..") return false
        for (ch in segment) {
            if (!isSafeStreamSegmentChar(ch)) return false
        }
    }

    return true
}

/**
 * Validates that [raw] is a well-formed HTTPS artwork URL on one of the 9 allowlisted CDN hosts.
 */
fun isAllowedArtworkUrl(raw: String?): Boolean {
    if (raw.isNullOrBlank() || raw.length > MAX_URL_LENGTH) return false
    if (containsForbiddenUrlChars(raw)) return false

    val uri = try {
        URI(raw)
    } catch (_: URISyntaxException) {
        return false
    }

    if (!uri.scheme.equals("https", ignoreCase = true)) return false
    if (uri.rawUserInfo != null) return false
    val port = uri.port
    if (port != -1 && port != 443) return false

    val host = uri.host?.lowercase() ?: return false
    if (host !in ALLOWED_ARTWORK_HOSTS) return false

    val rawPath = uri.rawPath
    if (rawPath.isNullOrEmpty() || !rawPath.startsWith("/")) return false

    return true
}

/**
 * Validates a local audio file path before opening it in ExoPlayer.
 * Requires an absolute path with no control characters, NUL bytes, or `..` traversal segments.
 */
fun isValidLocalFilePath(raw: String): Boolean {
    if (raw.isBlank() || raw.length > 4096) return false
    if (!raw.startsWith("/")) return false
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F) return false
    }
    val segments = raw.split('/')
    for (segment in segments) {
        if (segment == "..") return false
    }
    return true
}

/**
 * Sanitizes incoming EQ gains into an exact 10-band array clamped to `[-12f, +12f]`.
 * Non-finite (`NaN`, `Infinity`) values and missing trailing bands default to `0f`.
 */
fun sanitizeEqBands(bands: List<Float>): FloatArray {
    val sanitized = FloatArray(EQ_BAND_COUNT)
    for (i in 0 until EQ_BAND_COUNT) {
        val raw = bands.getOrNull(i) ?: 0f
        sanitized[i] = if (raw.isFinite()) raw.coerceIn(EQ_MIN_DB, EQ_MAX_DB) else 0f
    }
    return sanitized
}

/** Clamps playback tempo to `[0.5, 2.0]`, falling back to `1.0` for non-finite values. */
fun clampTempo(value: Double): Double {
    return if (value.isFinite()) value.coerceIn(TEMPO_MIN, TEMPO_MAX) else 1.0
}

/** Clamps playback pitch to `[0.5, 2.0]`, falling back to `1.0` for non-finite values. */
fun clampPitch(value: Double): Double {
    return if (value.isFinite()) value.coerceIn(PITCH_MIN, PITCH_MAX) else 1.0
}

/** Clamps percentage volume to `[0.0, 100.0]`, falling back to `100.0` for non-finite values. */
fun clampVolume(value: Double): Double {
    return if (value.isFinite()) value.coerceIn(VOLUME_MIN, VOLUME_MAX) else VOLUME_MAX
}
