package com.thxrul.kokis.audio

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class KokisAudioValidationTest {

    @Test
    fun allowedLoopbackUrlAcceptsValidProxyStreams() {
        assertTrue(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/0123456789abcdef0123456789abcdef/1"))
        assertTrue(isAllowedLoopbackUrl("http://127.0.0.1:1/stream/abc/0"))
        assertTrue(isAllowedLoopbackUrl("http://127.0.0.1:65535/stream/token_A-12/42"))
    }

    @Test
    fun allowedLoopbackUrlRejectsUnsafeAndNonLoopbackUrls() {
        // Non-HTTP schemes
        assertFalse(isAllowedLoopbackUrl("https://127.0.0.1:12345/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("file:///data/local/tmp/audio.mp3"))
        assertFalse(isAllowedLoopbackUrl("javascript:alert(1)"))

        // Non-loopback or non-canonical hosts
        assertFalse(isAllowedLoopbackUrl("http://localhost:12345/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://0.0.0.0:12345/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://[::1]:12345/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://example.com:12345/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1.evil.com:12345/stream/abc/1"))

        // Missing or out-of-range port
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:0/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:65536/stream/abc/1"))

        // Userinfo injection
        assertFalse(isAllowedLoopbackUrl("http://user:pass@127.0.0.1:12345/stream/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345@evil.com/stream/abc/1"))

        // Path prefix & traversal attacks
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/other/abc/1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc/../secret"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/./abc"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc/%2e%2e/secret"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc//1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc/1?foo=bar"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc/1#frag"))

        // Control chars, whitespace, backslash
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc/1\r\nX-Inject: 1"))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc/1 "))
        assertFalse(isAllowedLoopbackUrl("http://127.0.0.1:12345/stream/abc\\1"))
        assertFalse(isAllowedLoopbackUrl(""))
    }

    @Test
    fun allowedArtworkUrlEnforcesExactNineHostHttpsAllowlist() {
        val allowedHosts = listOf(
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
        assertEquals(9, ALLOWED_ARTWORK_HOSTS.size)
        for (host in allowedHosts) {
            assertTrue("Expected $host to be allowed", isAllowedArtworkUrl("https://$host/image/cover.jpg"))
        }
        assertTrue(isAllowedArtworkUrl("HTTPS://I.YTIMG.COM:443/vi/abc/hqdefault.jpg"))

        // Rejected cases
        assertFalse(isAllowedArtworkUrl(null))
        assertFalse(isAllowedArtworkUrl(""))
        assertFalse(isAllowedArtworkUrl("   "))
        assertFalse(isAllowedArtworkUrl("http://i.ytimg.com/vi/abc/hqdefault.jpg"))
        assertFalse(isAllowedArtworkUrl("https://i.ytimg.com:8443/vi/abc/hqdefault.jpg"))
        assertFalse(isAllowedArtworkUrl("https://is6-ssl.mzstatic.com/image/thumb.jpg"))
        assertFalse(isAllowedArtworkUrl("https://evil.example.com/art.png"))
        assertFalse(isAllowedArtworkUrl("https://i.ytimg.com.evil.com/art.png"))
        assertFalse(isAllowedArtworkUrl("https://user@i.ytimg.com/art.png"))
        assertFalse(isAllowedArtworkUrl("https://127.0.0.1/art.png"))
        assertFalse(isAllowedArtworkUrl("https://i.ytimg.com/art.png\n"))
    }

    @Test
    fun sanitizeEqBandsClampsPadsAndReplacesNonFiniteValues() {
        assertArrayEquals(
            floatArrayOf(31f, 62f, 125f, 250f, 500f, 1000f, 2000f, 4000f, 8000f, 16000f),
            EQ_CENTER_FREQS_HZ,
            0.0f
        )

        val input = listOf(
            -25f,
            -12f,
            -3.5f,
            0f,
            Float.NaN,
            Float.POSITIVE_INFINITY,
            Float.NEGATIVE_INFINITY,
            6.25f,
            12f,
            99f,
            5f // extra 11th band must be ignored
        )
        val expected = floatArrayOf(-12f, -12f, -3.5f, 0f, 0f, 0f, 0f, 6.25f, 12f, 12f)
        assertArrayEquals(expected, sanitizeEqBands(input), 0.0001f)

        val shortInput = listOf(4f, -4f)
        val paddedExpected = floatArrayOf(4f, -4f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
        assertArrayEquals(paddedExpected, sanitizeEqBands(shortInput), 0.0001f)
    }

    @Test
    fun clampTempoPitchAndVolumeEnforceBoundsAndRejectNonFinite() {
        assertEquals(0.5, clampTempo(0.1), 0.0001)
        assertEquals(1.25, clampTempo(1.25), 0.0001)
        assertEquals(2.0, clampTempo(5.0), 0.0001)
        assertEquals(1.0, clampTempo(Double.NaN), 0.0001)
        assertEquals(1.0, clampTempo(Double.POSITIVE_INFINITY), 0.0001)

        assertEquals(0.5, clampPitch(-2.0), 0.0001)
        assertEquals(0.9, clampPitch(0.9), 0.0001)
        assertEquals(2.0, clampPitch(3.5), 0.0001)
        assertEquals(1.0, clampPitch(Double.NEGATIVE_INFINITY), 0.0001)

        assertEquals(0.0, clampVolume(-10.0), 0.0001)
        assertEquals(65.5, clampVolume(65.5), 0.0001)
        assertEquals(100.0, clampVolume(150.0), 0.0001)
        assertEquals(100.0, clampVolume(Double.NaN), 0.0001)
    }

    @Test
    fun localFilePathValidationRejectsTraversalAndControlChars() {
        assertTrue(isValidLocalFilePath("/data/user/0/com.thxrul.kokis.mobile/cache/track.m4a"))
        assertFalse(isValidLocalFilePath(""))
        assertFalse(isValidLocalFilePath("relative/track.m4a"))
        assertFalse(isValidLocalFilePath("/data/user/0/../secret.m4a"))
        assertFalse(isValidLocalFilePath("/data/user/0/track\u0000.m4a"))
        assertFalse(isValidLocalFilePath("/data/user/0/track\n.m4a"))
    }
}
