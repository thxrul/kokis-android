//! Animated (motion) album cover resolver for Apple Music artwork.
//!
//! Pipeline:
//! 1. Apple Music public web bundle yields the short-lived `AMPWebPlay` bearer token
//!    (cached in memory until shortly before it expires; never written to disk).
//! 2. `amp-api.music.apple.com` combined search (`types=songs,albums&limit=10&extend=editorialVideo`)
//!    checks `results.albums.data` for an immediate square `editorialVideo` match, and otherwise
//!    collects up to 5 distinct qualifying album IDs from `results.songs.data` ordered by score.
//! 3. Candidate album IDs are batch-fetched in one call (`albums?ids=...&extend=editorialVideo`)
//!    and checked in candidate score order.
//! 4. The master HLS playlist is parsed for the best H.264 (`avc1`) square variant; that variant
//!    playlist is fetched for its `#EXT-X-MAP` or `.mp4` URI (falling back to `...-.mp4` only if
//!    no `.mp4` URI is present).
//!
//! Only MP4 URLs on `https://mvod.itunes.apple.com/` are returned. Results are cached in memory
//! (6h positive, 5m confirmed negative; transient errors are never cached).
use crate::artwork::{clean_artwork_artist, clean_artwork_title, normalize_match_text, score_candidate};
use crate::Account;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::Read,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;

const MOTION_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const MOTION_REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_HTML_BYTES: usize = 4 * 1024 * 1024;
const MAX_JS_BYTES: usize = 16 * 1024 * 1024;
const MAX_M3U8_BYTES: usize = 256 * 1024;
const MOTION_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const APPLE_MUSIC_HOST: &str = "music.apple.com";
const MOTION_HOST: &str = "mvod.itunes.apple.com";
const AMP_API_HOST: &str = "amp-api.music.apple.com";
const MOTION_POSITIVE_TTL: Duration = Duration::from_secs(6 * 3600);
const MOTION_NEGATIVE_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_CACHE_ENTRIES: usize = 96;
const PREFERRED_MIN_WIDTH: u32 = 480;
const PREFERRED_MAX_WIDTH: u32 = 1080;
const MAX_CANDIDATE_ALBUMS: usize = 5;
const EXACT_ALBUM_BONUS: i32 = 30;
const MAX_JS_BUNDLES: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionArtwork {
    pub url: String,
    pub width: u32,
}

struct CacheEntry {
    value: Option<MotionArtwork>,
    expires: Instant,
}

enum ResolveOutcome {
    Found(MotionArtwork),
    NotFound,
    TransientError,
}

static MOTION_CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
static APPLE_TOKEN: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
static MOTION_HTTP: OnceLock<Client> = OnceLock::new();

fn http_client() -> &'static Client {
    MOTION_HTTP.get_or_init(|| {
        Client::builder()
            .connect_timeout(MOTION_CONNECT_TIMEOUT)
            .timeout(MOTION_REQUEST_TIMEOUT)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(3))
            .user_agent(MOTION_UA)
            .build()
            .expect("motion artwork HTTP client")
    })
}

fn log_motion(track: &str, step: &str, detail: &str) {
    eprintln!("[motion] track={track} step={step} detail={detail}");
}

