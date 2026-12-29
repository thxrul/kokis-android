package com.thxrul.kokis.platform

import java.net.URI
import java.net.URISyntaxException
import java.util.Locale

/** Valid haptic feedback styles matching Rust `VALID_HAPTIC_STYLES`. */
val VALID_HAPTIC_STYLES: Set<String> = setOf(
    "selection",
    "light",
    "medium",
    "heavy",
    "success",
    "warning",
    "error"
)

/** Valid Liquid Glass styles matching Rust `VALID_GLASS_STYLES`. */
val VALID_GLASS_STYLES: Set<String> = setOf(
    "regular",
    "clear",
    "off"
)

/** Valid Android Auto / CarPlay library item kinds matching Rust `VALID_AUTOMOTIVE_KINDS`. */
val VALID_AUTOMOTIVE_KINDS: Set<String> = setOf(
    "track",
    "playlist",
    "album"
)

/** Exact 3-host HTTPS allowlist for native track sharing (strictly excludes googlevideo.com). */
val ALLOWED_SHARE_HOSTS: Set<String> = setOf(
    "music.youtube.com",
    "www.youtube.com",
    "youtu.be"
)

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

const val MAX_SHARE_URL_LENGTH: Int = 1024
const val MAX_ARTWORK_URL_LENGTH: Int = 2048
const val MAX_SHARE_TITLE_CHARS: Int = 256
const val MAX_SHARE_ARTIST_CHARS: Int = 256
const val MAX_LIQUID_GLASS_BOTTOM_INSET_PX: Double = 400.0
const val MAX_AUTOMOTIVE_SECTIONS: Int = 8
const val MAX_AUTOMOTIVE_ITEMS_PER_SECTION: Int = 50
const val MAX_AUTOMOTIVE_ID_LENGTH: Int = 64
const val MAX_AUTOMOTIVE_TEXT_CHARS: Int = 256
const val MIN_DYNAMIC_TYPE_SCALE: Float = 0.75f
const val MAX_DYNAMIC_TYPE_SCALE: Float = 2.0f
const val DEFAULT_DYNAMIC_TYPE_SCALE: Float = 1.0f

/** Pure JVM representation of a single automotive browse item. */
data class AutomotiveItemData(
    val id: String,
    val title: String,
    val subtitle: String,
    val kind: String,
    val artworkUrl: String? = null
)

/** Pure JVM representation of an automotive browse section. */
data class AutomotiveSectionData(
    val id: String,
    val title: String,
    val items: List<AutomotiveItemData>
)

private fun containsControlChars(raw: String): Boolean {
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F || Character.isISOControl(ch)) {
            return true
        }
    }
    return false
}

private fun containsForbiddenUrlChars(raw: String): Boolean {
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F || Character.isISOControl(ch) || ch == '\\' || ch.isWhitespace()) {
            return true
        }
    }
    return false
}

/**
 * Parses and validates an HTTPS URL on default/443 port with no userinfo and no forbidden chars,
 * returning the lowercased canonical host or `null` if invalid.
 */
private fun parseStrictHttpsUri(raw: String, maxBytes: Int): Pair<URI, String>? {
    if (raw.isEmpty() || raw.length > maxBytes) return null
    if (raw.toByteArray(Charsets.UTF_8).size > maxBytes) return null
    if (containsForbiddenUrlChars(raw)) return null

    val uri = try {
        URI(raw)
    } catch (_: URISyntaxException) {
        return null
    }

    if (!uri.scheme.equals("https", ignoreCase = true)) return null
    if (uri.rawUserInfo != null || uri.userInfo != null) return null

    val port = uri.port
    if (port != -1 && port != 443) return null

    val host = uri.host?.lowercase(Locale.ROOT) ?: return null
    if (host.isEmpty()) return null

    val rawAuthority = uri.rawAuthority?.lowercase(Locale.ROOT) ?: return null
    if (rawAuthority != host && rawAuthority != "$host:443") {
        return null
    }

    return uri to host
}

/** Returns true iff [style] is one of the 7 supported haptic feedback styles. */
fun isValidHapticStyle(style: String): Boolean = style in VALID_HAPTIC_STYLES

/** Returns true iff [style] is one of the 3 supported Liquid Glass styles. */
fun isValidGlassStyle(style: String): Boolean = style in VALID_GLASS_STYLES

/** Returns true iff [bottomInsetPx] is finite and within `0.0..400.0`. */
fun isValidGlassBottomInset(bottomInsetPx: Double): Boolean {
    return bottomInsetPx.isFinite() && bottomInsetPx in 0.0..MAX_LIQUID_GLASS_BOTTOM_INSET_PX
}

/**
 * Strictly validates a shareable track URL: HTTPS only, default/443 port, no userinfo,
 * no control/whitespace/backslash chars, `<= 1024` bytes, and host ONLY in
 * `music.youtube.com`, `www.youtube.com`, or `youtu.be`.
 *
 * Explicitly rejects `googlevideo.com` and all other hosts.
 */
fun isAllowedShareUrl(raw: String): Boolean {
    val (_, host) = parseStrictHttpsUri(raw, MAX_SHARE_URL_LENGTH) ?: return false
    return host in ALLOWED_SHARE_HOSTS
}

/**
 * Validates share text (`title` / `artist`): no control characters, bounded UTF-8 byte length,
 * and non-empty after trimming when [allowEmpty] is false.
 */
