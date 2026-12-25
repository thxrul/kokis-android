//! Concurrent multi-provider lyrics engine with time-synced (LRC) priority.
//! Queries LRCLIB, Spicy Lyrics, BiniLyrics, Musixmatch, Unison, NetEase Cloud Music,
//! QQ Music, KuGou, Genius, and YouTube Music native lyrics concurrently with tight
//! per-provider timeouts and graceful fallbacks.
use crate::music::{
    cache_key, strip_source_prefix, CachedResponse, LyricLine, LyricsResult, MAX_LYRICS_CHARS,
    MAX_LYRIC_LINES, MAX_TEXT_CHARS,
};
use crate::Account;
use base64::Engine;
use reqwest::blocking::Client;
use serde_json::Value;
use std::{
    sync::{mpsc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

const PROVIDER_CONNECT_TIMEOUT: Duration = Duration::from_millis(1100);
const PROVIDER_REQUEST_TIMEOUT: Duration = Duration::from_millis(2400);
const OVERALL_LYRICS_DEADLINE: Duration = Duration::from_millis(2800);
const FAST_SYNCED_WAIT: Duration = Duration::from_millis(450);
const COLD_FAST_SYNCED_WAIT: Duration = Duration::from_millis(950);
const MAX_PROVIDER_BODY_BYTES: usize = 512 * 1024;
const MUSIXMATCH_TOKEN_TTL: Duration = Duration::from_secs(600);
const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

static LYRICS_HTTP: OnceLock<Client> = OnceLock::new();
static LYRICS_POOL_WARMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MUSIXMATCH_TOKEN: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();

fn http_client() -> &'static Client {
    LYRICS_HTTP.get_or_init(|| {
        Client::builder()
            .connect_timeout(PROVIDER_CONNECT_TIMEOUT)
            .timeout(PROVIDER_REQUEST_TIMEOUT)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(30))
            .user_agent(CHROME_UA)
            .build()
            .expect("lyrics HTTP client")
    })
}

fn read_bounded_bytes(mut resp: reqwest::blocking::Response) -> Option<Vec<u8>> {
    use std::io::Read;
    if !resp.status().is_success() {
        return None;
    }
    let mut buf = Vec::new();
    let _ = resp
        .by_ref()
        .take((MAX_PROVIDER_BODY_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() > MAX_PROVIDER_BODY_BYTES || buf.is_empty() {
        return None;
    }
    Some(buf)
}

fn read_bounded_json(resp: reqwest::blocking::Response) -> Option<Value> {
    let bytes = read_bounded_bytes(resp)?;
    serde_json::from_slice(&bytes).ok()
}

fn read_bounded_text(resp: reqwest::blocking::Response) -> Option<String> {
    let bytes = read_bounded_bytes(resp)?;
    String::from_utf8(bytes).ok()
}

/// Strips common YouTube / YouTube Music noise and edition suffixes from track titles
/// to improve search precision on external lyrics databases.
pub(crate) fn clean_query_title(raw: &str) -> String {
    let mut s = raw.trim().to_owned();
    let lower_patterns = [
        "(official music video)",
        "[official music video]",
        "(official video)",
        "[official video]",
        "(official audio)",
        "[official audio]",
        "(official lyric video)",
        "[official lyric video]",
        "(lyric video)",
        "[lyric video]",
        "(lyrics)",
        "[lyrics]",
        "(audio)",
        "[audio]",
        "(visualizer)",
        "[visualizer]",
        "(official visualizer)",
        "[official visualizer]",
        "(hd)",
        "[hd]",
        "(4k)",
        "[4k]",
        "(explicit)",
        "[explicit]",
        "(clean)",
        "[clean]",
        "(album version)",
        "[album version]",
        "(single version)",
        "[single version]",
        "(radio edit)",
        "[radio edit]",
        "(remastered)",
        "[remastered]",
    ];
    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for pat in lower_patterns {
            if let Some(idx) = lower.find(pat) {
                let end = idx + pat.len();
                let mut next = String::with_capacity(s.len());
                next.push_str(s[..idx].trim_end());
                let tail = s[end..].trim_start();
                if !next.is_empty() && !tail.is_empty() {
                    next.push(' ');
                }
                next.push_str(tail);
                s = next;
                stripped = true;
                break;
            }
        }
        if stripped {
            continue;
        }
        // Strip dynamic parenthetical/bracketed edition suffixes like
        // "(Remastered 2023)", "(2011 Remaster)", "(Deluxe Edition)", "[Deluxe ...]"
        if let Some(next) = strip_bracketed_edition_suffix(&s) {
            s = next;
            continue;
        }
        // Strip trailing dash edition suffixes like "- Remastered 2009", "- 2011 Remaster"
        if let Some(next) = strip_dash_edition_suffix(&s) {
            s = next;
            continue;
        }
        break;
    }
    s.trim().chars().take(160).collect()
}

fn is_edition_tag_content(inner: &str) -> bool {
    let t = inner.trim().to_ascii_lowercase();
    if t.starts_with("remastered")
        || t.starts_with("remaster")
        || t.starts_with("deluxe")
        || t == "explicit"
        || t == "clean"
        || t == "album version"
        || t == "single version"
        || t == "radio edit"
    {
        return true;
    }
    // Match "20xx Remaster(ed)" or "19xx Remaster(ed)"
    if (t.starts_with("19") || t.starts_with("20"))
        && t.len() >= 12
        && t.as_bytes()[..4].iter().all(|b| b.is_ascii_digit())
        && t[4..].trim_start().starts_with("remaster")
    {
        return true;
    }
    false
}

fn strip_bracketed_edition_suffix(s: &str) -> Option<String> {
    let mut i = 0usize;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        let close_char = match bytes[i] {
            b'(' => b')',
            b'[' => b']',
            _ => {
                i += 1;
                continue;
            }
        };
        if let Some(rel) = s[i + 1..].find(close_char as char) {
            let end = i + 1 + rel + 1;
            let inner = &s[i + 1..i + 1 + rel];
            if is_edition_tag_content(inner) {
                let mut next = String::with_capacity(s.len());
                next.push_str(s[..i].trim_end());
                let tail = s[end..].trim_start();
                if !next.is_empty() && !tail.is_empty() {
                    next.push(' ');
                }
                next.push_str(tail);
                return Some(next);
            }
            i = end;
        } else {
            break;
        }
    }
    None
}

fn strip_dash_edition_suffix(s: &str) -> Option<String> {
    let idx = s.rfind(" - ")?;
    let suffix = &s[idx + 3..];
    if is_edition_tag_content(suffix) {
        let head = s[..idx].trim_end();
        if !head.is_empty() {
            return Some(head.to_owned());
        }
    }
    None
}

pub(crate) fn clean_query_artist(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_topic = trimmed
        .strip_suffix(" - Topic")
        .or_else(|| trimmed.strip_suffix(" - topic"))
        .unwrap_or(trimmed);
    let primary = without_topic
        .split(['•', '·'])
        .next()
        .unwrap_or(without_topic)
        .trim();
    primary.chars().take(120).collect()
}

/// Parses an LRC timestamp tag like `01:23.45`, `01:23.456`, `01:23:45`, or `01:23`
/// into milliseconds.
fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let tag = tag.trim();
    let (min_str, rest) = tag.split_once(':')?;
    if min_str.is_empty() || min_str.len() > 3 || !min_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let minutes: u64 = min_str.parse().ok()?;
    let (sec_str, frac_ms) = if let Some((s, frac)) = rest.split_once('.').or_else(|| rest.split_once(':')) {
        if frac.is_empty() || frac.len() > 4 || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let ms = match frac.len() {
            1 => frac.parse::<u64>().ok()? * 100,
            2 => frac.parse::<u64>().ok()? * 10,
            3 => frac.parse::<u64>().ok()?,
            4 => frac.parse::<u64>().ok()? / 10,
            _ => return None,
        };
        (s, ms)
    } else {
        (rest, 0)
    };
    if sec_str.is_empty() || sec_str.len() > 2 || !sec_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: u64 = sec_str.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    Some(minutes * 60_000 + seconds * 1000 + frac_ms)
}