fn read_bounded(mut resp: reqwest::blocking::Response, limit: usize) -> Option<Vec<u8>> {
    if !resp.status().is_success() {
        return None;
    }
    let mut buf = Vec::new();
    resp.by_ref()
        .take((limit + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.is_empty() || buf.len() > limit {
        return None;
    }
    Some(buf)
}

fn read_json(resp: reqwest::blocking::Response) -> Option<Value> {
    serde_json::from_slice(&read_bounded(resp, MAX_JSON_BYTES)?).ok()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// Decodes the payload (second segment) of a JWT as UTF-8 text.
pub(crate) fn decode_jwt_payload(token: &str) -> Option<String> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    let _signature = parts.next()?;
    if parts.next().is_some() || payload.is_empty() {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(payload.as_bytes()).ok()?;
    String::from_utf8(bytes).ok()
}

/// Finds the Apple Music web bearer token (`iss` = `AMPWebPlay`) inside a JS bundle.
pub(crate) fn extract_apple_bearer(js: &str) -> Option<String> {
    let bytes = js.as_bytes();
    let mut i = 0usize;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 3] == b"eyJ"
            && (i == 0 || !is_token_char(bytes[i - 1]))
        {
            let mut end = i;
            let max_end = (i + 1200).min(bytes.len());
            while end < max_end && is_token_char(bytes[end]) {
                end += 1;
            }
            let candidate = &js[i..end];
            if candidate.matches('.').count() == 2 {
                if let Some(payload) = decode_jwt_payload(candidate) {
                    if payload.contains("AMPWebPlay") {
                        return Some(candidate.to_owned());
                    }
                }
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    None
}

/// Lists candidate Apple Music JS bundle URLs from a page's HTML, index bundle first.
pub(crate) fn js_bundle_urls(html: &str) -> Vec<String> {
    let base = Url::parse(&format!("https://{APPLE_MUSIC_HOST}/")).ok();
    let mut out: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find("src=") {
        rest = &rest[pos + 4..];
        let Some(quote) = rest.chars().next() else {
            break;
        };
        if quote != '"' && quote != '\'' {
            continue;
        }
        let after = &rest[quote.len_utf8()..];
        let Some(end) = after.find(quote) else {
            break;
        };
        let raw = &after[..end];
        rest = &after[end..];
        if raw.len() > 512 || !raw.split('?').next().unwrap_or("").ends_with(".js") {
            continue;
        }
        let Some(base) = base.as_ref() else {
            continue;
        };
        let Ok(resolved) = base.join(raw) else {
            continue;
        };
        if resolved.scheme() != "https" || resolved.host_str() != Some(APPLE_MUSIC_HOST) {
            continue;
        }
        let url = resolved.to_string();
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out.sort_by_key(|u| if u.contains("/index") { 0 } else { 1 });
    out.truncate(MAX_JS_BUNDLES);
    out
}

/// Extracts the album id from an Apple Music catalog song URL.
pub(crate) fn album_id_from_song_url(raw: &str) -> Option<String> {
    let (_, after) = raw.split_once("/album/")?;
    let (_, after_slug) = after.split_once('/')?;
    let digits: String = after_slug
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.is_empty() || digits.len() > 20 {
        return None;
    }
    Some(digits)
}

fn min_match_score(target_artist: &str) -> i32 {
    if normalize_match_text(target_artist).is_empty() {
        40
    } else {
        55
    }
}

fn extract_motion_video_from_item(item: &Value) -> Option<String> {
    let obj = item["attributes"]["editorialVideo"].as_object()?;
    let preferred = [
        "motionDetailSquare",
        "motionSquareVideo1x1",
        "motionDetailSquareVideo",
        "motionSquareVideo",
    ];
    let mut candidates: Vec<&str> = Vec::new();
    for key in preferred {
        if let Some(v) = obj.get(key).and_then(|v| v.get("video")).and_then(Value::as_str) {
            candidates.push(v);
        }
    }
    for (key, value) in obj {
        let lower = key.to_ascii_lowercase();
        if !lower.contains("square") && !lower.contains("1x1") {
            continue;
        }
        if let Some(v) = value.get("video").and_then(Value::as_str) {
            if !candidates.contains(&v) {
                candidates.push(v);
            }
        }
    }
    for raw in candidates {
        if let Some(clean) = validate_hls_master_url(raw) {
            return Some(clean);
        }
    }
    None
}

/// Checks `results.albums.data` from a combined amp-api search for a matching album
/// that already carries a square `editorialVideo` URL.
pub(crate) fn extract_direct_album_motion_url(
    val: &Value,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Option<String> {
    let albums = val["results"]["albums"]["data"].as_array()?;
    let min_score = min_match_score(target_artist);
    let norm_target_album = target_album
        .map(normalize_match_text)
        .filter(|s| !s.is_empty());
    let mut best: Option<(i32, String)> = None;

    for item in albums.iter().take(10) {
        let Some(video_url) = extract_motion_video_from_item(item) else {
            continue;
        };
        let attrs = &item["attributes"];
        let cand_album = attrs["name"].as_str().unwrap_or_default();
        let cand_artist = attrs["artistName"].as_str().unwrap_or_default();
        let score_by_title = score_candidate(
            cand_album,
            cand_artist,
            Some(cand_album),
            target_title,
            target_artist,
            target_album,
        );
        let score_by_album = target_album
            .filter(|ta| !ta.trim().is_empty())
            .map(|ta| {
                score_candidate(
                    cand_album,
                    cand_artist,
                    Some(cand_album),
                    ta,
                    target_artist,
                    Some(ta),
                )
            })
            .unwrap_or(0);
        let mut score = score_by_title.max(score_by_album);
        if let Some(ref ta) = norm_target_album {
            if normalize_match_text(cand_album) == *ta {
                score += EXACT_ALBUM_BONUS;
            }
        }
        if score < min_score {
            continue;
        }
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, video_url));
        }
    }
    best.map(|(_, url)| url)
}

/// Collects up to 5 distinct qualifying album IDs from an amp-api song search response,
/// ordered by exact `target_album` match first and then descending `score_candidate`.
pub(crate) fn parse_amp_search_album_ids(
    val: &Value,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Vec<String> {
    let Some(songs) = val["results"]["songs"]["data"].as_array() else {
        return Vec::new();
    };
    let min_score = min_match_score(target_artist);
    let norm_target_album = target_album
        .map(normalize_match_text)
        .filter(|s| !s.is_empty());

    let mut ranked: Vec<(bool, i32, String)> = Vec::new();
    let mut best_by_id: HashMap<String, (bool, i32)> = HashMap::new();

    for item in songs.iter().take(10) {
        let attrs = &item["attributes"];
        let album_id = attrs["url"]
            .as_str()
            .and_then(album_id_from_song_url)
            .or_else(|| {
                item["relationships"]["albums"]["data"]
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(|a| a["id"].as_str())
                    .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                    .map(str::to_owned)
            });
        let Some(album_id) = album_id else {
            continue;
        };
        let cand_title = attrs["name"].as_str().unwrap_or_default();
        let cand_artist = attrs["artistName"].as_str().unwrap_or_default();
        let cand_album = attrs["albumName"].as_str();
        let mut score = score_candidate(
            cand_title,
            cand_artist,
            cand_album,
            target_title,
            target_artist,
            target_album,
        );
        if score < min_score {
            continue;
        }
        let exact_album = match (&norm_target_album, cand_album) {
            (Some(ta), Some(ca)) => normalize_match_text(ca) == *ta,
            _ => false,
        };
        if exact_album {
            score += EXACT_ALBUM_BONUS;
        }
        let entry = (exact_album, score);
        if best_by_id
            .get(&album_id)
            .is_none_or(|prev| entry > *prev)
        {
            best_by_id.insert(album_id.clone(), entry);
        }
    }

    for (id, (exact_album, score)) in best_by_id {
        ranked.push((exact_album, score, id));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
    ranked
        .into_iter()
        .take(MAX_CANDIDATE_ALBUMS)
        .map(|(_, _, id)| id)
        .collect()
}

/// Picks the best matching album id from an amp-api song search response.
#[cfg(test)]
pub(crate) fn parse_amp_search_album_id(
    val: &Value,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Option<String> {
    parse_amp_search_album_ids(val, target_title, target_artist, target_album)
        .into_iter()
        .next()
}

/// Extracts the square editorial motion video (HLS master playlist) from an amp-api album response.
#[cfg(test)]
pub(crate) fn extract_motion_video_url(album_json: &Value) -> Option<String> {
    let first = album_json["data"].as_array()?.first()?;
    extract_motion_video_from_item(first)
}

/// Iterates candidate album IDs in priority order and returns the first album from a
/// batch `/v1/catalog/us/albums?ids=...` response that has a valid square `editorialVideo`.
pub(crate) fn pick_motion_video_from_batch(
    batch_json: &Value,
    ordered_ids: &[String],
) -> Option<String> {
    let data = batch_json["data"].as_array()?;
    let mut by_id: HashMap<&str, &Value> = HashMap::new();
    for item in data {
        if let Some(id) = item["id"].as_str() {
            by_id.insert(id, item);
        }
    }
    for id in ordered_ids {
        if let Some(item) = by_id.get(id.as_str()) {
            if let Some(url) = extract_motion_video_from_item(item) {
                return Some(url);
            }
        }
    }
    None
}

fn validate_hls_master_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some(MOTION_HOST)
        || url.username() != ""
        || url.port().is_some()
    {
        return None;
    }
    if !url.path().ends_with(".m3u8") {
        return None;
    }
    Some(url.to_string())
}

/// Splits an `#EXT-X-STREAM-INF:` attribute list on commas outside double quotes.
fn split_m3u8_attrs(attrs: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut in_quotes = false;
    let mut start = 0usize;
    for (idx, ch) in attrs.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                let piece = attrs[start..idx].trim();
                if !piece.is_empty() {
                    parts.push(piece);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = attrs[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn is_near_square(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let (lo, hi) = (width.min(height), width.max(height));
    hi * 10 <= lo * 11
}

/// Parses an HLS master playlist and picks the best H.264 (`avc1`) square variant
/// (width == height or within 10% aspect ratio).
/// Preference: smallest width in `480..=1080`, else largest `< 480`, else smallest `> 1080`.
pub(crate) fn parse_master_m3u8(master: &str, base_url: &str) -> Option<(String, u32)> {
    let base = Url::parse(base_url).ok()?;
    let mut attrs: Option<&str> = None;
    let mut best_mid: Option<(u32, String)> = None;
    let mut best_lo: Option<(u32, String)> = None;
    let mut best_over: Option<(u32, String)> = None;

    for line in master.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            attrs = Some(rest);
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(attr) = attrs.take() else {
            continue;
        };
        let parts = split_m3u8_attrs(attr);
        let codecs = parts
            .iter()
            .find_map(|part| part.strip_prefix("CODECS="))
            .unwrap_or_default()
            .trim_matches('"')
            .to_ascii_lowercase();
        if !codecs.contains("avc1") {
            continue;
        }
        let Some(res) = parts
            .iter()
            .find_map(|part| part.strip_prefix("RESOLUTION="))
        else {
            continue;
        };
        let Some((w_str, h_str)) = res.split_once('x') else {
            continue;
        };
        let (Ok(width), Ok(height)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) else {
            continue;
        };
        if !is_near_square(width, height) {
            continue;
        }
        let Ok(joined) = base.join(line) else {
            continue;
        };
        let uri = joined.to_string();
        if (PREFERRED_MIN_WIDTH..=PREFERRED_MAX_WIDTH).contains(&width) {
            if best_mid.as_ref().is_none_or(|(w, _)| width < *w) {
                best_mid = Some((width, uri));
            }
        } else if width < PREFERRED_MIN_WIDTH {
            if best_lo.as_ref().is_none_or(|(w, _)| width > *w) {
                best_lo = Some((width, uri));
            }
        } else if best_over.as_ref().is_none_or(|(w, _)| width < *w) {
            best_over = Some((width, uri));
        }
    }
    best_mid
        .or(best_lo)
        .or(best_over)
        .map(|(w, u)| (u, w))
}

/// Validates a direct animated-cover MP4 URL (must be HTTPS on `mvod.itunes.apple.com`).
pub(crate) fn validate_motion_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some(MOTION_HOST)
        || url.username() != ""
        || url.port().is_some()
    {
        return None;
    }
    if !url.path().ends_with(".mp4") {
        return None;
    }
    Some(url.to_string())
}

/// Extracts an MP4 URI from a variant `.m3u8` playlist by inspecting `#EXT-X-MAP:URI="..."`
/// or the first non-comment `.mp4` URI line, resolving relative URIs against `variant_url`,
/// and enforcing `validate_motion_url`.
pub(crate) fn parse_variant_m3u8_mp4(variant_m3u8: &str, variant_url: &str) -> Option<String> {
    let base = Url::parse(variant_url).ok()?;
    let mut map_uri: Option<&str> = None;
    let mut segment_uri: Option<&str> = None;

    for raw_line in variant_m3u8.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            if map_uri.is_none() {
                for part in split_m3u8_attrs(rest) {
                    if let Some(val) = part.strip_prefix("URI=") {
                        let unquoted = val.trim_matches('"').trim();
                        if !unquoted.is_empty() {
                            map_uri = Some(unquoted);
                            break;
                        }
                    }
                }
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if segment_uri.is_none() {
            let path_part = line.split('?').next().unwrap_or(line);
            if path_part.to_ascii_lowercase().ends_with(".mp4") {
                segment_uri = Some(line);
            }
        }
    }

    for candidate in [map_uri, segment_uri].into_iter().flatten() {
        if let Ok(resolved) = base.join(candidate) {
            if let Some(valid) = validate_motion_url(resolved.as_str()) {
                return Some(valid);
            }
        }
    }
    None
}

/// Converts an HLS variant playlist URL (`.../X.m3u8`) into its direct MP4 (`.../X-.mp4`).
pub(crate) fn variant_to_mp4_url(variant_url: &str) -> Option<String> {
    let url = Url::parse(variant_url).ok()?;
    if url.scheme() != "https" || url.host_str() != Some(MOTION_HOST) {
        return None;
    }
    let path = url.path().strip_suffix(".m3u8")?;
    let candidate = format!("https://{MOTION_HOST}{path}-.mp4");
    validate_motion_url(&candidate)
}

fn primary_artist(artist: &str) -> Option<String> {
    for sep in [",", "&", "/", " x ", " X "] {
        if let Some((first, _)) = artist.split_once(sep) {
            let trimmed = first.trim();
            if !trimmed.is_empty() && trimmed != artist.trim() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn amp_headers(token: &str) -> reqwest::header::HeaderMap {
    use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, ORIGIN, REFERER};
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&format!("Bearer {token}")) {
        headers.insert(AUTHORIZATION, v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("https://{APPLE_MUSIC_HOST}")) {
        headers.insert(ORIGIN, v);
    }
    if let Ok(v) = HeaderValue::from_str(&format!("https://{APPLE_MUSIC_HOST}/")) {
        headers.insert(REFERER, v);
    }
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    headers
}

fn token_cache() -> &'static Mutex<Option<(String, Instant)>> {
    APPLE_TOKEN.get_or_init(|| Mutex::new(None))
}

fn cached_token() -> Option<String> {
    let guard = token_cache().lock().ok()?;
    let (token, expires) = guard.as_ref()?;
    if Instant::now() < *expires {
        Some(token.clone())
    } else {
        None
    }
}

fn clear_cached_token() {
    if let Ok(mut guard) = token_cache().lock() {
        *guard = None;
    }
}

fn token_expiry(token: &str) -> Instant {
    let fallback = Duration::from_secs(6 * 3600);
    let now = unix_now();
    let ttl = decode_jwt_payload(token)
        .and_then(|p| serde_json::from_str::<Value>(&p).ok())
        .and_then(|v| v["exp"].as_u64())
        .filter(|exp| *exp > now + 3600)
        .map(|exp| Duration::from_secs((exp - now).saturating_sub(3600).min(7 * 86_400)))
        .unwrap_or(fallback);
    Instant::now() + ttl
}

fn fetch_apple_token() -> Option<String> {
    if let Some(token) = cached_token() {
        return Some(token);
    }
    let page = http_client()
        .get(format!("https://{APPLE_MUSIC_HOST}/us/browse"))
        .header("Accept", "text/html,application/xhtml+xml")
        .send()
        .ok()?;
    let html = String::from_utf8_lossy(&read_bounded(page, MAX_HTML_BYTES)?).into_owned();
    for bundle in js_bundle_urls(&html) {
        let Ok(resp) = http_client()
            .get(&bundle)
            .header("Accept", "*/*")
            .header("Referer", format!("https://{APPLE_MUSIC_HOST}/"))
            .send()
        else {
            continue;
        };
        let Some(body) = read_bounded(resp, MAX_JS_BYTES) else {
            continue;
        };
        let js = String::from_utf8_lossy(&body);
        if let Some(token) = extract_apple_bearer(&js) {
            let expires = token_expiry(&token);
            if let Ok(mut guard) = token_cache().lock() {
                *guard = Some((token.clone(), expires));
            }
            return Some(token);
        }
    }
    None
}

/// Sends a GET request to amp-api. On HTTP 401 or 403, clears the cached bearer token,
/// fetches a fresh token once, and retries the request.
fn amp_get_json(url: &str, query: &[(&str, &str)], token: &mut String) -> Result<Value, String> {
    for attempt in 0..2 {
        let resp = http_client()
            .get(url)
            .query(query)
            .headers(amp_headers(token))
            .send()
            .map_err(|e| format!("network: {e}"))?;
        let status = resp.status();
        if (status.as_u16() == 401 || status.as_u16() == 403) && attempt == 0 {
            clear_cached_token();
            let refreshed = fetch_apple_token()
                .ok_or_else(|| format!("http {status}, token refresh failed"))?;
            *token = refreshed;
            continue;
        }
        if !status.is_success() {
            return Err(format!("http {status}"));
        }
        return read_json(resp).ok_or_else(|| "invalid json".to_string());
    }
    Err("unauthorized".to_string())
}

fn fetch_amp_search(term: &str, token: &mut String) -> Result<Value, String> {
    let url = format!("https://{AMP_API_HOST}/v1/catalog/us/search");
    amp_get_json(
        &url,
        &[
            ("term", term),
            ("types", "songs,albums"),
            ("limit", "10"),
            ("extend", "editorialVideo"),
        ],
        token,
    )
}

fn fetch_amp_albums_batch(ids: &[String], token: &mut String) -> Result<Value, String> {
    let joined = ids.join(",");
    let url = format!("https://{AMP_API_HOST}/v1/catalog/us/albums");
    amp_get_json(
        &url,
        &[("ids", joined.as_str()), ("extend", "editorialVideo")],
        token,
    )
}

fn resolve_master_url_from_search(
    val: &Value,
    clean_title: &str,
    clean_artist: &str,
    clean_album: Option<&str>,
    token: &mut String,
    track_label: &str,
) -> Result<Option<String>, ()> {
    if let Some(direct) =
        extract_direct_album_motion_url(val, clean_title, clean_artist, clean_album)
    {
        return Ok(Some(direct));
    }
    let album_ids = parse_amp_search_album_ids(val, clean_title, clean_artist, clean_album);
    if album_ids.is_empty() {
        return Ok(None);
    }
    let batch = match fetch_amp_albums_batch(&album_ids, token) {
        Ok(json) => json,
        Err(err) => {
            log_motion(track_label, "search_http_error", &format!("batch albums: {err}"));
            return Err(());
        }
    };
    Ok(pick_motion_video_from_batch(&batch, &album_ids))
}

fn resolve_motion(
    video_id: Option<&str>,
    title: &str,
    artist: &str,
    album: Option<&str>,
) -> ResolveOutcome {
    let clean_title = clean_artwork_title(title);
    let clean_artist = clean_artwork_artist(artist);
    let clean_album = album
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(160).collect::<String>());
    let track_label = format!(
        "{} - {} ({})",
        clean_artist,
        clean_title,
        video_id.unwrap_or("none")
    );

    if clean_title.is_empty() && clean_artist.is_empty() {
        log_motion(&track_label, "no_query", "empty title and artist");
        return ResolveOutcome::NotFound;
    }

    let term = match (clean_title.is_empty(), clean_artist.is_empty()) {
        (false, false) => format!("{clean_title} {clean_artist}"),
        (false, true) => clean_title.clone(),
        (true, false) => clean_artist.clone(),
        (true, true) => String::new(),
    };

    let Some(mut token) = fetch_apple_token() else {
        log_motion(&track_label, "token_failed", "unable to extract AMPWebPlay bearer");
        return ResolveOutcome::TransientError;
    };

    let first_search = match fetch_amp_search(&term, &mut token) {
        Ok(json) => json,
        Err(err) => {
            log_motion(&track_label, "search_http_error", &err);
            return ResolveOutcome::TransientError;
        }
    };

    let direct_match = extract_direct_album_motion_url(
        &first_search,
        &clean_title,
        &clean_artist,
        clean_album.as_deref(),
    );
    let first_ids = parse_amp_search_album_ids(
        &first_search,
        &clean_title,
        &clean_artist,
        clean_album.as_deref(),
    );

    let master_url = if let Some(url) = direct_match {
        Some(url)
    } else if !first_ids.is_empty() {
        match fetch_amp_albums_batch(&first_ids, &mut token) {
            Ok(batch) => pick_motion_video_from_batch(&batch, &first_ids),
            Err(err) => {
                log_motion(&track_label, "search_http_error", &format!("batch albums: {err}"));
                return ResolveOutcome::TransientError;
            }
        }
    } else if let Some(first_artist) = primary_artist(&clean_artist) {
        let retry_term = if clean_title.is_empty() {
            first_artist.clone()
        } else {
            format!("{clean_title} {first_artist}")
        };
        let retry_search = match fetch_amp_search(&retry_term, &mut token) {
            Ok(json) => json,
            Err(err) => {
                log_motion(&track_label, "search_http_error", &format!("retry: {err}"));
                return ResolveOutcome::TransientError;
            }
        };
        match resolve_master_url_from_search(
            &retry_search,
            &clean_title,
            &clean_artist,
            clean_album.as_deref(),
            &mut token,
            &track_label,
        ) {
            Ok(url) => url,
            Err(()) => return ResolveOutcome::TransientError,
        }
    } else {
        log_motion(&track_label, "no_album_match", &format!("term={term}"));
        return ResolveOutcome::NotFound;
    };

    let Some(master_url) = master_url else {
        if first_ids.is_empty() {
            log_motion(&track_label, "no_album_match", "no qualifying album after retry");
        } else {
            log_motion(
                &track_label,
                "no_editorial_video",
                &format!("checked {} candidates", first_ids.len()),
            );
        }
        return ResolveOutcome::NotFound;
    };

    let Ok(resp) = http_client().get(&master_url).send() else {
        log_motion(&track_label, "master_m3u8_failed", "request error");
        return ResolveOutcome::TransientError;
    };
    let Some(master_bytes) = read_bounded(resp, MAX_M3U8_BYTES) else {
        log_motion(&track_label, "master_m3u8_failed", "bad status or size");
        return ResolveOutcome::TransientError;
    };
    let master = String::from_utf8_lossy(&master_bytes).into_owned();
    let Some((variant_url, width)) = parse_master_m3u8(&master, &master_url) else {
        log_motion(&track_label, "master_m3u8_failed", "no suitable avc1 square variant");
        return ResolveOutcome::NotFound;
    };

    let Ok(var_resp) = http_client().get(&variant_url).send() else {
        log_motion(&track_label, "variant_mp4_failed", "variant request error");
        return ResolveOutcome::TransientError;
    };
    let Some(var_bytes) = read_bounded(var_resp, MAX_M3U8_BYTES) else {
        log_motion(&track_label, "variant_mp4_failed", "variant bad status or size");
        return ResolveOutcome::TransientError;
    };
    let variant_m3u8 = String::from_utf8_lossy(&var_bytes);
    let mp4_url = parse_variant_m3u8_mp4(&variant_m3u8, &variant_url)
        .or_else(|| variant_to_mp4_url(&variant_url));
    let Some(url) = mp4_url.and_then(|u| validate_motion_url(&u)) else {
        log_motion(&track_label, "variant_mp4_failed", "no valid mp4 uri");
        return ResolveOutcome::NotFound;
    };

    log_motion(&track_label, "ok", &format!("width={width}"));
    ResolveOutcome::Found(MotionArtwork { url, width })
}

impl Account {
    /// Resolves an animated Apple Music cover (MP4 URL) for a track.
    /// Returns `Ok(None)` when the track has no matching album motion artwork.
    pub fn get_animated_artwork(
        &self,
        video_id: String,
        title: String,
        artist: String,
        album: Option<String>,
    ) -> Result<Option<MotionArtwork>, String> {
        if title.trim().is_empty() && artist.trim().is_empty() {
            return Ok(None);
        }
        let cache_key = if video_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && !video_id.is_empty()
        {
            format!("motion:{video_id}")
        } else {
            format!(
                "motion:meta:{}|{}",
                title.trim().to_ascii_lowercase(),
                artist.trim().to_ascii_lowercase()
            )
        };
        let cache = MOTION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(entry) = guard.get(&cache_key) {
                if Instant::now() < entry.expires {
                    return Ok(entry.value.clone());
                }
            }
        }
        let outcome = resolve_motion(Some(&video_id), &title, &artist, album.as_deref());
        let (value, ttl) = match outcome {
            ResolveOutcome::Found(m) => (Some(m), Some(MOTION_POSITIVE_TTL)),
            ResolveOutcome::NotFound => (None, Some(MOTION_NEGATIVE_TTL)),
            ResolveOutcome::TransientError => (None, None),
        };
        if let Some(ttl) = ttl {
            if let Ok(mut guard) = cache.lock() {
                if guard.len() >= MAX_CACHE_ENTRIES {
                    guard.retain(|_, e| Instant::now() < e.expires);
                    if guard.len() >= MAX_CACHE_ENTRIES {
                        if let Some(oldest) = guard
                            .iter()
                            .min_by_key(|(_, e)| e.expires)
                            .map(|(k, _)| k.clone())
                        {
                            guard.remove(&oldest);
                        }
                    }
                }
                guard.insert(
                    cache_key,
                    CacheEntry {
                        value: value.clone(),
                        expires: Instant::now() + ttl,
                    },
                );
            }
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_jwt(payload: &str) -> String {
        let header = URL_SAFE_NO_PAD.encode(b"{\"alg\":\"ES256\",\"kid\":\"test\"}");
        let body = URL_SAFE_NO_PAD.encode(payload.as_bytes());
        format!("{header}.{body}.c2lnbmF0dXJl")
    }

    #[test]
    fn extracts_ampwebplay_bearer_from_js_bundle() {
        let other = fake_jwt("{\"iss\":\"OtherService\"}");
        let amp = fake_jwt("{\"iss\":\"AMPWebPlay\",\"exp\":2000000000}");
        let js = format!("const a=\"x{other}y\";const b=['{amp}'];var c=1;");
        assert_eq!(extract_apple_bearer(&js), Some(amp));
        assert_eq!(extract_apple_bearer("no tokens here"), None);
    }

    #[test]
    fn lists_js_bundles_with_index_first() {
        let html = r#"<script src="https://music.apple.com/assets/vendor~1.js"></script>
<script src="/assets/index~CWTSFbAeD8.js"></script>
<script src="https://evil.example/assets/index~bad.js"></script>
<script src="/assets/app.css"></script>"#;
        let urls = js_bundle_urls(html);
        assert_eq!(
            urls,
            vec![
                "https://music.apple.com/assets/index~CWTSFbAeD8.js".to_string(),
                "https://music.apple.com/assets/vendor~1.js".to_string()
            ]
        );
    }

    #[test]
    fn picks_best_album_id_from_amp_song_search() {
        let val: Value = serde_json::from_str(
            r#"{"results":{"songs":{"data":[
              {"attributes":{"name":"Roxanne (Remix)","artistName":"Other Guy","albumName":"Remixes","url":"https://music.apple.com/us/album/remixes/111?i=1"}},
              {"attributes":{"name":"Roxanne","artistName":"The Police","albumName":"Outlandos d'Amour","url":"https://music.apple.com/us/album/outlandos-damour/222?i=2"}}
            ]}}}"#,
        )
        .unwrap();
        assert_eq!(
            parse_amp_search_album_id(&val, "Roxanne", "The Police", None),
            Some("222".into())
        );
        assert_eq!(parse_amp_search_album_id(&val, "Nothing", "Nobody", None), None);
        assert_eq!(
            album_id_from_song_url("https://music.apple.com/us/album/from-zero/1766137049?i=1766137051"),
            Some("1766137049".into())
        );
        assert_eq!(album_id_from_song_url("https://music.apple.com/us/artist/x/1"), None);
    }

    #[test]
    fn multi_candidate_album_selection_falls_back_to_second_with_editorial_video() {
        let search: Value = serde_json::from_str(
            r#"{"results":{"songs":{"data":[
              {"attributes":{"name":"Everlong","artistName":"Foo Fighters","albumName":"The Colour and the Shape","url":"https://music.apple.com/us/album/the-colour-and-the-shape/111?i=1"}},
              {"attributes":{"name":"Everlong","artistName":"Foo Fighters","albumName":"Greatest Hits","url":"https://music.apple.com/us/album/greatest-hits/222?i=2"}},
              {"attributes":{"name":"Everlong (Remix)","artistName":"DJ Someone","albumName":"Club Hits","url":"https://music.apple.com/us/album/club-hits/333?i=3"}}
            ]}}}"#,
        )
        .unwrap();
        let ids = parse_amp_search_album_ids(
            &search,
            "Everlong",
            "Foo Fighters",
            Some("The Colour and the Shape"),
        );
        assert_eq!(ids, vec!["111".to_string(), "222".to_string()]);

        // Top candidate #111 lacks editorialVideo; #222 has it.
        let batch: Value = serde_json::from_str(
            r#"{"data":[
              {"id":"222","attributes":{"editorialVideo":{"motionSquareVideo1x1":{"video":"https://mvod.itunes.apple.com/itunes-assets/hits_square.m3u8"}}}},
              {"id":"111","attributes":{}}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            pick_motion_video_from_batch(&batch, &ids),
            Some("https://mvod.itunes.apple.com/itunes-assets/hits_square.m3u8".into())
        );
    }

    #[test]
    fn extracts_direct_album_motion_url_from_search_albums() {
        let search: Value = serde_json::from_str(
            r#"{"results":{"albums":{"data":[
              {"id":"999","attributes":{"name":"After Hours","artistName":"The Weeknd","editorialVideo":{
                "motionDetailSquare":{"video":"https://mvod.itunes.apple.com/after_hours.m3u8"}
              }}}
            ]},"songs":{"data":[]}}}"#,
        )
        .unwrap();
        assert_eq!(
            extract_direct_album_motion_url(
                &search,
                "Blinding Lights",
                "The Weeknd",
                Some("After Hours")
            ),
            Some("https://mvod.itunes.apple.com/after_hours.m3u8".into())
        );
    }

    #[test]
    fn extracts_square_editorial_video_url_case_insensitive_keys() {
        let val: Value = serde_json::from_str(
            r#"{"data":[{"attributes":{"editorialVideo":{
              "motionDetailSquare":{"video":"https://mvod.itunes.apple.com/itunes-assets/HLSVideo221/v4/58/41/70/P915447347_default.m3u8"},
              "motionDetailWide":{"video":"https://mvod.itunes.apple.com/wide.m3u8"}
            }}}]}"#,
        )
        .unwrap();
        assert_eq!(
            extract_motion_video_url(&val),
            Some("https://mvod.itunes.apple.com/itunes-assets/HLSVideo221/v4/58/41/70/P915447347_default.m3u8".into())
        );
        let one_by_one: Value = serde_json::from_str(
            r#"{"data":[{"attributes":{"editorialVideo":{
              "custom_1x1_loop":{"video":"https://mvod.itunes.apple.com/one_by_one.m3u8"}
            }}}]}"#,
        )
        .unwrap();
        assert_eq!(
            extract_motion_video_url(&one_by_one),
            Some("https://mvod.itunes.apple.com/one_by_one.m3u8".into())
        );
        let empty: Value = serde_json::from_str(r#"{"data":[{"attributes":{}}]}"#).unwrap();
        assert_eq!(extract_motion_video_url(&empty), None);
    }

    #[test]
    fn master_m3u8_handles_quoted_codecs_and_square_aspect() {
        let master = "#EXTM3U\n\
#EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=486x486,CODECS=\"avc1.64001f,mp4a.40.2\"\n\
low.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=4000000,RESOLUTION=768x768,CODECS=\"avc1.64001f,mp4a.40.2\"\n\
https://mvod.itunes.apple.com/base/P915_Anull_video_gr240_sdr_768x768.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=640x360,CODECS=\"avc1.64001f\"\n\
wide.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=2160x2160,CODECS=\"hvc1.1.6.L150\"\n\
hevc.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=1200000,RESOLUTION=408x408,CODECS=\"hvc1.1.6.L93\"\n\
hevc408.m3u8\n";
        let (uri, width) = parse_master_m3u8(
            master,
            "https://mvod.itunes.apple.com/itunes-assets/P915_default.m3u8",
        )
        .unwrap();
        assert_eq!(width, 486);
        assert_eq!(uri, "https://mvod.itunes.apple.com/itunes-assets/low.m3u8");

        // Without a >=480 H.264 square variant, the largest smaller H.264 square variant wins.
        let small = "#EXTM3U\n\
#EXT-X-STREAM-INF:RESOLUTION=360x360,CODECS=\"avc1.4d401e,mp4a.40.2\"\n\
a/a.m3u8\n\
#EXT-X-STREAM-INF:RESOLUTION=456x456,CODECS=\"avc1.4d401e\"\n\
a/b.m3u8\n\
#EXT-X-STREAM-INF:RESOLUTION=1920x1080,CODECS=\"avc1.640028\"\n\
a/wide.m3u8\n\
#EXT-X-STREAM-INF:RESOLUTION=2160x2160,CODECS=\"hvc1.1.6.L150\"\n\
a/c.m3u8\n";
        let (uri, width) =
            parse_master_m3u8(small, "https://mvod.itunes.apple.com/x/master.m3u8").unwrap();
        assert_eq!(width, 456);
        assert_eq!(uri, "https://mvod.itunes.apple.com/x/a/b.m3u8");

        // Only >1080 wide non-square returns None.
        let only_wide = "#EXTM3U\n\
#EXT-X-STREAM-INF:RESOLUTION=1280x720,CODECS=\"avc1.64001f\"\n\
wide.m3u8\n";
        assert_eq!(
            parse_master_m3u8(only_wide, "https://mvod.itunes.apple.com/x/m.m3u8"),
            None
        );
    }

    #[test]
    fn parse_variant_m3u8_mp4_supports_ext_x_map_direct_and_rejects_evil_hosts() {
        let base = "https://mvod.itunes.apple.com/itunes-assets/v4/58/41/70/P915_768x768.m3u8";
        let with_map = "#EXTM3U\n\
#EXT-X-VERSION:7\n\
#EXT-X-MAP:URI=\"P915_768x768_init.mp4\",BYTERANGE=\"720@0\"\n\
#EXTINF:5.0,\n\
segment0.m4s\n";
        assert_eq!(
            parse_variant_m3u8_mp4(with_map, base),
            Some("https://mvod.itunes.apple.com/itunes-assets/v4/58/41/70/P915_768x768_init.mp4".into())
        );

        let with_direct_mp4 = "#EXTM3U\n\
#EXTINF:8.0,\n\
loop_video.mp4\n";
        assert_eq!(
            parse_variant_m3u8_mp4(with_direct_mp4, base),
            Some("https://mvod.itunes.apple.com/itunes-assets/v4/58/41/70/loop_video.mp4".into())
        );

        let with_evil_host = "#EXTM3U\n\
#EXT-X-MAP:URI=\"https://evil.example/video.mp4\"\n\
https://mvod.itunes.apple.com.evil.example/loop.mp4\n";
        assert_eq!(parse_variant_m3u8_mp4(with_evil_host, base), None);

        // Fallback works when playlist has no .mp4 URI.
        let no_mp4 = "#EXTM3U\n#EXTINF:5.0,\nseg0.ts\n";
        assert_eq!(parse_variant_m3u8_mp4(no_mp4, base), None);
        assert_eq!(
            variant_to_mp4_url(base),
            Some("https://mvod.itunes.apple.com/itunes-assets/v4/58/41/70/P915_768x768-.mp4".into())
        );
    }

    #[test]
    fn variant_m3u8_becomes_direct_mp4_on_allowlisted_host() {
        let variant = "https://mvod.itunes.apple.com/itunes-assets/HLSVideo221/v4/58/41/70/P915447347_Anull_video_gr240_sdr_768x768.m3u8";
        assert_eq!(
            variant_to_mp4_url(variant),
            Some("https://mvod.itunes.apple.com/itunes-assets/HLSVideo221/v4/58/41/70/P915447347_Anull_video_gr240_sdr_768x768-.mp4".into())
        );
        assert_eq!(variant_to_mp4_url("https://evil.example/a.m3u8"), None);
        assert_eq!(variant_to_mp4_url("http://mvod.itunes.apple.com/a.m3u8"), None);
        assert!(validate_motion_url("https://mvod.itunes.apple.com/a.mp4").is_some());
        assert!(validate_motion_url("https://mvod.itunes.apple.com/a.m3u8").is_none());
        assert!(validate_motion_url("https://mvod.itunes.apple.com.evil.example/a.mp4").is_none());
        assert!(validate_motion_url("https://mvod.itunes.apple.com:8443/a.mp4").is_none());
        assert!(validate_motion_url("https://user@mvod.itunes.apple.com/a.mp4").is_none());
    }
}