fun isValidShareText(raw: String, maxBytes: Int, allowEmpty: Boolean = false): Boolean {
    if (maxBytes <= 0 || raw.length > maxBytes) return false
    if (raw.toByteArray(Charsets.UTF_8).size > maxBytes) return false
    if (containsControlChars(raw)) return false
    return allowEmpty || raw.trim().isNotEmpty()
}

/**
 * Validates that [raw] is a well-formed HTTPS artwork URL on one of the 9 allowlisted CDN hosts.
 */
fun isAllowedArtworkUrl(raw: String?): Boolean {
    if (raw.isNullOrBlank()) return false
    val (uri, host) = parseStrictHttpsUri(raw, MAX_ARTWORK_URL_LENGTH) ?: return false
    if (host !in ALLOWED_ARTWORK_HOSTS) return false
    if (uri.rawFragment != null) return false

    val rawPath = uri.rawPath
    if (rawPath.isNullOrEmpty() || !rawPath.startsWith("/")) return false

    return true
}

/** Formats an Android ARGB color integer as lowercase `#rrggbb` (stripping alpha). */
fun formatRgbHex(argb: Int): String {
    return String.format(Locale.ROOT, "#%06x", argb and 0x00FFFFFF)
}

/**
 * Clamps a Dynamic Type / font scale factor to `[0.75f, 2.0f]`, falling back to `1.0f`
 * for non-finite values (`NaN`, `Infinity`, `-Infinity`).
 */
fun clampDynamicTypeScale(scale: Float): Float {
    return if (scale.isFinite()) {
        scale.coerceIn(MIN_DYNAMIC_TYPE_SCALE, MAX_DYNAMIC_TYPE_SCALE)
    } else {
        DEFAULT_DYNAMIC_TYPE_SCALE
    }
}

/**
 * Strips ISO/ASCII control characters, trims leading/trailing whitespace, and truncates safely
 * to at most [maxChars] UTF-16 characters without splitting surrogate pairs.
 */
fun sanitizeText(raw: String, maxChars: Int): String {
    if (maxChars <= 0 || raw.isEmpty()) return ""
    val sb = StringBuilder(minOf(raw.length, maxChars))
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F || Character.isISOControl(ch)) {
            continue
        }
        sb.append(ch)
    }
    val trimmed = sb.toString().trim()
    if (trimmed.length <= maxChars) return trimmed

    var end = maxChars
    if (end > 0 && Character.isHighSurrogate(trimmed[end - 1])) {
        end -= 1
    }
    return trimmed.substring(0, end)
}

/** Validates an automotive section or item ID: `1..=64` ASCII `[A-Za-z0-9_-]`. */
fun isValidAutomotiveId(raw: String): Boolean {
    if (raw.isEmpty() || raw.length > MAX_AUTOMOTIVE_ID_LENGTH) return false
    for (ch in raw) {
        val allowed = (ch in 'A'..'Z') ||
            (ch in 'a'..'z') ||
            (ch in '0'..'9') ||
            ch == '_' ||
            ch == '-'
        if (!allowed) return false
    }
    return true
}

/**
 * Sanitizes synced automotive sections:
 * - Drops sections with invalid/duplicate IDs or empty sanitized titles and caps to
 *   [MAX_AUTOMOTIVE_SECTIONS] (8).
 * - Drops items with invalid IDs, invalid kinds, or empty sanitized titles and caps each
 *   section to [MAX_AUTOMOTIVE_ITEMS_PER_SECTION] (50).
 * - Strips control characters and caps title/subtitle strings.
 * - Drops disallowed artwork URLs (`null`).
 */
fun sanitizeAutomotiveSections(
    sections: List<AutomotiveSectionData>
): List<AutomotiveSectionData> {
    if (sections.isEmpty()) return emptyList()

    val sanitizedSections = ArrayList<AutomotiveSectionData>(
        minOf(sections.size, MAX_AUTOMOTIVE_SECTIONS)
    )
    val seenSectionIds = HashSet<String>()

    for (section in sections) {
        if (sanitizedSections.size >= MAX_AUTOMOTIVE_SECTIONS) break
        if (!isValidAutomotiveId(section.id)) continue
        val cleanSectionTitle = sanitizeText(section.title, MAX_AUTOMOTIVE_TEXT_CHARS)
        if (cleanSectionTitle.isEmpty()) continue
        if (!seenSectionIds.add(section.id)) continue

        val cleanItems = ArrayList<AutomotiveItemData>(
            minOf(section.items.size, MAX_AUTOMOTIVE_ITEMS_PER_SECTION)
        )
        for (item in section.items) {
            if (cleanItems.size >= MAX_AUTOMOTIVE_ITEMS_PER_SECTION) break
            if (!isValidAutomotiveId(item.id)) continue
            if (item.kind !in VALID_AUTOMOTIVE_KINDS) continue
            val cleanItemTitle = sanitizeText(item.title, MAX_AUTOMOTIVE_TEXT_CHARS)
            if (cleanItemTitle.isEmpty()) continue

            val cleanArtwork = item.artworkUrl?.takeIf { isAllowedArtworkUrl(it) }
            cleanItems.add(
                AutomotiveItemData(
                    id = item.id,
                    title = cleanItemTitle,
                    subtitle = sanitizeText(item.subtitle, MAX_AUTOMOTIVE_TEXT_CHARS),
                    kind = item.kind,
                    artworkUrl = cleanArtwork
                )
            )
        }

        sanitizedSections.add(
            AutomotiveSectionData(
                id = section.id,
                title = cleanSectionTitle,
                items = cleanItems
            )
        )
    }

    return sanitizedSections
}