/// Parses LRC formatted text into a synced `LyricsResult`.
/// Handles multiple timestamps per line, `[offset:...]` tags, and skips metadata headers.
pub fn parse_lrc(lrc: &str, source: &str) -> Option<LyricsResult> {
    let mut offset_ms: i64 = 0;
    let mut raw_entries: Vec<(u64, String)> = Vec::new();

    for line in lrc.lines() {
        let mut cursor = line.trim();
        if cursor.is_empty() {
            continue;
        }
        let mut timestamps: Vec<u64> = Vec::new();
        while cursor.starts_with('[') {
            let Some(close) = cursor.find(']') else {
                break;
            };
            let inside = &cursor[1..close];
            if let Some(ms) = parse_lrc_timestamp(inside) {
                timestamps.push(ms);
                cursor = &cursor[close + 1..];
            } else if let Some(val) = inside
                .strip_prefix("offset:")
                .or_else(|| inside.strip_prefix("OFFSET:"))
            {
                if let Ok(parsed) = val.trim().parse::<i64>() {
                    offset_ms = parsed.clamp(-30_000, 30_000);
                }
                cursor = &cursor[close + 1..];
            } else if timestamps.is_empty()
                && inside.contains(':')
                && inside
                    .split_once(':')
                    .is_some_and(|(k, _)| k.len() <= 8 && k.bytes().all(|b| b.is_ascii_alphabetic()))
            {
                // LRC metadata tag like [ar:...], [ti:...], [al:...], [by:...], [length:...]
                cursor = "";
                break;
            } else {
                break;
            }
        }
        if timestamps.is_empty() {
            continue;
        }
        // Strip inline enhanced LRC word tags like <00:12.34>
        let cleaned = strip_inline_lrc_tags(cursor.trim());
        let text: String = cleaned.chars().take(MAX_TEXT_CHARS).collect();
        for ts in timestamps {
            let adjusted = (ts as i64 - offset_ms).max(0) as u64;
            raw_entries.push((adjusted, text.clone()));
            if raw_entries.len() >= MAX_LYRIC_LINES * 2 {
                break;
            }
        }
    }

    if raw_entries.is_empty() {
        return None;
    }

    raw_entries.sort_by_key(|(ms, _)| *ms);
    raw_entries.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

    let is_credit_noise = |ms: u64, text: &str| -> bool {
        if ms > 5_000 {
            return false;
        }
        let t = text.trim();
        t.starts_with("作词")
            || t.starts_with("作曲")
            || t.starts_with("编曲")
            || t.starts_with("制作人")
            || t.starts_with("混音")
            || t.starts_with("母带")
            || t.starts_with("Lyrics by:")
            || t.starts_with("Composed by:")
    };

    let mut lines = Vec::new();
    let mut plain = String::new();
    let mut total_chars = 0usize;
    let mut has_non_empty_text = false;

    for (ms, text) in raw_entries.into_iter().take(MAX_LYRIC_LINES) {
        if text.trim().is_empty() || is_credit_noise(ms, &text) || is_junk_lyric_line(&text) {
            continue;
        }
        let line_chars = text.chars().count();
        if total_chars + line_chars > MAX_LYRICS_CHARS {
            break;
        }
        has_non_empty_text = true;
        if !plain.is_empty() {
            plain.push('\n');
            total_chars += 1;
        }
        plain.push_str(&text);
        total_chars += line_chars;
        lines.push(LyricLine {
            start_ms: Some(ms),
            text,
        });
    }

    if !has_non_empty_text || lines.is_empty() {
        return None;
    }

    Some(LyricsResult {
        lines,
        plain,
        source: strip_source_prefix(source),
        synced: true,
    })
}

