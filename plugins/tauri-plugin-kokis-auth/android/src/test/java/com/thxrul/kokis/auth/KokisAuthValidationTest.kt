package com.thxrul.kokis.auth

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class KokisAuthValidationTest {

    @Test
    fun allowedLoginUrlAcceptsAllowlistedAndRegionalGoogleHostsOnly() {
        val allowedUrls = listOf(
            "https://music.youtube.com/",
            "https://music.youtube.com:443/library",
            "https://www.youtube.com/",
            "https://youtube.com/",
            "https://m.youtube.com/",
            "https://accounts.youtube.com/accounts/SetSID?ssdc=1",
            "https://accounts.youtube.com/accounts/CheckConnection",
            "https://consent.youtube.com/",
            "https://accounts.google.com/ServiceLogin?continue=https%3A%2F%2Fmusic.youtube.com%2F",
            "https://myaccount.google.com/",
            "https://consent.google.com/",
            "https://gds.google.com/web/chip",
            "https://ogs.google.com/",
            "https://www.google.com/",
            "https://google.com/",
            "https://accounts.google.co.uk/accounts/SetOSID",
            "https://accounts.google.de/accounts/SetOSID",
            "https://accounts.google.com.br/accounts/SetOSID",
            "https://accounts.google.com.au/accounts/SetOSID",
            "https://accounts.google.co.jp/",
            "HTTPS://ACCOUNTS.GOOGLE.COM/v3/signin"
        )
        for (url in allowedUrls) {
            assertTrue("Expected allowed URL: $url", isAllowedLoginUrl(url))
        }

        val rejectedUrls = listOf(
            "",
            "   ",
            "http://music.youtube.com/",
            "http://accounts.youtube.com/accounts/SetSID",
            "http://accounts.google.com/ServiceLogin",
            "https://music.youtube.com.evil.invalid/",
            "https://accounts.google.com.evil.invalid/",
            "https://accounts.google.evil.invalid/",
            "https://accounts.google.invalid/",
            "https://accounts.google.com.a1/",
            "https://accounts.google.net.uk/",
            "https://accounts.google.co.uk.evil.com/",
            "https://accounts.google.com@evil.invalid/",
            "https://user:pass@accounts.google.com/",
            "https://user@music.youtube.com/",
            "https://accounts.google.com:444/",
            "https://music.youtube.com:8443/",
            "https://accounts.google.com:/",
            "file:///etc/passwd",
            "tauri://localhost",
            "javascript:alert(1)",
            "https://example.com/",
            "https://music.youtube.com/\r\nX-Inject: 1",
            "https://music.youtube.com/\\@evil.invalid"
        )
        for (url in rejectedUrls) {
            assertFalse("Expected rejected URL: $url", isAllowedLoginUrl(url))
        }
    }

    @Test
    fun allowedLoginStartUrlRestrictsToHttpsMusicYoutubeComOnly() {
        assertTrue(isAllowedLoginStartUrl("https://music.youtube.com/"))
        assertTrue(isAllowedLoginStartUrl("https://music.youtube.com"))
        assertTrue(isAllowedLoginStartUrl("https://music.youtube.com:443/"))
        assertTrue(isAllowedLoginStartUrl("https://music.youtube.com/library?hl=en"))
        assertTrue(isAllowedLoginStartUrl("HTTPS://MUSIC.YOUTUBE.COM/"))

        assertFalse(isAllowedLoginStartUrl("http://music.youtube.com/"))
        assertFalse(isAllowedLoginStartUrl("https://accounts.google.com/ServiceLogin"))
        assertFalse(isAllowedLoginStartUrl("https://www.youtube.com/"))
        assertFalse(isAllowedLoginStartUrl("https://m.youtube.com/"))
        assertFalse(isAllowedLoginStartUrl("https://music.youtube.com:8443/"))
        assertFalse(isAllowedLoginStartUrl("https://user@music.youtube.com/"))
        assertFalse(isAllowedLoginStartUrl("https://music.youtube.com.evil.com/"))
        assertFalse(isAllowedLoginStartUrl(""))
    }

    @Test
    fun validSecretKeyEnforcesAsciiCharsetAndLengthBounds() {
        assertTrue(isValidSecretKey("a"))
        assertTrue(isValidSecretKey("youtube.music_session-v1"))
        assertTrue(isValidSecretKey("A".repeat(MAX_SECRET_KEY_LEN)))

        assertFalse(isValidSecretKey(""))
        assertFalse(isValidSecretKey("A".repeat(MAX_SECRET_KEY_LEN + 1)))
        assertFalse(isValidSecretKey("bad key"))
        assertFalse(isValidSecretKey("bad/key"))
        assertFalse(isValidSecretKey("bad\\key"))
        assertFalse(isValidSecretKey("key:value"))
        assertFalse(isValidSecretKey("key\u0000"))
        assertFalse(isValidSecretKey("clé"))
    }

    @Test
    fun validSecretValueEnforcesUtf8ByteLimitAndRejectsNul() {
        assertTrue(isValidSecretValue(""))
        assertTrue(isValidSecretValue("SAPISID=abc; SID=def"))
        assertTrue(isValidSecretValue("x".repeat(MAX_SECRET_VALUE_BYTES)))

        assertFalse(isValidSecretValue("x".repeat(MAX_SECRET_VALUE_BYTES + 1)))
        // Multi-byte UTF-8: 4-byte emoji * 4097 = 16_388 bytes > 16_384 bytes
        assertFalse(isValidSecretValue("\uD83C\uDFB5".repeat(4097)))
        assertFalse(isValidSecretValue("secret\u0000tail"))
    }

    @Test
    fun parseCookieHeaderSplitsPairsSafelyAndRejectsControlCharsAndEmptyNames() {
        assertEquals(emptyList<Pair<String, String>>(), parseCookieHeader(null))
        assertEquals(emptyList<Pair<String, String>>(), parseCookieHeader(""))
        assertEquals(emptyList<Pair<String, String>>(), parseCookieHeader("   "))

        val parsed = parseCookieHeader(
            "SAPISID=abc=def==; __Secure-3PSID=sid_val; =empty_name; malformed; " +
                "BAD\nNAME=1; GOOD_EMPTY=; BAD_VAL=ok\r\n; SAPISID=duplicate_ignored; LOGIN_INFO=info123"
        )
        assertEquals(
            listOf(
                "SAPISID" to "abc=def==",
                "__Secure-3PSID" to "sid_val",
                "GOOD_EMPTY" to "",
                "LOGIN_INFO" to "info123"
            ),
            parsed
        )
    }

    @Test
    fun hasSettledSessionCookiesRequiresSigningIdentityAndSettledCookies() {
        assertTrue(
            hasSettledSessionCookies(
                listOf(
                    "SAPISID" to "sig",
                    "__Secure-3PSID" to "sid",
                    "LOGIN_INFO" to "info"
                )
            )
        )
        assertTrue(
            hasSettledSessionCookies(
                listOf(
                    "__Secure-1PAPISID" to "sig",
                    "SID" to "sid",
                    "__Secure-1PSIDTS" to "ts"
                )
            )
        )
        assertTrue(
            hasSettledSessionCookies(
                listOf(
                    "__Secure-3PAPISID" to "sig",
                    "__Secure-1PSID" to "sid",
                    "SIDCC" to "cc"
                )
            )
        )
        assertTrue(
            hasSettledSessionCookies(
                listOf(
                    "SAPISID" to "sig",
                    "SID" to "sid",
                    "__Secure-3PSIDTS" to "ts3"
                )
            )
        )

        // Missing settled cookie
        assertFalse(
            hasSettledSessionCookies(
                listOf(
                    "SAPISID" to "sig",
                    "__Secure-3PSID" to "sid"
                )
            )
        )
        // Missing identity cookie
        assertFalse(
            hasSettledSessionCookies(
                listOf(
                    "SAPISID" to "sig",
                    "LOGIN_INFO" to "info"
                )
            )
        )
        // Missing signing cookie
        assertFalse(
            hasSettledSessionCookies(
                listOf(
                    "SID" to "sid",
                    "LOGIN_INFO" to "info"
                )
            )
        )
        // Empty settled cookie value does not count
        assertFalse(
            hasSettledSessionCookies(
                listOf(
                    "SAPISID" to "sig",
                    "SID" to "sid",
                    "LOGIN_INFO" to ""
                )
            )
        )
    }

    @Test
    fun sanitizeExportFilenameRejectsTraversalSeparatorsControlCharsAndOversizedNames() {
        assertEquals("track.m4a", sanitizeExportFilename("track.m4a"))
        assertEquals("Artist - Song (Live).mp3", sanitizeExportFilename("  Artist - Song (Live).mp3  "))
        assertEquals("a".repeat(255), sanitizeExportFilename("a".repeat(255)))

        assertNull(sanitizeExportFilename(""))
        assertNull(sanitizeExportFilename("   "))
        assertNull(sanitizeExportFilename("."))
        assertNull(sanitizeExportFilename(".."))
        assertNull(sanitizeExportFilename("../secret.m4a"))
        assertNull(sanitizeExportFilename("foo..bar.m4a"))
        assertNull(sanitizeExportFilename("sub/track.m4a"))
        assertNull(sanitizeExportFilename("sub\\track.m4a"))
        assertNull(sanitizeExportFilename("track\u0000.m4a"))
        assertNull(sanitizeExportFilename("track\n.m4a"))
        assertNull(sanitizeExportFilename("track\u007F.m4a"))
        assertNull(sanitizeExportFilename("a".repeat(256)))
        // 86 * 3-byte CJK chars = 258 UTF-8 bytes > 255
        assertNull(sanitizeExportFilename("曲".repeat(86)))
    }

    @Test
    fun exportSourcePathAndMimeTypeValidation() {
        assertTrue(isValidExportSourcePath("/data/user/0/com.thxrul.kokis.mobile/files/exports/track.m4a"))
        assertFalse(isValidExportSourcePath(""))
        assertFalse(isValidExportSourcePath("relative/track.m4a"))
        assertFalse(isValidExportSourcePath("/data/user/0/../secret.m4a"))
        assertFalse(isValidExportSourcePath("/data/user/0/track\\name.m4a"))
        assertFalse(isValidExportSourcePath("/data/user/0/track\u0000.m4a"))

        assertEquals("audio/mp4", sanitizeMimeType("audio/mp4"))
        assertEquals("audio/webm", sanitizeMimeType("AUDIO/WEBM"))
        assertEquals("application/octet-stream", sanitizeMimeType(""))
        assertEquals("application/octet-stream", sanitizeMimeType("invalid-mime"))
        assertEquals("application/octet-stream", sanitizeMimeType("audio/mp4; evil=1"))
    }
}
