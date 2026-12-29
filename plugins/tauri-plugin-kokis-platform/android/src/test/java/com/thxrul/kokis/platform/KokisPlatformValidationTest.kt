package com.thxrul.kokis.platform

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class KokisPlatformValidationTest {

    @Test
    fun validHapticStyleAcceptsSevenStylesAndRejectsInvalidOnes() {
        val valid = listOf(
            "selection",
            "light",
            "medium",
            "heavy",
            "success",
            "warning",
            "error"
        )
        assertEquals(7, VALID_HAPTIC_STYLES.size)
        for (style in valid) {
            assertTrue("Expected valid haptic style: $style", isValidHapticStyle(style))
        }

        val invalid = listOf(
            "",
            " ",
            "SELECTION",
            "Light",
            "vibrate",
            "rigid",
            "soft",
            "selection ",
            "error\n"
        )
        for (style in invalid) {
            assertFalse("Expected invalid haptic style: $style", isValidHapticStyle(style))
        }
    }

    @Test
    fun validGlassStyleAndBottomInsetEnforceAllowlistAndBounds() {
        assertEquals(3, VALID_GLASS_STYLES.size)
        assertTrue(isValidGlassStyle("regular"))
        assertTrue(isValidGlassStyle("clear"))
        assertTrue(isValidGlassStyle("off"))

        assertFalse(isValidGlassStyle(""))
        assertFalse(isValidGlassStyle("REGULAR"))
        assertFalse(isValidGlassStyle("frosted"))
        assertFalse(isValidGlassStyle("ultraThin"))

        assertTrue(isValidGlassBottomInset(0.0))
        assertTrue(isValidGlassBottomInset(64.5))
        assertTrue(isValidGlassBottomInset(400.0))

        assertFalse(isValidGlassBottomInset(-0.01))
        assertFalse(isValidGlassBottomInset(400.01))
        assertFalse(isValidGlassBottomInset(Double.NaN))
        assertFalse(isValidGlassBottomInset(Double.POSITIVE_INFINITY))
        assertFalse(isValidGlassBottomInset(Double.NEGATIVE_INFINITY))
    }

    @Test
    fun allowedShareUrlAcceptsYoutubeHostsAndStrictlyRejectsGooglevideoAndUnsafeUrls() {
        val allowed = listOf(
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com:443/playlist?list=PL12345",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RD1",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?si=abc123",
            "HTTPS://MUSIC.YOUTUBE.COM/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com/"
        )
        for (url in allowed) {
            assertTrue("Expected allowed share URL: $url", isAllowedShareUrl(url))
        }

        val rejected = listOf(
            "",
            "   ",
            // Strictly reject googlevideo.com direct stream URLs
            "https://googlevideo.com/videoplayback?id=123",
            "https://rr1---sn-4g5e6nzz.googlevideo.com/videoplayback?expire=999999",
            "https://manifest.googlevideo.com/api/manifest/hls_variant",
            // Reject non-HTTPS
            "http://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "http://youtu.be/dQw4w9WgXcQ",
            // Reject userinfo / credential spoofing
            "https://user:pass@music.youtube.com/watch?v=abc",
            "https://user@youtu.be/abc",
            "https://music.youtube.com@evil.invalid/watch?v=abc",
            "https://googlevideo.com@music.youtube.com/watch?v=abc",
            // Reject non-443 or empty ports
            "https://music.youtube.com:8443/watch?v=abc",
            "https://youtu.be:444/abc",
            "https://music.youtube.com:/watch?v=abc",
            // Reject unlisted or lookalike hosts
            "https://music.youtube.com.evil.invalid/watch?v=abc",
            "https://evil-youtu.be/abc",
            "https://m.youtube.com/watch?v=abc",
            "https://youtube.com/watch?v=abc",
            "https://example.com/watch?v=abc",
            // Reject dangerous schemes and forbidden characters
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://music.youtube.com/watch?v=abc\r\nX-Inject: 1",
            "https://music.youtube.com/watch?v=abc\u0000",
            "https://music.youtube.com/watch?v=abc def",
            "https://music.youtube.com/\\@evil.invalid",
            // Reject URL > 1024 bytes
            "https://music.youtube.com/watch?v=" + "a".repeat(MAX_SHARE_URL_LENGTH)
        )
        for (url in rejected) {
            assertFalse("Expected rejected share URL: $url", isAllowedShareUrl(url))
        }
    }

    @Test
    fun shareTextValidationEnforcesBoundsAndRejectsControlChars() {
        assertTrue(isValidShareText("Midnight City", MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        assertTrue(isValidShareText("a".repeat(MAX_SHARE_TITLE_CHARS), MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        assertTrue(isValidShareText("", MAX_SHARE_ARTIST_CHARS, allowEmpty = true))
        assertTrue(isValidShareText("M83", MAX_SHARE_ARTIST_CHARS, allowEmpty = true))

        assertFalse(isValidShareText("", MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        assertFalse(isValidShareText("   ", MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        assertFalse(isValidShareText("a".repeat(MAX_SHARE_TITLE_CHARS + 1), MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        // 86 * 3-byte CJK chars = 258 UTF-8 bytes > 256
        assertFalse(isValidShareText("曲".repeat(86), MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        assertFalse(isValidShareText("Bad\nTitle", MAX_SHARE_TITLE_CHARS, allowEmpty = false))
        assertFalse(isValidShareText("Bad\u0000Artist", MAX_SHARE_ARTIST_CHARS, allowEmpty = true))
        assertFalse(isValidShareText("Bad\u007FArtist", MAX_SHARE_ARTIST_CHARS, allowEmpty = true))
    }

    @Test
    fun allowedArtworkUrlEnforcesExactNineHostHttpsAllowlist() {
        assertEquals(9, ALLOWED_ARTWORK_HOSTS.size)
        val allowed = listOf(
            "https://lh3.googleusercontent.com/abc123=w544-h544-l90-rj",
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/600x600bb.jpg",
            "https://is2-ssl.mzstatic.com/image/thumb/Music/600x600bb.jpg",
            "https://is3-ssl.mzstatic.com/image/thumb/Music/600x600bb.jpg",
            "https://is4-ssl.mzstatic.com/image/thumb/Music/600x600bb.jpg",
            "https://is5-ssl.mzstatic.com/image/thumb/Music/600x600bb.jpg",
            "https://cdn-images.dzcdn.net/images/cover/abc/500x500-000000-80-0-0.jpg",
            "https://e-cdns-images.dzcdn.net/images/cover/abc/500x500.jpg",
            "HTTPS://I.YTIMG.COM:443/vi/abc/maxresdefault.jpg"
        )
        for (url in allowed) {
            assertTrue("Expected allowed artwork URL: $url", isAllowedArtworkUrl(url))
        }

        val rejected = listOf(
            null,
            "",
            "   ",
            "http://i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://i.ytimg.com",
            "https://i.ytimg.com:8443/vi/abc/hqdefault.jpg",
            "https://i.ytimg.com:/vi/abc/hqdefault.jpg",
            "https://i.ytimg.com/vi/abc/hqdefault.jpg#frag",
            "https://user@i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://is0-ssl.mzstatic.com/image/a.jpg",
            "https://is6-ssl.mzstatic.com/image/a.jpg",
            "https://googlevideo.com/cover.jpg",
            "https://i.ytimg.com.evil.invalid/vi/abc/hqdefault.jpg",
            "https://example.com/cover.jpg",
            "https://i.ytimg.com/vi/abc\n/hqdefault.jpg",
            "https://i.ytimg.com/" + "a".repeat(MAX_ARTWORK_URL_LENGTH)
        )
        for (url in rejected) {
            assertFalse("Expected rejected artwork URL: $url", isAllowedArtworkUrl(url))
        }
    }

    @Test
    fun formatRgbHexMasksAlphaAndReturnsLowercaseSixDigitHex() {
        assertEquals("#6750a4", formatRgbHex(0xFF6750A4.toInt()))
        assertEquals("#000000", formatRgbHex(0x00000000))
        assertEquals("#000000", formatRgbHex(0xFF000000.toInt()))
        assertEquals("#ffffff", formatRgbHex(0xFFFFFFFF.toInt()))
        assertEquals("#010203", formatRgbHex(0x80010203.toInt()))
        assertEquals("#00000f", formatRgbHex(0x0000000F))
    }

    @Test
    fun clampDynamicTypeScaleClampsRangeAndDefaultsNonFiniteValues() {
        assertEquals(0.75f, clampDynamicTypeScale(0.25f), 0.0f)
        assertEquals(0.75f, clampDynamicTypeScale(0.75f), 0.0f)
        assertEquals(1.0f, clampDynamicTypeScale(1.0f), 0.0f)
        assertEquals(1.35f, clampDynamicTypeScale(1.35f), 0.0f)
        assertEquals(2.0f, clampDynamicTypeScale(2.0f), 0.0f)
        assertEquals(2.0f, clampDynamicTypeScale(3.5f), 0.0f)

        assertEquals(1.0f, clampDynamicTypeScale(Float.NaN), 0.0f)
        assertEquals(1.0f, clampDynamicTypeScale(Float.POSITIVE_INFINITY), 0.0f)
        assertEquals(1.0f, clampDynamicTypeScale(Float.NEGATIVE_INFINITY), 0.0f)
    }

    @Test
    fun sanitizeTextStripsControlCharsAndCapsLengthWithoutSplittingSurrogates() {
        assertEquals("Hello World", sanitizeText("  \u0000Hello\n World\r\t\u007F\u0085  ", 64))
        assertEquals("abcde", sanitizeText("abcdefghij", 5))
        assertEquals("", sanitizeText("anything", 0))
        assertEquals("", sanitizeText("\u0000\n\r", 10))

        // Emoji (surrogate pair = 2 UTF-16 chars) right at maxChars boundary must not leave a lone high surrogate.
        val withEmoji = "ab\uD83C\uDFB5cd"
        assertEquals("ab", sanitizeText(withEmoji, 3))
        assertEquals("ab\uD83C\uDFB5", sanitizeText(withEmoji, 4))
    }

    @Test
    fun validAutomotiveIdEnforcesAsciiCharsetAndLengthBounds() {
        assertTrue(isValidAutomotiveId("a"))
        assertTrue(isValidAutomotiveId("recent_tracks-01"))
        assertTrue(isValidAutomotiveId("A".repeat(MAX_AUTOMOTIVE_ID_LENGTH)))

        assertFalse(isValidAutomotiveId(""))
        assertFalse(isValidAutomotiveId("A".repeat(MAX_AUTOMOTIVE_ID_LENGTH + 1)))
        assertFalse(isValidAutomotiveId("section:recent"))
        assertFalse(isValidAutomotiveId("bad id"))
        assertFalse(isValidAutomotiveId("bad/id"))
        assertFalse(isValidAutomotiveId("bad.id"))
        assertFalse(isValidAutomotiveId(".."))
        assertFalse(isValidAutomotiveId("id\u0000"))
        assertFalse(isValidAutomotiveId("título"))
    }

    @Test
    fun sanitizeAutomotiveSectionsEnforcesBoundsControlCharStrippingAndValidation() {
        val mixedItems = mutableListOf<AutomotiveItemData>()
        // Invalid ID item
        mixedItems.add(
            AutomotiveItemData(
                id = "bad:id",
                title = "Dropped Bad ID",
                subtitle = "Artist",
                kind = "track",
                artworkUrl = "https://i.ytimg.com/vi/abc/hqdefault.jpg"
            )
        )
        // Invalid kind item
        mixedItems.add(
            AutomotiveItemData(
                id = "item_bad_kind",
                title = "Dropped Bad Kind",
                subtitle = "Artist",
                kind = "podcast",
                artworkUrl = "https://i.ytimg.com/vi/abc/hqdefault.jpg"
            )
        )
        // Blank title after control-char stripping (dropped)
        mixedItems.add(
            AutomotiveItemData(
                id = "item_blank_title",
                title = " \u0000\n\r ",
                subtitle = "Artist",
                kind = "track",
                artworkUrl = null
            )
        )
        // 55 valid items (should cap at 50)
        for (i in 1..55) {
            val kind = when (i % 3) {
                0 -> "album"
                1 -> "track"
                else -> "playlist"
            }
            val art = when (i) {
                1 -> "https://i.ytimg.com/vi/track1/hqdefault.jpg"
                2 -> "https://googlevideo.com/evil.jpg"
                3 -> "http://i.ytimg.com/vi/insecure/hqdefault.jpg"
                else -> null
            }
            mixedItems.add(
                AutomotiveItemData(
                    id = "item_$i",
                    title = "  Song\n#$i\u0000  ",
                    subtitle = "Artist\r\t$i",
                    kind = kind,
                    artworkUrl = art
                )
            )
        }

        val inputSections = mutableListOf<AutomotiveSectionData>()
        // Invalid section ID (dropped)
        inputSections.add(AutomotiveSectionData(id = "invalid/sec", title = "Bad", items = emptyList()))
        // Blank section title (dropped)
        inputSections.add(AutomotiveSectionData(id = "blank_title_sec", title = " \n\u0000 ", items = emptyList()))
        // First valid section with mixed items
        inputSections.add(AutomotiveSectionData(id = "sec_1", title = "Recent\n\u0000Plays", items = mixedItems))
        // Duplicate section ID (dropped)
        inputSections.add(AutomotiveSectionData(id = "sec_1", title = "Duplicate", items = emptyList()))
        // 9 more valid sections (total valid = 10 -> should cap at 8)
        for (s in 2..10) {
            inputSections.add(
                AutomotiveSectionData(
                    id = "sec_$s",
                    title = "Section $s",
                    items = listOf(
                        AutomotiveItemData(
                            id = "t_$s",
                            title = "Title $s",
                            subtitle = "Sub $s",
                            kind = "track",
                            artworkUrl = "https://lh3.googleusercontent.com/art_$s"
                        )
                    )
                )
            )
        }

        val sanitized = sanitizeAutomotiveSections(inputSections)
        assertEquals(MAX_AUTOMOTIVE_SECTIONS, sanitized.size)
        assertEquals("sec_1", sanitized[0].id)
        assertEquals("RecentPlays", sanitized[0].title)
        assertEquals("sec_8", sanitized[7].id)

        val firstItems = sanitized[0].items
        assertEquals(MAX_AUTOMOTIVE_ITEMS_PER_SECTION, firstItems.size)
        assertEquals("item_1", firstItems[0].id)
        assertEquals("Song#1", firstItems[0].title)
        assertEquals("Artist1", firstItems[0].subtitle)
        assertEquals("track", firstItems[0].kind)
        assertEquals("https://i.ytimg.com/vi/track1/hqdefault.jpg", firstItems[0].artworkUrl)

        // Disallowed artwork URLs stripped to null while preserving valid item
        assertEquals("item_2", firstItems[1].id)
        assertEquals("playlist", firstItems[1].kind)
        assertNull(firstItems[1].artworkUrl)

        assertEquals("item_3", firstItems[2].id)
        assertEquals("album", firstItems[2].kind)
        assertNull(firstItems[2].artworkUrl)

        assertEquals("item_50", firstItems[49].id)
    }
}