fn strip_inline_lrc_tags(input: &str) -> String {
    if !input.contains('<') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('>') {
            let inside = &after[..close];
            if parse_lrc_timestamp(inside).is_some() {
                rest = &after[close + 1..];
                continue;
            }
        }
        out.push('<');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Returns true when raw text is clearly not lyrics: HTML pages, JSON payloads,
/// script fragments, or error/placeholder blobs. Used to stop random text from
/// broken provider responses being shown as lyrics.
fn looks_like_markup_or_payload(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("<!doctype") || lower.starts_with("<html") || lower.starts_with("<?xml") {
        return true;
    }
    if t.starts_with('{') && t.ends_with('}') && serde_json::from_str::<Value>(t).is_ok() {
        return true;
    }
    if t.starts_with('[') && t.ends_with(']') && serde_json::from_str::<Value>(t).is_ok() {
        return true;
    }
    if lower.contains("<script") || lower.contains("</script") || lower.contains("<body") || lower.contains("<div") || lower.contains("<span") {
        return true;
    }
    false
}

fn is_musixmatch_footer(t: &str) -> bool {
    let lower = t.to_ascii_lowercase();
    if lower.contains("this lyrics is not for commercial use") {
        return true;
    }
    if let Some(rest) = t.strip_prefix("...") {
        let rest = rest.trim();
        if let Some(inner) = rest.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
            if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn is_json_line(t: &str) -> bool {
    ((t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']')))
        && serde_json::from_str::<Value>(t).is_ok()
}

pub(crate) fn has_control_or_excess_replacement(s: &str) -> bool {
    if s.chars()
        .any(|c| (c as u32) < 0x20 && !matches!(c, '\n' | '\r' | '\t'))
    {
        return true;
    }
    s.chars().filter(|&c| c == '\u{FFFD}').count() > 1
}

/// True for lines that are metadata, markup, JSON credit objects, Musixmatch
/// footers, URL or placeholder noise rather than actual lyric text.
pub(crate) fn is_junk_lyric_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    if is_json_line(t) || is_musixmatch_footer(t) {
        return true;
    }
    if t.chars()
        .any(|c| (c as u32) < 0x20 && !matches!(c, '\n' | '\r' | '\t'))
    {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    // LRC metadata tags like [ti:...], [ar:...], [offset:...], [source:...]
    if t.starts_with('[') && t.ends_with(']') && t.len() > 2 {
        if let Some((key, _)) = t[1..t.len() - 1].split_once(':') {
            let k = key.trim().to_ascii_lowercase();
            if matches!(
                k.as_str(),
                "ti" | "ar" | "al" | "by" | "offset" | "re" | "ve" | "length" | "au"
                    | "lyricist" | "source" | "tool" | "hash"
            ) {
                return true;
            }
        }
    }
    if lower.starts_with("source:") || lower.starts_with("lyrics powered by") {
        return true;
    }
    if lower.contains("纯音乐") && (lower.contains("欣赏") || lower.contains("没有填词")) {
        return true;
    }
    if matches!(
        lower.as_str(),
        "instrumental"
            | "[instrumental]"
            | "[music]"
            | "no lyrics"
            | "no lyrics available"
            | "lyrics not available"
            | "lyrics are not available for this track"
            | "no lyrics available for this track."
            | "you might also like"
            | "embed"
            | "read more"
            | "share"
    ) {
        return true;
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return true;
    }
    if t.starts_with('<') && t.ends_with('>') && t.len() > 2 && t.contains('/') {
        return true;
    }
    if lower.contains("<script") || lower.contains("</script") || lower.contains("javascript:") {
        return true;
    }
    false
}

fn is_decoded_lyric_text_sane(s: &str) -> bool {
    let trimmed = s.trim_start_matches('\u{FEFF}');
    if trimmed.starts_with("krc1") {
        return false;
    }
    if has_control_or_excess_replacement(trimmed) {
        return false;
    }
    if s.starts_with('\u{FEFF}') && trimmed.contains('\u{FFFD}') {
        return false;
    }
    true
}

fn is_code_markup_punct(c: char) -> bool {
    matches!(
        c,
        '{' | '}' | '[' | ']' | '<' | '>' | '=' | ';' | '\\' | '|' | '~' | '^'
    )
}

fn has_long_opaque_token(line: &str) -> bool {
    line.split_whitespace().any(|tok| {
        tok.len() > 64
            && tok
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-'))
    })
}

/// Validates that a `LyricsResult` contains plausible human-readable lyrics
/// rather than binary/encoding garbage, markup/JSON payloads, or base64 blobs.
pub fn is_valid_lyrics_result(res: &LyricsResult) -> bool {
    if res.lines.is_empty() || res.plain.trim().is_empty() {
        return false;
    }
    if has_control_or_excess_replacement(&res.plain) {
        return false;
    }
    if res.lines.len() <= 3 && res.lines.iter().any(|l| l.text.chars().count() > 280) {
        return false;
    }
    let mut non_ws = 0usize;
    let mut punct = 0usize;
    for ch in res.plain.chars() {
        if !ch.is_whitespace() {
            non_ws += 1;
            if is_code_markup_punct(ch) {
                punct += 1;
            }
        }
    }
    if non_ws == 0 || punct * 100 > non_ws * 15 {
        return false;
    }
    for line in &res.lines {
        if has_control_or_excess_replacement(&line.text) || has_long_opaque_token(&line.text) {
            return false;
        }
    }
    true
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0x31F0..=0x31FF
    )
}

fn is_hangul_cyrillic_or_arabic(c: char) -> bool {
    matches!(
        c as u32,
        0xAC00..=0xD7AF
            | 0x1100..=0x11FF
            | 0x3130..=0x318F
            | 0x0400..=0x04FF
            | 0x0600..=0x06FF
    )
}

/// Query-aware validation: runs `is_valid_lyrics_result` plus rejects obvious
/// script mismatches from CJK providers on purely Latin-script queries.
pub(crate) fn is_plausible_lyrics_for_query(
    res: &LyricsResult,
    title: &str,
    artist: &str,
) -> bool {
    if !is_valid_lyrics_result(res) {
        return false;
    }
    let is_cjk_provider = matches!(
        res.source.as_str(),
        "NetEase Cloud Music" | "QQ Music" | "KuGou"
    );
    if !is_cjk_provider {
        return true;
    }
    let q_title = clean_query_title(title);
    let q_artist = clean_query_artist(artist);
    let mut query_latin = 0usize;
    let mut query_other_script = 0usize;
    for ch in q_title.chars().chain(q_artist.chars()) {
        if ch.is_ascii_alphabetic() {
            query_latin += 1;
        } else if is_cjk_char(ch) || is_hangul_cyrillic_or_arabic(ch) {
            query_other_script += 1;
        }
    }
    if query_latin >= 3 && query_other_script == 0 {
        let mut total_letters = 0usize;
        let mut cjk_count = 0usize;
        let mut latin_count = 0usize;
        for ch in res.plain.chars() {
            if is_cjk_char(ch) {
                cjk_count += 1;
                total_letters += 1;
            } else if ch.is_ascii_alphabetic() {
                latin_count += 1;
                total_letters += 1;
            } else if ch.is_alphabetic() {
                total_letters += 1;
            }
        }
        if total_letters > 0
            && cjk_count * 100 > total_letters * 65
            && latin_count * 100 < total_letters * 15
        {
            return false;
        }
    }
    true
}

pub(crate) fn build_plain_lyrics(raw: &str, source: &str) -> Option<LyricsResult> {
    let cleaned = raw.replace('\0', "").replace("\r\n", "\n").replace('\r', "\n");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || looks_like_markup_or_payload(trimmed) {
        return None;
    }
    let mut lines = Vec::new();
    let mut plain = String::new();
    let mut total_chars = 0usize;
    for line in trimmed.lines() {
        if is_junk_lyric_line(line) {
            continue;
        }
        if lines.len() >= MAX_LYRIC_LINES {
            break;
        }
        let text: String = line.trim_end().chars().take(MAX_TEXT_CHARS).collect();
        let line_chars = text.chars().count();
        if total_chars + line_chars > MAX_LYRICS_CHARS {
            break;
        }
        if !plain.is_empty() {
            plain.push('\n');
            total_chars += 1;
        }
        plain.push_str(&text);
        total_chars += line_chars;
        lines.push(LyricLine {
            start_ms: None,
            text,
        });
    }
    if plain.trim().is_empty() || lines.iter().all(|l| l.text.trim().is_empty()) {
        return None;
    }
    Some(LyricsResult {
        lines,
        plain,
        source: strip_source_prefix(source),
        synced: false,
    })
}

fn decode_html_entities(input: &str) -> String {
    let mut out = input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");
    // Numeric decimal entities like &#8217;
    let mut result = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(pos) = rest.find("&#") {
        result.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        if let Some(semi) = after.find(';') {
            let code = &after[..semi];
            let parsed = if let Some(hex) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                code.parse::<u32>().ok()
            };
            if let Some(ch) = parsed.and_then(char::from_u32) {
                result.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        result.push_str("&#");
        rest = after;
    }
    result.push_str(rest);
    std::mem::swap(&mut out, &mut result);
    out
}

fn duration_matches(candidate_secs: Option<f64>, target_secs: Option<u64>) -> bool {
    match (candidate_secs, target_secs) {
        (Some(c), Some(t)) if c.is_finite() && c > 0.0 && t > 0 => (c - t as f64).abs() <= 12.0,
        _ => true,
    }
}

fn fold_latin_diacritics(ch: char) -> char {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å'
        | 'Ā' | 'Ă' | 'Ą' => 'a',
        'ç' | 'ć' | 'č' | 'Ç' | 'Ć' | 'Č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ė' | 'Ę'
        | 'Ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' | 'Į' => 'i',
        'ñ' | 'ń' | 'ň' | 'Ñ' | 'Ń' | 'Ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō'
        | 'Ő' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' | 'Ů' | 'Ű' => 'u',
        'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
        'ž' | 'ź' | 'ż' | 'Ž' | 'Ź' | 'Ż' => 'z',
        'š' | 'ś' | 'ş' | 'Š' | 'Ś' | 'Ş' => 's',
        'ř' | 'Ř' => 'r',
        'ł' | 'Ł' => 'l',
        'đ' | 'Đ' | 'ď' | 'Ď' => 'd',
        'ť' | 'Ť' => 't',
        _ => ch,
    }
}

fn normalize_for_match(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        let folded = fold_latin_diacritics(ch);
        if folded.is_alphanumeric() {
            for lc in folded.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_owned()
}

fn fuzzy_title_matches(candidate: &str, target: &str) -> bool {
    let a = normalize_for_match(&clean_query_title(candidate));
    let b = normalize_for_match(&clean_query_title(target));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let (shorter, longer) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    // Prevent 1-3 character titles (e.g., "I", "Go") from matching unrelated songs.
    if shorter.chars().count() < 4 {
        return false;
    }
    let padded_long = format!(" {longer} ");
    let padded_short = format!(" {shorter} ");
    padded_long.contains(&padded_short)
}

fn artist_matches(candidate_artist: &str, target_artist: &str) -> bool {
    let target_clean = normalize_for_match(&clean_query_artist(target_artist));
    if target_clean.is_empty() {
        return true;
    }
    let cand_clean = normalize_for_match(&clean_query_artist(candidate_artist));
    if cand_clean.is_empty() {
        return false;
    }
    if cand_clean == target_clean {
        return true;
    }
    let primary_target = target_artist
        .split([',', '&', '/', '、'])
        .next()
        .map(|s| normalize_for_match(&clean_query_artist(s)))
        .unwrap_or_default();
    if !primary_target.is_empty() {
        let padded_cand = format!(" {cand_clean} ");
        let padded_target = format!(" {primary_target} ");
        if cand_clean == primary_target || padded_cand.contains(&padded_target) {
            return true;
        }
    }
    let padded_t = format!(" {target_clean} ");
    let padded_c = format!(" {cand_clean} ");
    (cand_clean.chars().count() >= 3 && padded_t.contains(&padded_c))
        || (target_clean.chars().count() >= 3 && padded_c.contains(&padded_t))
}

// ============================================================================
// Provider 1: LRCLIB (exact /api/get + /api/search run concurrently so tracks
// with featured artists or slight duration differences don't pay a 2x serial RTT)
// ============================================================================
fn fetch_lrclib_get(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    if artist.is_empty() {
        return None;
    }
    let client = http_client();
    let mut query = vec![("track_name", title.to_owned()), ("artist_name", artist.to_owned())];
    if let Some(dur) = duration_secs.filter(|&d| d > 0) {
        query.push(("duration", dur.to_string()));
    }
    let resp = client
        .get("https://lrclib.net/api/get")
        .header("User-Agent", "kYuutube/0.0.2 (https://github.com/thxrul/kYuutube)")
        .query(&query)
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    parse_lrclib_entry(&val)
}

fn fetch_lrclib_search(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let client = http_client();
    let search_q = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{artist} {title}")
    };
    let resp = client
        .get("https://lrclib.net/api/search")
        .header("User-Agent", "kYuutube/0.0.2 (https://github.com/thxrul/kYuutube)")
        .query(&[("q", search_q.as_str())])
        .send()
        .ok()?;
    let list = read_bounded_json(resp)?;
    let arr = list.as_array()?;
    let mut best_plain: Option<LyricsResult> = None;
    for entry in arr.iter().take(10) {
        let track_name = entry["trackName"].as_str().unwrap_or_default();
        let artist_name = entry["artistName"].as_str().unwrap_or_default();
        if !fuzzy_title_matches(track_name, title) || !artist_matches(artist_name, artist) {
            continue;
        }
        let cand_dur = entry["duration"].as_f64();
        if !duration_matches(cand_dur, duration_secs) {
            continue;
        }
        if let Some(res) = parse_lrclib_entry(entry) {
            if res.synced {
                return Some(res);
            }
            if best_plain.is_none() {
                best_plain = Some(res);
            }
        }
    }
    best_plain
}

fn parse_lrclib_entry(entry: &Value) -> Option<LyricsResult> {
    if let Some(synced) = entry["syncedLyrics"].as_str() {
        if let Some(res) = parse_lrc(synced, "LRCLIB") {
            return Some(res);
        }
    }
    entry["plainLyrics"]
        .as_str()
        .and_then(|plain| build_plain_lyrics(plain, "LRCLIB"))
}

// ============================================================================
// Provider 2: Spicy Lyrics (graceful fallback)
// ============================================================================
fn fetch_spicy_lyrics(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let client = http_client();
    let mut query = vec![("title", title.to_owned()), ("artist", artist.to_owned())];
    if let Some(dur) = duration_secs.filter(|&d| d > 0) {
        query.push(("duration", dur.to_string()));
    }
    let resp = client
        .get("https://api.spicylyrics.org/lyrics")
        .query(&query)
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    parse_generic_lyrics_json(&val, "Spicy Lyrics", title, artist)
}

// ============================================================================
// Provider 3: BiniLyrics (graceful fallback)
// ============================================================================
fn fetch_binilyrics(title: &str, artist: &str) -> Option<LyricsResult> {
    let client = http_client();
    let resp = client
        .get("https://binilyrics.vercel.app/api/lyrics")
        .query(&[("title", title), ("artist", artist)])
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    parse_generic_lyrics_json(&val, "BiniLyrics", title, artist)
}

// ============================================================================
// Provider 4: Musixmatch (anonymous desktop token + richsynched subtitles)
// ============================================================================
fn musixmatch_token() -> Option<String> {
    let cell = MUSIXMATCH_TOKEN.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock() {
        if let Some((tok, exp)) = guard.as_ref() {
            if *exp > Instant::now() {
                return Some(tok.clone());
            }
        }
    }
    let client = http_client();
    let resp = client
        .get("https://apic-desktop.musixmatch.com/ws/1.1/token.get")
        .header("Cookie", "AWSELBCORS=0; AWSELB=0")
        .query(&[
            ("app_id", "web-desktop-app-v1.0"),
            ("t", "1"),
        ])
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    let token = val["message"]["body"]["user_token"]
        .as_str()
        .filter(|t| !t.is_empty() && !t.contains("UpgradeOnly"))?
        .to_owned();
    if let Ok(mut guard) = cell.lock() {
        *guard = Some((token.clone(), Instant::now() + MUSIXMATCH_TOKEN_TTL));
    }
    Some(token)
}

fn musixmatch_track_matches(
    calls: &Value,
    title: &str,
    artist: &str,
    duration_secs: Option<u64>,
) -> bool {
    let track = &calls["matcher.track.get"]["message"]["body"]["track"];
    if !track.is_object() {
        return false;
    }
    let track_name = track["track_name"].as_str().unwrap_or_default();
    let artist_name = track["artist_name"].as_str().unwrap_or_default();
    let track_length = track["track_length"].as_f64();
    if !title.trim().is_empty() && !fuzzy_title_matches(track_name, title) {
        return false;
    }
    if !artist.trim().is_empty() && !artist_matches(artist_name, artist) {
        return false;
    }
    duration_matches(track_length, duration_secs)
}

fn parse_musixmatch_calls(
    calls: &Value,
    title: &str,
    artist: &str,
    duration_secs: Option<u64>,
) -> Option<LyricsResult> {
    if !musixmatch_track_matches(calls, title, artist, duration_secs) {
        return None;
    }
    if let Some(sub_body) = calls["track.subtitles.get"]["message"]["body"]["subtitle_list"][0]
        ["subtitle"]["subtitle_body"]
        .as_str()
    {
        if let Some(res) = parse_lrc(sub_body, "Musixmatch") {
            return Some(res);
        }
    }
    if let Some(lyrics_body) =
        calls["track.lyrics.get"]["message"]["body"]["lyrics"]["lyrics_body"].as_str()
    {
        if let Some(res) = build_plain_lyrics(lyrics_body, "Musixmatch") {
            return Some(res);
        }
    }
    None
}

fn fetch_musixmatch(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let token = musixmatch_token()?;
    let client = http_client();
    let mut query = vec![
        ("format", "json".to_owned()),
        ("namespace", "lyrics_richsynched".to_owned()),
        ("subtitle_format", "lrc".to_owned()),
        ("app_id", "web-desktop-app-v1.0".to_owned()),
        ("q_track", title.to_owned()),
        ("q_artist", artist.to_owned()),
        ("usertoken", token),
    ];
    if let Some(dur) = duration_secs.filter(|&d| d > 0) {
        query.push(("f_subtitle_length", dur.to_string()));
        query.push(("f_subtitle_length_max_deviation", "10".to_owned()));
    }
    let resp = client
        .get("https://apic-desktop.musixmatch.com/ws/1.1/macro.subtitles.get")
        .header("Cookie", "AWSELBCORS=0; AWSELB=0")
        .query(&query)
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    let calls = &val["message"]["body"]["macro_calls"];
    parse_musixmatch_calls(calls, title, artist, duration_secs)
}

// ============================================================================
// Provider 5: Unison (graceful fallback)
// ============================================================================
fn fetch_unison(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let client = http_client();
    let mut query = vec![("title", title.to_owned()), ("artist", artist.to_owned())];
    if let Some(dur) = duration_secs.filter(|&d| d > 0) {
        query.push(("duration", dur.to_string()));
    }
    let resp = client
        .get("https://api.unisonlyrics.com/v1/lyrics")
        .query(&query)
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    parse_generic_lyrics_json(&val, "Unison", title, artist)
}

// ============================================================================
// Provider 6: NetEase Cloud Music
// ============================================================================
fn fetch_netease(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let client = http_client();
    let keyword = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} {artist}")
    };
    let search_resp = client
        .post("https://music.163.com/api/search/get/web")
        .header("Referer", "https://music.163.com/")
        .form(&[("s", keyword.as_str()), ("type", "1"), ("limit", "5")])
        .send()
        .ok()?;
    let search_json = read_bounded_json(search_resp)?;
    let songs = search_json["result"]["songs"].as_array()?;
    let mut chosen_id: Option<u64> = None;
    for song in songs.iter().take(8) {
        let name = song["name"].as_str().unwrap_or_default();
        if !fuzzy_title_matches(name, title) {
            continue;
        }
        let artist_ok = song["artists"]
            .as_array()
            .is_some_and(|arr| {
                arr.iter().any(|a| {
                    a["name"]
                        .as_str()
                        .is_some_and(|n| artist_matches(n, artist))
                })
            })
            || artist.trim().is_empty();
        if !artist_ok {
            continue;
        }
        let dur_secs = song["duration"].as_f64().map(|ms| ms / 1000.0);
        if !duration_matches(dur_secs, duration_secs) {
            continue;
        }
        if let Some(id) = song["id"].as_u64() {
            chosen_id = Some(id);
            break;
        }
    }
    let song_id = chosen_id?;
    let lyric_resp = client
        .get("https://music.163.com/api/song/lyric")
        .header("Referer", "https://music.163.com/")
        .query(&[
            ("id", song_id.to_string()),
            ("lv", "1".to_owned()),
            ("tv", "-1".to_owned()),
        ])
        .send()
        .ok()?;
    let lyric_json = read_bounded_json(lyric_resp)?;
    let raw_lrc = lyric_json["lrc"]["lyric"].as_str()?;
    if let Some(res) = parse_lrc(raw_lrc, "NetEase Cloud Music") {
        return Some(res);
    }
    // Never display raw LRC metadata/tag blobs as plain lyrics.
    if raw_lrc.contains('[') && raw_lrc.contains(']') {
        return None;
    }
    build_plain_lyrics(raw_lrc, "NetEase Cloud Music")
}

