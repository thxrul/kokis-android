package com.thxrul.kokis.auth

import java.net.URI
import java.net.URISyntaxException
import java.util.Locale

const val MAX_SECRET_KEY_LEN: Int = 128
const val MAX_SECRET_VALUE_BYTES: Int = 16_384
const val MAX_EXPORT_FILENAME_BYTES: Int = 255
private const val MAX_LOGIN_URL_LENGTH: Int = 8192
private const val MAX_FILE_PATH_LENGTH: Int = 4096

/** Exact HTTPS host allowlist matching `src-tauri/src/session_login.rs`. */
val ALLOWED_LOGIN_HOSTS: Set<String> = setOf(
    "music.youtube.com",
    "www.youtube.com",
    "youtube.com",
    "m.youtube.com",
    "accounts.youtube.com",
    "consent.youtube.com",
    "accounts.google.com",
    "myaccount.google.com",
    "consent.google.com",
    "gds.google.com",
    "ogs.google.com",
    "www.google.com",
    "google.com"
)

private val AUTH_SIGNING_COOKIES: Set<String> = setOf(
    "SAPISID",
    "__Secure-3PAPISID",
    "__Secure-1PAPISID"
)

private val SESSION_IDENTITY_COOKIES: Set<String> = setOf(
    "SID",
    "__Secure-3PSID",
    "__Secure-1PSID"
)

private val SETTLED_SESSION_COOKIES: Set<String> = setOf(
    "LOGIN_INFO",
    "SIDCC",
    "__Secure-1PSIDTS",
    "__Secure-3PSIDTS"
)

private fun containsForbiddenUrlChars(raw: String): Boolean {
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F || ch == '\\' || ch.isWhitespace()) {
            return true
        }
    }
    return false
}

private fun isTwoLetterCcTld(label: String): Boolean {
    return label.length == 2 && label[0] in 'a'..'z' && label[1] in 'a'..'z'
}

private fun isRegionalAccountsGoogle(host: String): Boolean {
    if (!host.startsWith("accounts.google.")) return false
    val suffix = host.removePrefix("accounts.google.")
    if (isTwoLetterCcTld(suffix)) {
        return true
    }
    val dotIdx = suffix.indexOf('.')
    if (dotIdx <= 0) return false
    val secondLevel = suffix.substring(0, dotIdx)
    val cctld = suffix.substring(dotIdx + 1)
    return (secondLevel == "co" || secondLevel == "com") && isTwoLetterCcTld(cctld)
}

/**
 * Parses and validates the scheme/authority/port prefix of an HTTPS URL and returns its lowercased
 * canonical host, or `null` if invalid.
 *
 * Enforces HTTPS only, port 443 or default, no userinfo, and no control/whitespace/backslash chars.
 */