// ============================================================================
// Provider 7: QQ Music
// ============================================================================
fn fetch_qq_music(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let client = http_client();
    let keyword = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} {artist}")
    };
    let search_resp = client
        .get("https://c.y.qq.com/soso/fcgi-bin/client_search_cp")
        .header("Referer", "https://y.qq.com/")
        .query(&[
            ("w", keyword.as_str()),
            ("format", "json"),
            ("n", "5"),
            ("p", "1"),
        ])
        .send()
        .ok()?;
    let search_json = read_bounded_json(search_resp)?;
    let songs = search_json["data"]["song"]["list"].as_array()?;
    let mut chosen_mid: Option<String> = None;
    for song in songs.iter().take(8) {
        let name = song["songname"].as_str().unwrap_or_default();
        if !fuzzy_title_matches(name, title) {
            continue;
        }
        let artist_ok = song["singer"]
            .as_array()
            .is_some_and(|arr| {
                arr.iter().any(|s| {
                    s["name"]
                        .as_str()
                        .is_some_and(|n| artist_matches(n, artist))
                })
            })
            || artist.trim().is_empty();
        if !artist_ok {
            continue;
        }
        let dur_secs = song["interval"].as_f64();
        if !duration_matches(dur_secs, duration_secs) {
            continue;
        }
        if let Some(mid) = song["songmid"].as_str().filter(|m| !m.is_empty()) {
            chosen_mid = Some(mid.to_owned());
            break;
        }
    }
    let songmid = chosen_mid?;
    let lyric_resp = client
        .get("https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg")
        .header("Referer", "https://y.qq.com/")
        .query(&[
            ("songmid", songmid.as_str()),
            ("format", "json"),
            ("nobase64", "1"),
        ])
        .send()
        .ok()?;
    let lyric_json = read_bounded_json(lyric_resp)?;
    let raw = lyric_json["lyric"].as_str()?;
    let decoded = if raw.contains('[') {
        decode_html_entities(raw)
    } else {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(raw.trim())
            .ok()?;
        decode_html_entities(&String::from_utf8(bytes).ok()?)
    };
    if !is_decoded_lyric_text_sane(&decoded) {
        return None;
    }
    let decoded = decoded.trim_start_matches('\u{FEFF}');
    if let Some(res) = parse_lrc(decoded, "QQ Music") {
        return Some(res);
    }
    if decoded.contains('[') && decoded.contains(']') {
        return None;
    }
    build_plain_lyrics(decoded, "QQ Music")
}

// ============================================================================
// Provider 8: KuGou
// ============================================================================
fn fetch_kugou(title: &str, artist: &str, duration_secs: Option<u64>) -> Option<LyricsResult> {
    let client = http_client();
    let keyword = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{artist} - {title}")
    };
    let mut query = vec![
        ("ver", "1".to_owned()),
        ("man", "yes".to_owned()),
        ("client", "pc".to_owned()),
        ("keyword", keyword),
    ];
    if let Some(dur) = duration_secs.filter(|&d| d > 0) {
        query.push(("duration", (dur * 1000).to_string()));
    }
    let search_resp = client
        .get("https://lyrics.kugou.com/search")
        .query(&query)
        .send()
        .ok()?;
    let search_json = read_bounded_json(search_resp)?;
    let candidates = search_json["candidates"].as_array()?;
    let candidate = candidates.iter().take(8).find(|cand| {
        let song_name = cand["song"].as_str().unwrap_or_default();
        let singer = cand["singer"].as_str().unwrap_or_default();
        let dur_secs = cand["duration"].as_f64().map(|ms| ms / 1000.0);
        fuzzy_title_matches(song_name, title)
            && artist_matches(singer, artist)
            && duration_matches(dur_secs, duration_secs)
    })?;
    let id = candidate["id"].as_str()?;
    let accesskey = candidate["accesskey"].as_str()?;
    let dl_resp = client
        .get("https://lyrics.kugou.com/download")
        .query(&[
            ("ver", "1"),
            ("client", "pc"),
            ("id", id),
            ("accesskey", accesskey),
            ("fmt", "lrc"),
            ("charset", "utf8"),
        ])
        .send()
        .ok()?;
    let dl_json = read_bounded_json(dl_resp)?;
    let content_b64 = dl_json["content"].as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(content_b64.trim())
        .ok()?;
    let lrc = String::from_utf8(bytes).ok()?;
    if !is_decoded_lyric_text_sane(&lrc) {
        return None;
    }
    let lrc = lrc.trim_start_matches('\u{FEFF}');
    if let Some(res) = parse_lrc(lrc, "KuGou") {
        return Some(res);
    }
    if lrc.contains('[') && lrc.contains(']') {
        return None;
    }
    build_plain_lyrics(lrc, "KuGou")
}

// ============================================================================
// Provider 9: Genius (search API + clean HTML lyrics extraction)
// ============================================================================
fn fetch_genius(title: &str, artist: &str) -> Option<LyricsResult> {
    let client = http_client();
    let query = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} {artist}")
    };
    let search_resp = client
        .get("https://genius.com/api/search/multi")
        .query(&[("per_page", "5"), ("q", query.as_str())])
        .send()
        .ok()?;
    let search_json = read_bounded_json(search_resp)?;
    let sections = search_json["response"]["sections"].as_array()?;
    let mut song_url: Option<String> = None;
    for section in sections {
        let hits = match section["hits"].as_array() {
            Some(h) => h,
            None => continue,
        };
        for hit in hits {
            if hit["type"].as_str() != Some("song") {
                continue;
            }
            let hit_title = hit["result"]["title"].as_str().unwrap_or_default();
            let hit_artist = hit["result"]["primary_artist"]["name"]
                .as_str()
                .unwrap_or_default();
            if !fuzzy_title_matches(hit_title, title) || !artist_matches(hit_artist, artist) {
                continue;
            }
            if let Some(u) = hit["result"]["url"].as_str() {
                if u.starts_with("https://genius.com/") {
                    song_url = Some(u.to_owned());
                    break;
                }
            }
        }
        if song_url.is_some() {
            break;
        }
    }
    let url = song_url?;
    let page_resp = client.get(&url).send().ok()?;
    let html = read_bounded_text(page_resp)?;
    let extracted = extract_genius_lyrics_html(&html)?;
    build_plain_lyrics(&extracted, "Genius")
}

pub(crate) fn extract_genius_lyrics_html(html: &str) -> Option<String> {
    let marker = "data-lyrics-container=\"true\"";
    let mut collected = String::new();
    let mut search_from = 0usize;

    while let Some(rel) = html[search_from..].find(marker) {
        let attr_pos = search_from + rel;
        let open_end = html[attr_pos..].find('>')? + attr_pos + 1;
        // Walk balanced <div>...</div> tags from open_end
        let mut depth: i32 = 1;
        let mut i = open_end;
        let bytes = html.as_bytes();
        while i < bytes.len() && depth > 0 {
            if bytes[i] == b'<' {
                let tail = &html[i..];
                if tail.len() >= 4 && tail[..4].eq_ignore_ascii_case("<div") {
                    depth += 1;
                    i += 4;
                    continue;
                } else if tail.len() >= 5 && tail[..5].eq_ignore_ascii_case("</div") {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    i += 5;
                    continue;
                }
            }
            i += 1;
        }
        let block = &html[open_end..i];
        let text = html_block_to_plain(block);
        if !text.trim().is_empty() {
            if !collected.is_empty() {
                collected.push('\n');
            }
            collected.push_str(text.trim());
        }
        search_from = i.min(html.len());
        if collected.len() >= MAX_LYRICS_CHARS {
            break;
        }
    }

    let cleaned = strip_genius_header_boilerplate(&collected);
    if cleaned.trim().is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

fn strip_genius_header_boilerplate(raw: &str) -> String {
    let mut lines: Vec<&str> = raw.lines().collect();
    while let Some(first) = lines.first() {
        let t = first.trim();
        let lower = t.to_ascii_lowercase();
        if t.is_empty() {
            lines.remove(0);
            continue;
        }
        let is_contributors_line = lower.contains("contributors")
            && (lower.starts_with(|c: char| c.is_ascii_digit())
                || lower.starts_with("contributor")
                || lower.ends_with("lyrics"));
        let is_translations_line =
            lower == "translations" || lower.starts_with("translations ");
        if is_contributors_line || is_translations_line {
            if let Some(bracket) = t.find('[') {
                if bracket > 0 {
                    lines[0] = &t[bracket..];
                    break;
                }
            }
            lines.remove(0);
            continue;
        }
        break;
    }
    lines.join("\n")
}

fn skip_balanced_div(block: &str, open_end: usize) -> usize {
    let mut depth: i32 = 1;
    let mut i = open_end;
    let bytes = block.as_bytes();
    while i < bytes.len() && depth > 0 {
        if bytes[i] == b'<' {
            let tail = &block[i..];
            if tail.len() >= 4 && tail[..4].eq_ignore_ascii_case("<div") {
                depth += 1;
                i += 4;
                continue;
            } else if tail.len() >= 5 && tail[..5].eq_ignore_ascii_case("</div") {
                depth -= 1;
                if depth == 0 {
                    let close_end = block[i..].find('>').map(|r| i + r + 1).unwrap_or(block.len());
                    return close_end;
                }
                i += 5;
                continue;
            }
        }
        i += 1;
    }
    i
}

fn html_block_to_plain(block: &str) -> String {
    let mut out = String::with_capacity(block.len());
    let mut i = 0usize;
    let bytes = block.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(close_rel) = block[i..].find('>') else {
                break;
            };
            let tag = block[i + 1..i + close_rel].trim().to_ascii_lowercase();
            if tag.starts_with("br") {
                out.push('\n');
            } else if tag.starts_with("div")
                && (tag.contains("data-exclude-from-selection")
                    || tag.contains("lyricsheader__container"))
            {
                // Skip nested Genius lyric header / contributor / translation containers
                i = skip_balanced_div(block, i + close_rel + 1);
                continue;
            }
            i += close_rel + 1;
        } else {
            let next_tag = block[i..].find('<').unwrap_or(block.len() - i);
            out.push_str(&block[i..i + next_tag]);
            i += next_tag;
        }
    }
    decode_html_entities(&out)
}