internal fun extractValidatedHttpsHost(raw: String): String? {
    if (raw.isEmpty() || raw.length > MAX_LOGIN_URL_LENGTH) return null
    if (containsForbiddenUrlChars(raw)) return null

    // Validate the scheme://authority/path portion with java.net.URI so legitimate Google OAuth
    // query/fragment tokens cannot bypass or accidentally break authority checks.
    val queryIdx = raw.indexOf('?')
    val fragIdx = raw.indexOf('#')
    val cutIdx = when {
        queryIdx >= 0 && fragIdx >= 0 -> minOf(queryIdx, fragIdx)
        queryIdx >= 0 -> queryIdx
        fragIdx >= 0 -> fragIdx
        else -> raw.length
    }
    val basePart = raw.substring(0, cutIdx)

    val uri = try {
        URI(basePart)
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

    return host
}

/**
 * Strictly matches `src-tauri/src/session_login.rs`: HTTPS only, port 443/default, no userinfo,
 * host in [ALLOWED_LOGIN_HOSTS] or regional `accounts.google.<ccTLD>` /
 * `accounts.google.co.<ccTLD>` / `accounts.google.com.<ccTLD>`.
 */
fun isAllowedLoginUrl(raw: String): Boolean {
    val host = extractValidatedHttpsHost(raw) ?: return false
    return host in ALLOWED_LOGIN_HOSTS || isRegionalAccountsGoogle(host)
}

/**
 * Validates the initial URL passed to `beginLogin`: HTTPS `music.youtube.com` only,
 * default/443 port, and no userinfo.
 */
fun isAllowedLoginStartUrl(raw: String): Boolean {
    val host = extractValidatedHttpsHost(raw) ?: return false
    return host == "music.youtube.com"
}

/**
 * Validates a keystore entry name: ASCII `[A-Za-z0-9._-]`, 1..=128 chars.
 */
fun isValidSecretKey(key: String): Boolean {
    if (key.isEmpty() || key.length > MAX_SECRET_KEY_LEN) return false
    for (ch in key) {
        val allowed = (ch in 'A'..'Z') ||
            (ch in 'a'..'z') ||
            (ch in '0'..'9') ||
            ch == '.' ||
            ch == '_' ||
            ch == '-'
        if (!allowed) return false
    }
    return true
}

/**
 * Validates a keystore secret value: UTF-8 byte length <= 16_384 and no NUL (`\u0000`).
 */
fun isValidSecretValue(value: String): Boolean {
    if (value.indexOf('\u0000') >= 0) return false
    return value.toByteArray(Charsets.UTF_8).size <= MAX_SECRET_VALUE_BYTES
}

private fun isValidCookieName(name: String): Boolean {
    if (name.isEmpty()) return false
    for (ch in name) {
        if (ch.code <= 0x20 || ch.code >= 0x7F || ch == '=' || ch == ';') {
            return false
        }
    }
    return true
}

private fun isValidCookieValue(value: String): Boolean {
    for (ch in value) {
        if (ch.code < 0x20 || ch.code >= 0x7F || ch == ';') {
            return false
        }
    }
    return true
}

/**
 * Splits a `CookieManager.getCookie()` header (`name=value; name2=value2`) safely into pairs,
 * rejecting control characters, non-ASCII bytes, malformed segments, and empty names.
 * Deduplicates by cookie name (preserving first occurrence).
 */
fun parseCookieHeader(raw: String?): List<Pair<String, String>> {
    if (raw.isNullOrBlank()) return emptyList()
    val seen = HashSet<String>()
    val pairs = ArrayList<Pair<String, String>>()
    for (segment in raw.split(';')) {
        val trimmed = segment.trim { it == ' ' }
        if (trimmed.isEmpty()) continue
        val eqIdx = trimmed.indexOf('=')
        if (eqIdx <= 0) continue
        val name = trimmed.substring(0, eqIdx).trim { it == ' ' }
        val value = trimmed.substring(eqIdx + 1).trim { it == ' ' }
        if (!isValidCookieName(name) || !isValidCookieValue(value)) continue
        if (seen.add(name)) {
            pairs.add(name to value)
        }
    }
    return pairs
}

/**
 * Returns true when [cookies] contains at least one non-empty signing cookie
 * (`SAPISID`, `__Secure-3PAPISID`, `__Secure-1PAPISID`), at least one non-empty identity cookie
 * (`SID`, `__Secure-3PSID`, `__Secure-1PSID`), AND at least one non-empty settled cookie
 * (`LOGIN_INFO`, `SIDCC`, `__Secure-1PSIDTS`, `__Secure-3PSIDTS`).
 */
fun hasSettledSessionCookies(cookies: List<Pair<String, String>>): Boolean {
    var hasSigning = false
    var hasIdentity = false
    var hasSettled = false
    for ((name, value) in cookies) {
        if (value.isEmpty()) continue
        if (name in AUTH_SIGNING_COOKIES) hasSigning = true
        if (name in SESSION_IDENTITY_COOKIES) hasIdentity = true
        if (name in SETTLED_SESSION_COOKIES) hasSettled = true
        if (hasSigning && hasIdentity && hasSettled) return true
    }
    return false
}

/**
 * Validates and sanitizes an export filename.
 * Rejects `/`, `\`, `..`, control characters, empty/blank strings, `.`, and > 255 UTF-8 bytes.
 */
fun sanitizeExportFilename(name: String): String? {
    if (name.isEmpty()) return null
    for (ch in name) {
        if (ch.code < 0x20 || ch.code == 0x7F) return null
    }
    val trimmed = name.trim()
    if (trimmed.isEmpty()) return null
    if (trimmed == "." || trimmed == "..") return null
    if (trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..")) return null
    if (trimmed.toByteArray(Charsets.UTF_8).size > MAX_EXPORT_FILENAME_BYTES) return null
    return trimmed
}

/**
 * Validates a local export source file path: absolute path, no control characters, no backslashes,
 * and no `..` traversal segments.
 */
fun isValidExportSourcePath(raw: String): Boolean {
    if (raw.isBlank() || raw.length > MAX_FILE_PATH_LENGTH) return false
    if (!raw.startsWith("/")) return false
    for (ch in raw) {
        if (ch.code < 0x20 || ch.code == 0x7F || ch == '\\') return false
    }
    for (segment in raw.split('/')) {
        if (segment == "..") return false
    }
    return true
}

/**
 * Validates a MIME type (`type/subtype`), falling back to `application/octet-stream` if invalid.
 */
fun sanitizeMimeType(mimeType: String?): String {
    if (mimeType.isNullOrBlank() || mimeType.length > 128) return "application/octet-stream"
    val trimmed = mimeType.trim()
    val slashIdx = trimmed.indexOf('/')
    if (slashIdx <= 0 || slashIdx == trimmed.lastIndex || trimmed.indexOf('/', slashIdx + 1) >= 0) {
        return "application/octet-stream"
    }
    for (ch in trimmed) {
        val ok = (ch in 'a'..'z') ||
            (ch in 'A'..'Z') ||
            (ch in '0'..'9') ||
            ch == '/' ||
            ch == '-' ||
            ch == '.' ||
            ch == '+' ||
            ch == '_'
        if (!ok) return "application/octet-stream"
    }
    return trimmed.lowercase(Locale.ROOT)
}