/// Shared parser for JSON APIs returning `syncedLyrics`, `lrc`, `lines`, or `lyrics`.
/// Rejects error payloads and results whose own title/artist metadata point to a
/// different track, so wrong-provider text is never shown for a song.
fn parse_generic_lyrics_json(val: &Value, source: &str, title: &str, artist: &str) -> Option<LyricsResult> {
    if val.get("error").is_some_and(|e| !e.is_null() && e.as_str() != Some("")) {
        return None;
    }
    if val.get("success").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    for key in ["status", "code", "result"] {
        if let Some(s) = val[key].as_str() {
            if matches!(s.to_ascii_lowercase().as_str(), "error" | "fail" | "failed" | "not_found" | "not found") {
                return None;
            }
        }
    }
    let mut meta_title: Option<&str> = None;
    for key in ["title", "track", "trackName", "track_name", "song", "songName", "name"] {
        if let Some(s) = val[key].as_str() {
            if !s.trim().is_empty() {
                meta_title = Some(s);
                break;
            }
        }
    }
    if let Some(t) = meta_title {
        if !title.trim().is_empty() && !fuzzy_title_matches(t, title) {
            return None;
        }
    }
    let mut meta_artist: Option<&str> = None;
    for key in ["artist", "artistName", "artist_name", "singer", "author", "artistNameString"] {
        if let Some(s) = val[key].as_str() {
            if !s.trim().is_empty() {
                meta_artist = Some(s);
                break;
            }
        }
    }
    if let Some(a) = meta_artist {
        if !artist.trim().is_empty() && !artist_matches(a, artist) {
            return None;
        }
    }
    for key in ["syncedLyrics", "lrc", "synced"] {
        if let Some(lrc) = val[key].as_str() {
            if let Some(res) = parse_lrc(lrc, source) {
                return Some(res);
            }
        }
    }
    if let Some(arr) = val["lines"].as_array().or_else(|| val["Content"].as_array()) {
        let mut lines = Vec::new();
        let mut plain = String::new();
        let mut any_timed = false;
        for entry in arr.iter().take(MAX_LYRIC_LINES) {
            let text = entry["text"]
                .as_str()
                .or_else(|| entry["words"].as_str())
                .or_else(|| entry["Text"].as_str())
                .unwrap_or_default()
                .chars()
                .take(MAX_TEXT_CHARS)
                .collect::<String>();
            if is_junk_lyric_line(&text) {
                continue;
            }
            let start_ms = entry["startTimeMs"]
                .as_u64()
                .or_else(|| entry["start_ms"].as_u64())
                .or_else(|| entry["StartTime"].as_f64().map(|s| (s * 1000.0) as u64));
            if start_ms.is_some() {
                any_timed = true;
            }
            if !text.trim().is_empty() {
                if !plain.is_empty() {
                    plain.push('\n');
                }
                plain.push_str(&text);
            }
            lines.push(LyricLine { start_ms, text });
        }
        if !plain.trim().is_empty() && !lines.is_empty() {
            return Some(LyricsResult {
                lines,
                plain,
                source: strip_source_prefix(source),
                synced: any_timed,
            });
        }
    }
    for key in ["plainLyrics", "lyrics", "plain"] {
        if let Some(text) = val[key].as_str() {
            if let Some(res) = build_plain_lyrics(text, source) {
                return Some(res);
            }
        }
    }
    None
}

fn provider_rank(source: &str) -> usize {
    match source {
        "LRCLIB" => 1,
        "Spicy Lyrics" => 2,
        "BiniLyrics" => 3,
        "Musixmatch" => 4,
        "Unison" => 5,
        "NetEase Cloud Music" => 6,
        "QQ Music" => 7,
        "KuGou" => 8,
        "Genius" => 9,
        _ => 10, // YouTube Music native lyrics
    }
}

/// Picks the best lyrics result: synced (`synced == true`) ALWAYS beats plain (`synced == false`),
/// breaking ties by provider priority rank.
pub(crate) fn pick_best_lyrics(candidates: Vec<LyricsResult>) -> Option<LyricsResult> {
    candidates.into_iter().min_by_key(|res| {
        let unsynced_penalty = if res.synced { 0usize } else { 1usize };
        (unsynced_penalty, provider_rank(&res.source))
    })
}

/// Two-phase lyrics collector:
/// - Phase 1 (`fast_wait`): waits on external providers BEFORE invoking `fallback_native`.
///   As soon as a top-priority synced result (`synced && provider_rank <= 4`) arrives, returns
///   immediately without calling `fallback_native`.
/// - Phase 2: only if no top-priority synced result arrived within `fast_wait`, invokes
///   `fallback_native` (YouTube Music native lyrics) and drains remaining provider responses up
///   to `overall_deadline`.
fn collect_lyrics_two_phase<F>(
    rx: &mpsc::Receiver<(usize, Option<LyricsResult>)>,
    expected: usize,
    fast_wait: Duration,
    overall_deadline: Duration,
    clean_title: &str,
    clean_artist: &str,
    fallback_native: F,
) -> Vec<LyricsResult>
where
    F: FnOnce() -> Option<LyricsResult>,
{
    let start = Instant::now();
    let deadline = start + overall_deadline;
    let fast_wait_deadline = start + fast_wait;
    let mut candidates: Vec<LyricsResult> = Vec::new();
    let mut received = 0usize;

    let push_if_plausible = |maybe: Option<LyricsResult>, candidates: &mut Vec<LyricsResult>| {
        if let Some(mut res) = maybe {
            res.source = strip_source_prefix(&res.source);
            if is_plausible_lyrics_for_query(&res, clean_title, clean_artist) {
                candidates.push(res);
            }
        }
    };
    let has_top_priority_synced = |candidates: &[LyricsResult]| -> bool {
        candidates
            .iter()
            .any(|c| c.synced && provider_rank(&c.source) <= 4)
    };

    // Phase 1 fast-wait: collect external providers before touching YouTube Music native lyrics.
    while received < expected {
        while let Ok((_, maybe)) = rx.try_recv() {
            received += 1;
            push_if_plausible(maybe, &mut candidates);
        }
        if has_top_priority_synced(&candidates) || received >= expected {
            break;
        }
        let Some(remaining) = fast_wait_deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match rx.recv_timeout(remaining) {
            Ok((_, maybe)) => {
                received += 1;
                push_if_plausible(maybe, &mut candidates);
                while let Ok((_, more)) = rx.try_recv() {
                    received += 1;
                    push_if_plausible(more, &mut candidates);
                }
                if has_top_priority_synced(&candidates) {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                received = expected;
                break;
            }
        }
    }

    // Phase 2 fallback: only if no top-priority synced result arrived in Phase 1.
    if !has_top_priority_synced(&candidates) {
        if let Some(native) = fallback_native() {
            push_if_plausible(Some(native), &mut candidates);
        }

        while received < expected {
            while let Ok((_, maybe)) = rx.try_recv() {
                received += 1;
                push_if_plausible(maybe, &mut candidates);
            }
            if has_top_priority_synced(&candidates) || received >= expected {
                break;
            }
            // If we already have *some* synced result, wait only briefly for a higher-ranked one
            let effective_deadline = if candidates.iter().any(|c| c.synced) {
                deadline.min(Instant::now() + Duration::from_millis(300))
            } else {
                deadline
            };
            let Some(remaining) = effective_deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            match rx.recv_timeout(remaining) {
                Ok((_, maybe)) => {
                    received += 1;
                    push_if_plausible(maybe, &mut candidates);
                    while let Ok((_, more)) = rx.try_recv() {
                        received += 1;
                        push_if_plausible(more, &mut candidates);
                    }
                    if has_top_priority_synced(&candidates) {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break;
                }
            }
        }
    }

    candidates
}

impl Account {
    /// Concurrent multi-provider lyrics fetcher with time-synced (`synced: true`) priority
    /// over plain lyrics. Queries LRCLIB, Spicy Lyrics, BiniLyrics, Musixmatch, Unison,
    /// NetEase Cloud Music, QQ Music, KuGou, Genius concurrently with a 450 ms fast-wait
    /// before falling back to YouTube Music native lyrics.
    pub fn get_lyrics_multi(
        &self,
        video_id: String,
        title: String,
        artist: String,
        duration_secs: Option<u64>,
    ) -> Result<LyricsResult, String> {
        let clean_title = clean_query_title(&title);
        let clean_artist = clean_query_artist(&artist);
        let has_valid_id = crate::music::valid_id(&video_id);
        if !has_valid_id && clean_title.is_empty() {
            return Err("Invalid track identifier".into());
        }

        let authenticated = self.has_authenticated_session().unwrap_or(false);
        let key_id = if has_valid_id {
            format!("{video_id}:{clean_title}:{clean_artist}")
        } else {
            format!("meta:{clean_title}:{clean_artist}")
        };
        let key = cache_key(authenticated, "lyrics_multi", &key_id);
        if let Some(CachedResponse::LyricsResult(cached)) = self.cache_get(&key) {
            if is_plausible_lyrics_for_query(&cached, &clean_title, &clean_artist) {
                return Ok(cached);
            }
        }

        let (tx, rx) = mpsc::channel::<(usize, Option<LyricsResult>)>();
        let mut expected = 0usize;

        if !clean_title.is_empty() {
            // Initialize the shared HTTP client once before spawning workers to avoid OnceLock contention.
            let _ = http_client();
            // Spawn all 9 external providers concurrently (with LRCLIB /api/get + /api/search in parallel).
            // Each uses the shared HTTP client with tight connect/request timeouts so no worker ever hangs.
            type ProviderJob = (usize, Box<dyn FnOnce() -> Option<LyricsResult> + Send>);
            let providers: Vec<ProviderJob> = vec![
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (1, Box::new(move || fetch_lrclib_get(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (1, Box::new(move || fetch_lrclib_search(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (2, Box::new(move || fetch_spicy_lyrics(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (3, Box::new(move || fetch_binilyrics(&t, &a)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (4, Box::new(move || fetch_musixmatch(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (5, Box::new(move || fetch_unison(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (6, Box::new(move || fetch_netease(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (7, Box::new(move || fetch_qq_music(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (8, Box::new(move || fetch_kugou(&t, &a, duration_secs)))
                },
                {
                    let (t, a) = (clean_title.clone(), clean_artist.clone());
                    (9, Box::new(move || fetch_genius(&t, &a)))
                },
            ];
            expected = providers.len();
            for (rank, job) in providers {
                let tx_clone = tx.clone();
                let _ = thread::Builder::new()
                    .name(format!("lyrics-p{rank}"))
                    .spawn(move || {
                        let res = job();
                        let _ = tx_clone.send((rank, res));
                    });
            }
        }
        drop(tx);

        let fast_wait = if LYRICS_POOL_WARMED.load(std::sync::atomic::Ordering::Relaxed) {
            FAST_SYNCED_WAIT
        } else {
            COLD_FAST_SYNCED_WAIT
        };
        let candidates = collect_lyrics_two_phase(
            &rx,
            expected,
            fast_wait,
            OVERALL_LYRICS_DEADLINE,
            &clean_title,
            &clean_artist,
            || {
                if has_valid_id {
                    self.get_lyrics(video_id).ok()
                } else {
                    None
                }
            },
        );
        if expected > 0 {
            LYRICS_POOL_WARMED.store(true, std::sync::atomic::Ordering::Relaxed);
        }

        let best =
            pick_best_lyrics(candidates).ok_or_else(|| "Lyrics are not available for this track".to_string())?;
        self.cache_put(key, CachedResponse::LyricsResult(best.clone()));
        Ok(best)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_parser_handles_centiseconds_milliseconds_multi_timestamps_and_offset() {
        let sample = "\
[ti:Test Song]
[ar:Test Artist]
[offset:500]
[00:01.50]First line
[00:05.250][01:02.00]Repeated chorus
[00:10:20]Colon fractional <00:10.50>inline tag
[00:15]Whole second
";
        let res = parse_lrc(sample, "Source: LRCLIB").expect("valid LRC");
        assert!(res.synced);
        assert_eq!(res.source, "LRCLIB");
        assert_eq!(res.lines.len(), 5);
        // Sorted by start_ms with -500ms offset applied
        assert_eq!(res.lines[0].start_ms, Some(1_000));
        assert_eq!(res.lines[0].text, "First line");
        assert_eq!(res.lines[1].start_ms, Some(4_750));
        assert_eq!(res.lines[1].text, "Repeated chorus");
        assert_eq!(res.lines[2].start_ms, Some(9_700));
        assert_eq!(res.lines[2].text, "Colon fractional inline tag");
        assert_eq!(res.lines[3].start_ms, Some(14_500));
        assert_eq!(res.lines[3].text, "Whole second");
        assert_eq!(res.lines[4].start_ms, Some(61_500));
        assert_eq!(res.lines[4].text, "Repeated chorus");
    }

    #[test]
    fn strip_source_prefix_prevents_double_source_labels() {
        assert_eq!(strip_source_prefix("Source: Musixmatch"), "Musixmatch");
        assert_eq!(strip_source_prefix("source:  LyricFind "), "LyricFind");
        assert_eq!(strip_source_prefix("Source: Source: LRCLIB"), "LRCLIB");
        assert_eq!(strip_source_prefix("LRCLIB"), "LRCLIB");
    }

    #[test]
    fn synced_lyrics_always_win_over_plain_lyrics_regardless_of_provider_rank() {
        let plain_lrclib = LyricsResult {
            lines: vec![LyricLine {
                start_ms: None,
                text: "Plain line".into(),
            }],
            plain: "Plain line".into(),
            source: "LRCLIB".into(),
            synced: false,
        };
        let synced_netease = LyricsResult {
            lines: vec![LyricLine {
                start_ms: Some(1200),
                text: "Synced line".into(),
            }],
            plain: "Synced line".into(),
            source: "NetEase Cloud Music".into(),
            synced: true,
        };
        let best = pick_best_lyrics(vec![plain_lrclib, synced_netease]).unwrap();
        assert!(best.synced);
        assert_eq!(best.source, "NetEase Cloud Music");
    }

    #[test]
    fn query_cleaners_strip_youtube_noise_and_genius_html_extracts_clean_text() {
        assert_eq!(
            clean_query_title("Get Lucky (Official Audio) [HD]"),
            "Get Lucky"
        );
        assert_eq!(clean_query_artist("Daft Punk - Topic"), "Daft Punk");

        let html = r#"
            <html><body>
            <div class="Lyrics__Container" data-lyrics-container="true">
                <div data-exclude-from-selection="true">123 Contributors</div>
                Like the legend of the phoenix<br/>All ends with beginnings<br>It&#x27;s &amp; true
            </div>
            </body></html>
        "#;
        let extracted = extract_genius_lyrics_html(html).unwrap();
        assert_eq!(
            extracted,
            "Like the legend of the phoenix\nAll ends with beginnings\nIt's & true"
        );
    }

    #[test]
    fn title_artist_matching_rejects_wrong_songs_and_lrc_filters_credit_noise() {
        assert!(fuzzy_title_matches("Starboy (Official Audio)", "Starboy"));
        assert!(!fuzzy_title_matches("Go Hard", "Go"));
        assert!(fuzzy_title_matches("Go", "Go"));
        assert!(artist_matches("The Weeknd, Daft Punk", "The Weeknd"));
        assert!(!artist_matches("Random Karaoke Band", "The Weeknd"));

        let noisy_lrc = "\
[00:00.00]作词 : Someone
[00:00.50]作曲 : Someone Else
[00:01.00]
[00:02.00]Real first line
[00:02.00]Real first line
[00:05.00]Second line
";
        let res = parse_lrc(noisy_lrc, "KuGou").expect("valid cleaned LRC");
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].text, "Real first line");
        assert_eq!(res.lines[1].text, "Second line");
    }

    #[test]
    fn plain_lyrics_builder_rejects_markup_json_metadata_and_placeholders() {
        assert!(build_plain_lyrics("<html><body>Not lyrics</body></html>", "X").is_none());
        assert!(build_plain_lyrics("{\"error\":\"not found\"}", "X").is_none());
        assert!(build_plain_lyrics("[ti:Song]\n[ar:Artist]\n[by:Someone]", "X").is_none());
        assert!(build_plain_lyrics("纯音乐，请欣赏", "X").is_none());
        assert!(build_plain_lyrics("No lyrics available for this track.", "X").is_none());
        let cleaned = build_plain_lyrics("Source: LyricFind\nhttps://example.com\nReal lyric line", "X").unwrap();
        assert_eq!(cleaned.lines.len(), 1);
        assert_eq!(cleaned.lines[0].text, "Real lyric line");
    }

    #[test]
    fn generic_json_parser_rejects_wrong_track_and_error_payloads() {
        let ok = serde_json::json!({
            "title": "Starlight",
            "artist": "Luna",
            "plainLyrics": "Line one\nLine two"
        });
        assert!(parse_generic_lyrics_json(&ok, "Test", "Starlight", "Luna").is_some());

        let wrong_track = serde_json::json!({
            "title": "Totally Different Song",
            "artist": "Someone Else",
            "lyrics": "Random unrelated text"
        });
        assert!(parse_generic_lyrics_json(&wrong_track, "Test", "Starlight", "Luna").is_none());

        let error_payload = serde_json::json!({"error": "rate limited", "lyrics": "Retry later"});
        assert!(parse_generic_lyrics_json(&error_payload, "Test", "Starlight", "Luna").is_none());
    }

    #[test]
    fn netease_ndjson_credit_lines_are_stripped() {
        let lrc = "\
[00:00.00]{\"t\":0,\"c\":[{\"tx\":\"作词: \"},{\"tx\":\"Jane\"}]}
[00:01.00][\"credit\",\"arr\"]
[00:03.00]Actual first lyric line
[00:06.00]Actual second lyric line
";
        let synced = parse_lrc(lrc, "NetEase Cloud Music").expect("valid synced");
        assert_eq!(synced.lines.len(), 2);
        assert_eq!(synced.lines[0].text, "Actual first lyric line");
        assert_eq!(synced.lines[1].text, "Actual second lyric line");

        let plain = "\
{\"t\":0,\"c\":[{\"tx\":\"作曲: \"},{\"tx\":\"John\"}]}
Real verse one
Real verse two
";
        let res = build_plain_lyrics(plain, "NetEase Cloud Music").expect("valid plain");
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].text, "Real verse one");
    }

    #[test]
    fn musixmatch_strips_commercial_footer_and_rejects_wrong_track() {
        let ok_calls = serde_json::json!({
            "matcher.track.get": {
                "message": {
                    "body": {
                        "track": {
                            "track_name": "Blinding Lights",
                            "artist_name": "The Weeknd",
                            "track_length": 200
                        }
                    }
                }
            },
            "track.lyrics.get": {
                "message": {
                    "body": {
                        "lyrics": {
                            "lyrics_body": "I've been tryna call\nI've been on my own for long enough\n******* This Lyrics is NOT for Commercial use *******\n... (1409624581234)"
                        }
                    }
                }
            }
        });
        let res = parse_musixmatch_calls(&ok_calls, "Blinding Lights", "The Weeknd", Some(200))
            .expect("matching track should succeed");
        assert_eq!(res.lines.len(), 2);
        assert!(!res.plain.contains("Commercial use"));
        assert!(!res.plain.contains("1409624581234"));

        let wrong_calls = serde_json::json!({
            "matcher.track.get": {
                "message": {
                    "body": {
                        "track": {
                            "track_name": "Completely Wrong Song",
                            "artist_name": "Other Artist",
                            "track_length": 180
                        }
                    }
                }
            },
            "track.lyrics.get": {
                "message": {
                    "body": {
                        "lyrics": {
                            "lyrics_body": "Wrong lyrics line one\nWrong lyrics line two"
                        }
                    }
                }
            }
        });
        assert!(
            parse_musixmatch_calls(&wrong_calls, "Blinding Lights", "The Weeknd", Some(200))
                .is_none()
        );
    }

    #[test]
    fn genius_html_strips_nested_header_and_contributors_boilerplate() {
        let html = r#"
            <div data-lyrics-container="true">
                <div class="LyricsHeader__Container-sc-abc">
                    <div><span>42 Contributors</span></div>
                    <div><span>Translations</span></div>
                </div>
                98 ContributorsMy Song Lyrics
                [Verse 1]<br/>Hello from the other side<br/>Singing loud tonight
            </div>
        "#;
        let extracted = extract_genius_lyrics_html(html).expect("extracted genius lyrics");
        assert!(!extracted.contains("Contributors"));
        assert!(!extracted.contains("Translations"));
        assert!(extracted.contains("[Verse 1]"));
        assert!(extracted.contains("Hello from the other side"));
    }

    #[test]
    fn gibberish_and_binary_guards_reject_corrupt_lyrics() {
        assert!(!is_decoded_lyric_text_sane("krc1binarydatahere"));
        assert!(!is_decoded_lyric_text_sane("\u{FEFF}hi\u{FFFD}bad"));
        assert!(is_decoded_lyric_text_sane("\u{FEFF}[00:01.00]Clean line"));

        let replacement_chars = LyricsResult {
            lines: vec![LyricLine {
                start_ms: None,
                text: "bad \u{FFFD}\u{FFFD} text".into(),
            }],
            plain: "bad \u{FFFD}\u{FFFD} text".into(),
            source: "KuGou".into(),
            synced: false,
        };
        assert!(!is_valid_lyrics_result(&replacement_chars));

        let b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/==extra";
        let base64_blob = LyricsResult {
            lines: vec![LyricLine {
                start_ms: None,
                text: b64.into(),
            }],
            plain: b64.into(),
            source: "QQ Music".into(),
            synced: false,
        };
        assert!(!is_valid_lyrics_result(&base64_blob));

        let json_punct = LyricsResult {
            lines: vec![LyricLine {
                start_ms: None,
                text: "{a=1;b=[2,3];c=<4>;}".into(),
            }],
            plain: "{a=1;b=[2,3];c=<4>;}".into(),
            source: "NetEase Cloud Music".into(),
            synced: false,
        };
        assert!(!is_valid_lyrics_result(&json_punct));

        let control_char = LyricsResult {
            lines: vec![LyricLine {
                start_ms: None,
                text: "hello\x07world".into(),
            }],
            plain: "hello\x07world".into(),
            source: "LRCLIB".into(),
            synced: false,
        };
        assert!(!is_valid_lyrics_result(&control_char));

        let valid = LyricsResult {
            lines: vec![LyricLine {
                start_ms: Some(1000),
                text: "Walking down the quiet street".into(),
            }],
            plain: "Walking down the quiet street".into(),
            source: "LRCLIB".into(),
            synced: true,
        };
        assert!(is_valid_lyrics_result(&valid));
    }

    #[test]
    fn script_mismatch_guard_rejects_cjk_for_english_query_but_keeps_cjk_queries() {
        let cjk_res = LyricsResult {
            lines: vec![
                LyricLine {
                    start_ms: Some(1000),
                    text: "这是一首中文歌曲的歌词".into(),
                },
                LyricLine {
                    start_ms: Some(4000),
                    text: "我们一起唱着歌走过春天".into(),
                },
            ],
            plain: "这是一首中文歌曲的歌词\n我们一起唱着歌走过春天".into(),
            source: "NetEase Cloud Music".into(),
            synced: true,
        };
        assert!(!is_plausible_lyrics_for_query(&cjk_res, "Bohemian Rhapsody", "Queen"));
        assert!(is_plausible_lyrics_for_query(&cjk_res, "晴天", "周杰伦"));
    }

    #[test]
    fn diacritic_folding_and_edition_suffix_stripping() {
        assert_eq!(clean_query_title("Time (Remastered 2011)"), "Time");
        assert_eq!(clean_query_title("Heroes (2017 Remaster)"), "Heroes");
        assert_eq!(clean_query_title("Song [Remastered] (Explicit)"), "Song");
        assert_eq!(clean_query_title("Track (Deluxe Edition)"), "Track");
        assert_eq!(clean_query_title("Hit - Radio Edit"), "Hit");
        assert_eq!(clean_query_title("Classic - Remastered 2009"), "Classic");
        assert!(fuzzy_title_matches("Café del Mar", "Cafe del Mar"));
        assert!(artist_matches("Beyoncé", "Beyonce"));
    }

    #[test]
    fn phase1_fast_wait_returns_immediately_without_calling_native_fallback() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (tx, rx) = mpsc::channel();
        let tx_slow = tx.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            let _ = tx.send((
                1,
                Some(LyricsResult {
                    lines: vec![LyricLine {
                        start_ms: Some(1000),
                        text: "Fast synced line".into(),
                    }],
                    plain: "Fast synced line".into(),
                    source: "LRCLIB".into(),
                    synced: true,
                }),
            ));
        });
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            let _ = tx_slow.send((9, None));
        });

        let fallback_called = AtomicBool::new(false);
        let started = Instant::now();
        let candidates = collect_lyrics_two_phase(
            &rx,
            2,
            Duration::from_millis(450),
            Duration::from_millis(2800),
            "Starboy",
            "The Weeknd",
            || {
                fallback_called.store(true, Ordering::SeqCst);
                None
            },
        );
        let elapsed = started.elapsed();

        assert!(
            !fallback_called.load(Ordering::SeqCst),
            "YouTube Music native fallback must NOT be called when top-priority synced arrives in Phase 1"
        );
        assert!(
            elapsed < Duration::from_millis(250),
            "Phase 1 should return immediately on synced hit, took {elapsed:?}"
        );
        let best = pick_best_lyrics(candidates).expect("LRCLIB result");
        assert!(best.synced);
        assert_eq!(best.source, "LRCLIB");
    }

    #[test]
    fn phase2_calls_native_fallback_when_no_top_priority_synced_arrives_in_fast_wait() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (tx, rx) = mpsc::channel();
        let tx_late = tx.clone();
        // Provider 1 returns only plain lyrics during Phase 1
        let _ = tx.send((
            9,
            Some(LyricsResult {
                lines: vec![LyricLine {
                    start_ms: None,
                    text: "Plain genius line".into(),
                }],
                plain: "Plain genius line".into(),
                source: "Genius".into(),
                synced: false,
            }),
        ));
        drop(tx);
        // Provider 2 arrives after fast_wait with synced lyrics
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            let _ = tx_late.send((
                1,
                Some(LyricsResult {
                    lines: vec![LyricLine {
                        start_ms: Some(2000),
                        text: "Late synced line".into(),
                    }],
                    plain: "Late synced line".into(),
                    source: "LRCLIB".into(),
                    synced: true,
                }),
            ));
        });

        let fallback_called = AtomicBool::new(false);
        let candidates = collect_lyrics_two_phase(
            &rx,
            2,
            Duration::from_millis(60),
            Duration::from_millis(1000),
            "Starboy",
            "The Weeknd",
            || {
                fallback_called.store(true, Ordering::SeqCst);
                Some(LyricsResult {
                    lines: vec![LyricLine {
                        start_ms: None,
                        text: "Native YT Music line".into(),
                    }],
                    plain: "Native YT Music line".into(),
                    source: "LyricFind".into(),
                    synced: false,
                })
            },
        );

        assert!(
            fallback_called.load(Ordering::SeqCst),
            "Phase 2 must call native fallback when Phase 1 finishes without top-priority synced"
        );
        let best = pick_best_lyrics(candidates).expect("best result");
        assert!(best.synced);
        assert_eq!(best.source, "LRCLIB");
    }
}
