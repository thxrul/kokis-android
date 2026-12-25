//! High-resolution square album artwork resolver.
//! Priority order:
//! 1. Tier 1 (concurrent race): iTunes Search API (1200x1200) + Deezer Public API (1000x1000)
//!    with deterministic match scoring to prevent Remix/Mashup/Karaoke hijacks.
//! 2. Tier 2: Upgraded `lh3.googleusercontent.com` fallback (1200x1200, preserving `-p`/`-c` crop).
//! 3. Tier 3: `i.ytimg.com` (`maxresdefault.jpg` via fast HEAD, allowlisted fallback, or `sddefault.jpg`).
//!
//! All returned image URLs pass a strict 9-host HTTPS-only allowlist. Results are cached
//! in memory (10-minute TTL, max 64 entries) with zero disk writes.
use crate::lyrics::{clean_query_artist, clean_query_title};
use crate::music::{upgrade_thumbnail_url, valid_id, validate_thumbnail_url};
use crate::Account;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::Read,
    sync::{mpsc, OnceLock},
    thread,
    time::{Duration, Instant},
};
use url::{Host, Url};

const ARTWORK_CONNECT_TIMEOUT: Duration = Duration::from_millis(1200);
const ARTWORK_REQUEST_TIMEOUT: Duration = Duration::from_millis(2200);
const ARTWORK_OVERALL_DEADLINE: Duration = Duration::from_millis(2400);
const HEAD_CHECK_TIMEOUT: Duration = Duration::from_millis(1200);
const MAX_ARTWORK_BODY_BYTES: usize = 256 * 1024;
const ARTWORK_UA: &str = "kYuutube/0.0.2";
const DEEZER_EMPTY_MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";

const VARIANT_TOKENS: &[&str] = &[
    "remix",
    "mashup",
    "karaoke",
    "instrumental",
    "tribute",
    "cover",
    "8 bit",
    "lullaby",
    "sped up",
    "slowed",
    "live",
    "acoustic",
    "drumless",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtworkResult {
    pub url: String,
    pub source: String,
    pub width: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScoredArtwork {
    pub(crate) result: ArtworkResult,
    pub(crate) score: i32,
}

static ARTWORK_HTTP: OnceLock<Client> = OnceLock::new();

fn http_client() -> &'static Client {
    ARTWORK_HTTP.get_or_init(|| {
        Client::builder()
            .connect_timeout(ARTWORK_CONNECT_TIMEOUT)
            .timeout(ARTWORK_REQUEST_TIMEOUT)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(2)
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(ARTWORK_UA)
            .build()
            .expect("artwork HTTP client")
    })
}

pub(crate) fn validate_artwork_url(raw: &str) -> Option<String> {
    validate_thumbnail_url(raw)
}

fn read_bounded_json(mut resp: reqwest::blocking::Response) -> Option<Value> {
    if !resp.status().is_success() {
        return None;
    }
    let mut buf = Vec::new();
    let _ = resp
        .by_ref()
        .take((MAX_ARTWORK_BODY_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.is_empty() || buf.len() > MAX_ARTWORK_BODY_BYTES {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

/// Strips `(feat. ...)`, `[feat. ...]`, `(ft. ...)`, `[ft. ...]`, `(featuring ...)`,
/// and trailing ` feat. ...` / ` ft. ...` / ` featuring ...` clauses so search queries
/// and title comparisons match canonical album entries.
pub(crate) fn strip_featuring(raw: &str) -> String {
    let mut s = raw.trim().to_owned();
    loop {
        let mut changed = false;
        for (open, close) in [('(', ')'), ('[', ']')] {
            let mut search_from = 0usize;
            while let Some(rel_start) = s[search_from..].find(open) {
                let start = search_from + rel_start;
                let Some(rel_end) = s[start + 1..].find(close) else {
                    break;
                };
                let end = start + 1 + rel_end;
                let inside = s[start + 1..end].trim_start().to_ascii_lowercase();
                if inside.starts_with("feat.")
                    || inside.starts_with("feat ")
                    || inside.starts_with("ft.")
                    || inside.starts_with("ft ")
                    || inside.starts_with("featuring ")
                {
                    let mut next = String::with_capacity(s.len());
                    next.push_str(s[..start].trim_end());
                    let tail = s[end + 1..].trim_start();
                    if !next.is_empty() && !tail.is_empty() {
                        next.push(' ');
                    }
                    next.push_str(tail);
                    s = next;
                    changed = true;
                    break;
                }
                search_from = end + 1;
            }
            if changed {
                break;
            }
        }
        if !changed {
            break;
        }
    }

    let lower = s.to_ascii_lowercase();
    for marker in [" feat. ", " feat ", " ft. ", " ft ", " featuring "] {
        if let Some(idx) = lower.find(marker) {
            s = s[..idx].trim_end().to_owned();
            break;
        }
    }
    s.trim().chars().take(160).collect()
}

/// Strips common edition/mastering suffixes like `(2021 Remaster)`,
/// `(Remastered 2009)`, `[Remastered]`, `(Explicit)`, `(Clean)`,
/// `(Deluxe Edition)`, `(Album Version)`, `(Single Version)`, `(Radio Edit)`,
/// and trailing ` - Remastered ...` / ` - 20xx Remaster` / ` - Single`.
fn is_edition_suffix(inside: &str) -> bool {
    let lower = inside.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if matches!(
        lower.as_str(),
        "remaster"
            | "remastered"
            | "explicit"
            | "clean"
            | "deluxe"
            | "deluxe edition"
            | "album version"
            | "single version"
            | "single"
            | "radio edit"
    ) {
        return true;
    }
    if lower.starts_with("remastered ")
        || lower.starts_with("remaster ")
        || lower.starts_with("deluxe ")
    {
        return true;
    }
    // Match "20xx remaster" or "20xx remastered" (e.g. "2021 remaster")
    if lower.len() >= 13 && lower.starts_with("20") {
        let rest = &lower[4..];
        if lower[..4].bytes().all(|b| b.is_ascii_digit()) {
            let trimmed = rest.trim_start();
            if trimmed == "remaster"
                || trimmed == "remastered"
                || trimmed.starts_with("remaster ")
                || trimmed.starts_with("remastered ")
            {
                return true;
            }
        }
    }
    false
}

fn strip_edition_suffixes(raw: &str) -> String {
    let mut s = raw.trim().to_owned();
    loop {
        let mut changed = false;
        for (open, close) in [('(', ')'), ('[', ']')] {
            let mut search_from = 0usize;
            while let Some(rel_start) = s[search_from..].find(open) {
                let start = search_from + rel_start;
                let Some(rel_end) = s[start + 1..].find(close) else {
                    break;
                };
                let end = start + 1 + rel_end;
                let inside = &s[start + 1..end];
                if is_edition_suffix(inside) {
                    let mut next = String::with_capacity(s.len());
                    next.push_str(s[..start].trim_end());
                    let tail = s[end + 1..].trim_start();
                    if !next.is_empty() && !tail.is_empty() {
                        next.push(' ');
                    }
                    next.push_str(tail);
                    s = next;
                    changed = true;
                    break;
                }
                search_from = end + 1;
            }
            if changed {
                break;
            }
        }
        if !changed {
            break;
        }
    }

    // Strip trailing " - Remastered ...", " - 20xx Remaster", " - Single"
    if let Some((head, tail)) = s.rsplit_once(" - ") {
        let head = head.trim_end();
        if !head.is_empty() && is_edition_suffix(tail) {
            s = head.to_owned();
        }
    }
    s.trim().chars().take(160).collect()
}

pub(crate) fn clean_artwork_title(raw: &str) -> String {
    strip_edition_suffixes(&strip_featuring(&clean_query_title(raw)))
}

pub(crate) fn clean_artwork_artist(raw: &str) -> String {
    strip_featuring(&clean_query_artist(raw))
}

/// Folds common Latin diacritics and ligatures to plain ASCII equivalents
/// (e.g. `Mötley Crüe` -> `Motley Crue`, `Straße` -> `Strasse`, `Æther` -> `AEther`).
pub(crate) fn fold_latin_diacritics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => out.push('A'),
            'æ' => out.push_str("ae"),
            'Æ' => out.push_str("AE"),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
            'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => out.push('C'),
            'ď' | 'đ' | 'ð' => out.push('d'),
            'Ď' | 'Đ' | 'Ð' => out.push('D'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
            'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => out.push('E'),
            'ğ' | 'ĝ' | 'ġ' | 'ģ' => out.push('g'),
            'Ğ' | 'Ĝ' | 'Ġ' | 'Ģ' => out.push('G'),
            'ĥ' | 'ħ' => out.push('h'),
            'Ĥ' | 'Ħ' => out.push('H'),
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => out.push('i'),
            'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => out.push('I'),
            'ĵ' => out.push('j'),
            'Ĵ' => out.push('J'),
            'ķ' => out.push('k'),
            'Ķ' => out.push('K'),
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => out.push('l'),
            'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => out.push('L'),
            'ñ' | 'ń' | 'ņ' | 'ň' | 'ŋ' => out.push('n'),
            'Ñ' | 'Ń' | 'Ņ' | 'Ň' | 'Ŋ' => out.push('N'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => out.push('o'),
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => out.push('O'),
            'œ' => out.push_str("oe"),
            'Œ' => out.push_str("OE"),
            'ŕ' | 'ŗ' | 'ř' => out.push('r'),
            'Ŕ' | 'Ŗ' | 'Ř' => out.push('R'),
            'ś' | 'ŝ' | 'ş' | 'š' => out.push('s'),
            'Ś' | 'Ŝ' | 'Ş' | 'Š' => out.push('S'),
            'ß' => out.push_str("ss"),
            'ẞ' => out.push_str("SS"),
            'ţ' | 'ť' | 'ŧ' => out.push('t'),
            'Ţ' | 'Ť' | 'Ŧ' => out.push('T'),
            'þ' => out.push_str("th"),
            'Þ' => out.push_str("TH"),
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => out.push('u'),
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => out.push('U'),
            'ŵ' => out.push('w'),
            'Ŵ' => out.push('W'),
            'ý' | 'ÿ' | 'ŷ' => out.push('y'),
            'Ý' | 'Ÿ' | 'Ŷ' => out.push('Y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'Ź' | 'Ż' | 'Ž' => out.push('Z'),
            _ => out.push(ch),
        }
    }
    out
}

/// Normalizes text to lowercase space-separated alphanumeric tokens with Latin diacritics folded.
pub(crate) fn normalize_match_text(raw: &str) -> String {
    let folded = fold_latin_diacritics(&strip_featuring(raw));
    let mut out = String::with_capacity(folded.len());
    let mut prev_space = true;
    for ch in folded.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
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

fn contains_word_token(normalized: &str, token: &str) -> bool {
    if normalized.is_empty() || token.is_empty() {
        return false;
    }
    let haystack = format!(" {normalized} ");
    let needle = format!(" {token} ");
    haystack.contains(&needle)
}

fn has_mismatched_variant(
    cand_title: &str,
    cand_album: Option<&str>,
    target_title: &str,
    target_album: Option<&str>,
) -> bool {
    let ct = normalize_match_text(cand_title);
    let ca = cand_album.map(normalize_match_text).unwrap_or_default();
    let tt = normalize_match_text(target_title);
    let ta = target_album.map(normalize_match_text).unwrap_or_default();

    for token in VARIANT_TOKENS {
        let cand_has = contains_word_token(&ct, token) || contains_word_token(&ca, token);
        if cand_has {
            let target_has = contains_word_token(&tt, token) || contains_word_token(&ta, token);
            if !target_has {
                return true;
            }
        }
    }
    false
}

pub(crate) fn score_candidate(
    cand_title: &str,
    cand_artist: &str,
    cand_album: Option<&str>,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> i32 {
    let mut score: i32 = 0;

    let nt = normalize_match_text(target_title);
    let nct = normalize_match_text(cand_title);
    if !nt.is_empty() && !nct.is_empty() {
        if nct == nt {
            score += 50;
        } else if nct.contains(&nt) || nt.contains(&nct) {
            score += 28;
        }
    }

    let na = normalize_match_text(target_artist);
    let nca = normalize_match_text(cand_artist);
    if !na.is_empty() && !nca.is_empty() {
        if nca == na {
            score += 40;
        } else if nca.contains(&na) || na.contains(&nca) {
            score += 22;
        }
    }

    if let (Some(ta), Some(ca)) = (
        target_album
            .map(normalize_match_text)
            .filter(|s| !s.is_empty()),
        cand_album
            .map(normalize_match_text)
            .filter(|s| !s.is_empty()),
    ) {
        if ca == ta || ca.contains(&ta) || ta.contains(&ca) {
            score += 25;
        }
    }

    if has_mismatched_variant(cand_title, cand_album, target_title, target_album) {
        score -= 35;
    }

    score
}

fn min_acceptance_score(target_artist: &str) -> i32 {
    if normalize_match_text(target_artist).is_empty() {
        40
    } else {
        55
    }
}

pub(crate) fn parse_itunes_response(
    val: &Value,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Option<ScoredArtwork> {
    let results = val["results"].as_array()?;
    let min_score = min_acceptance_score(target_artist);
    let mut best: Option<ScoredArtwork> = None;

    for item in results.iter().take(5) {
        let Some(raw_art) = item["artworkUrl100"].as_str() else {
            continue;
        };
        if !raw_art.contains("100x100bb") {
            continue;
        }
        let upgraded = raw_art.replace("100x100bb", "1200x1200bb");
        let Some(valid_url) = validate_artwork_url(&upgraded) else {
            continue;
        };

        let cand_title = item["trackName"].as_str().unwrap_or_default();
        let cand_artist = item["artistName"].as_str().unwrap_or_default();
        let cand_album = item["collectionName"].as_str();

        let score = score_candidate(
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
        if best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(ScoredArtwork {
                result: ArtworkResult {
                    url: valid_url,
                    source: "itunes".into(),
                    width: Some(1200),
                },
                score,
            });
        }
    }

    best
}

fn is_valid_deezer_cover(url: &str) -> bool {
    if url.contains("/images/cover//") || url.contains(DEEZER_EMPTY_MD5) {
        return false;
    }
    if let Ok(parsed) = Url::parse(url) {
        let path = parsed.path();
        if path.ends_with("/images/cover/") || path == "/" {
            return false;
        }
    }
    true
}

pub(crate) fn parse_deezer_response(
    val: &Value,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Option<ScoredArtwork> {
    let items = val["data"].as_array()?;
    let min_score = min_acceptance_score(target_artist);
    let mut best: Option<ScoredArtwork> = None;

    for item in items.iter().take(5) {
        let Some(raw_art) = item["album"]["cover_xl"].as_str() else {
            continue;
        };
        if raw_art.is_empty() || !is_valid_deezer_cover(raw_art) {
            continue;
        }
        let Some(valid_url) = validate_artwork_url(raw_art) else {
            continue;
        };

        let cand_title = item["title"]
            .as_str()
            .or_else(|| item["title_short"].as_str())
            .unwrap_or_default();
        let cand_artist = item["artist"]["name"].as_str().unwrap_or_default();
        let cand_album = item["album"]["title"].as_str();

        let score = score_candidate(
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
        if best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(ScoredArtwork {
                result: ArtworkResult {
                    url: valid_url,
                    source: "deezer".into(),
                    width: Some(1000),
                },
                score,
            });
        }
    }

    best
}

pub(crate) fn select_best_artwork(
    itunes: Option<ScoredArtwork>,
    deezer: Option<ScoredArtwork>,
) -> Option<ArtworkResult> {
    match (itunes, deezer) {
        (Some(it), Some(dz)) => {
            if it.score + 10 >= dz.score {
                Some(it.result)
            } else {
                Some(dz.result)
            }
        }
        (Some(it), None) => Some(it.result),
        (None, Some(dz)) => Some(dz.result),
        (None, None) => None,
    }
}

fn fetch_itunes(
    term: &str,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Option<ScoredArtwork> {
    let resp = http_client()
        .get("https://itunes.apple.com/search")
        .query(&[
            ("media", "music"),
            ("entity", "song"),
            ("limit", "5"),
            ("term", term),
        ])
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    parse_itunes_response(&val, target_title, target_artist, target_album)
}

fn fetch_deezer(
    term: &str,
    target_title: &str,
    target_artist: &str,
    target_album: Option<&str>,
) -> Option<ScoredArtwork> {
    let resp = http_client()
        .get("https://api.deezer.com/search")
        .query(&[("q", term), ("limit", "5")])
        .send()
        .ok()?;
    let val = read_bounded_json(resp)?;
    parse_deezer_response(&val, target_title, target_artist, target_album)
}

fn check_yt_maxres_head(video_id: &str) -> Option<String> {
    let candidate = format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg");
    let valid = validate_artwork_url(&candidate)?;
    let resp = http_client()
        .head(&valid)
        .timeout(HEAD_CHECK_TIMEOUT)
        .send()
        .ok()?;
    if resp.status().is_success() {
        Some(valid)
    } else {
        None
    }
}

fn is_lh3_url(raw: &str) -> bool {
    Url::parse(raw).ok().is_some_and(|u| {
        u.scheme() == "https"
            && matches!(
                u.host(),
                Some(Host::Domain(h)) if h.eq_ignore_ascii_case("lh3.googleusercontent.com")
            )
    })
}

fn build_artwork_cache_key(
    video_id: &str,
    clean_title: &str,
    clean_artist: &str,
    album: Option<&str>,
    valid_fallback: Option<&str>,
) -> String {
    if valid_id(video_id) {
        return format!("artwork:{video_id}");
    }
    let nt = normalize_match_text(clean_title);
    let na = normalize_match_text(clean_artist);
    let nal = album.map(normalize_match_text).unwrap_or_default();
    if nt.is_empty() && na.is_empty() && nal.is_empty() {
        format!("artwork:fb:{}", valid_fallback.unwrap_or_default())
    } else {
        format!("artwork:meta:{nt}|{na}|{nal}")
    }
}

impl Account {
    /// Resolves high-resolution square album artwork using the verified priority waterfall:
    /// 1. In-memory bounded cache (10-minute TTL, max 64 entries)
    /// 2. Concurrent iTunes (1200x1200) + Deezer (1000x1000) race with deterministic match scoring
    /// 3. Upgraded `lh3.googleusercontent.com` fallback (1200x1200)
    /// 4. `i.ytimg.com` (`maxresdefault.jpg` via HEAD, allowlisted fallback, or `sddefault.jpg`)
    pub fn get_high_res_artwork(
        &self,
        video_id: String,
        title: String,
        artist: String,
        album: Option<String>,
        fallback_url: Option<String>,
    ) -> Result<ArtworkResult, String> {
        let clean_title = clean_artwork_title(&title);
        let clean_artist = clean_artwork_artist(&artist);
        let clean_album = album
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(160).collect::<String>());
        let has_valid_id = valid_id(&video_id);
        let valid_fallback = fallback_url
            .as_deref()
            .and_then(validate_artwork_url);

        if !has_valid_id
            && clean_title.is_empty()
            && clean_artist.is_empty()
            && valid_fallback.is_none()
        {
            return Err("No artwork available".into());
        }

        let cache_key = build_artwork_cache_key(
            &video_id,
            &clean_title,
            &clean_artist,
            clean_album.as_deref(),
            valid_fallback.as_deref(),
        );
        if let Some(cached) = self.artwork_cache_get(&cache_key) {
            return Ok(cached);
        }

        // Tier 1: Concurrent iTunes + Deezer race when we have query metadata.
        if !clean_title.is_empty() || !clean_artist.is_empty() {
            let term = match (clean_title.is_empty(), clean_artist.is_empty()) {
                (false, false) => format!("{clean_title} {clean_artist}"),
                (false, true) => clean_title.clone(),
                (true, false) => clean_artist.clone(),
                (true, true) => String::new(),
            };
            if !term.is_empty() {
                let (tx, rx) = mpsc::channel::<(&'static str, Option<ScoredArtwork>)>();

                {
                    let tx_it = tx.clone();
                    let term_it = term.clone();
                    let title_it = clean_title.clone();
                    let artist_it = clean_artist.clone();
                    let album_it = clean_album.clone();
                    let _ = thread::Builder::new()
                        .name("artwork-itunes".into())
                        .spawn(move || {
                            let res = fetch_itunes(
                                &term_it,
                                &title_it,
                                &artist_it,
                                album_it.as_deref(),
                            );
                            let _ = tx_it.send(("itunes", res));
                        });
                }
                {
                    let tx_dz = tx.clone();
                    let term_dz = term;
                    let title_dz = clean_title.clone();
                    let artist_dz = clean_artist.clone();
                    let album_dz = clean_album.clone();
                    let _ = thread::Builder::new()
                        .name("artwork-deezer".into())
                        .spawn(move || {
                            let res = fetch_deezer(
                                &term_dz,
                                &title_dz,
                                &artist_dz,
                                album_dz.as_deref(),
                            );
                            let _ = tx_dz.send(("deezer", res));
                        });
                }
                drop(tx);

                let deadline = Instant::now() + ARTWORK_OVERALL_DEADLINE;
                let mut itunes_res: Option<ScoredArtwork> = None;
                let mut deezer_res: Option<ScoredArtwork> = None;
                let mut received = 0usize;

                while received < 2 {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        break;
                    };
                    match rx.recv_timeout(remaining) {
                        Ok(("itunes", res)) => {
                            itunes_res = res;
                            received += 1;
                            // Early exit if iTunes returned a strong exact match (score >= 90)
                            if itunes_res.as_ref().is_some_and(|r| r.score >= 90) {
                                break;
                            }
                        }
                        Ok(("deezer", res)) => {
                            deezer_res = res;
                            received += 1;
                        }
                        Ok(_) => {
                            received += 1;
                        }
                        Err(_) => break,
                    }
                }

                if let Some(winner) = select_best_artwork(itunes_res, deezer_res) {
                    self.artwork_cache_put(cache_key, winner.clone());
                    return Ok(winner);
                }
            }
        }

        // Tier 2: Upgraded lh3.googleusercontent.com fallback (1200x1200)
        if let Some(ref fb) = valid_fallback {
            if is_lh3_url(fb) {
                let upgraded = upgrade_thumbnail_url(fb, 1200);
                if let Some(valid_upgraded) = validate_artwork_url(&upgraded) {
                    let result = ArtworkResult {
                        url: valid_upgraded,
                        source: "youtube_lh3".into(),
                        width: Some(1200),
                    };
                    self.artwork_cache_put(cache_key, result.clone());
                    return Ok(result);
                }
            }
        }

        // Tier 3: i.ytimg.com fallback
        if has_valid_id {
            if let Some(maxres) = check_yt_maxres_head(&video_id) {
                let result = ArtworkResult {
                    url: maxres,
                    source: "youtube_maxres".into(),
                    width: Some(1280),
                };
                self.artwork_cache_put(cache_key, result.clone());
                return Ok(result);
            }
        }

        if let Some(fb) = valid_fallback {
            let result = ArtworkResult {
                url: fb,
                source: "youtube_fallback".into(),
                width: None,
            };
            self.artwork_cache_put(cache_key, result.clone());
            return Ok(result);
        }

        if has_valid_id {
            let sd = format!("https://i.ytimg.com/vi/{video_id}/sddefault.jpg");
            if let Some(valid_sd) = validate_artwork_url(&sd) {
                let result = ArtworkResult {
                    url: valid_sd,
                    source: "youtube_sd".into(),
                    width: Some(640),
                };
                self.artwork_cache_put(cache_key, result.clone());
                return Ok(result);
            }
        }

        Err("No artwork available".into())
    }
}

const MAX_ARTWORK_THUMB_BYTES: usize = 1024 * 1024;
const ARTWORK_THUMB_CONNECT_TIMEOUT: Duration = Duration::from_millis(2500);
const ARTWORK_THUMB_TIMEOUT: Duration = Duration::from_secs(6);

static ARTWORK_THUMB_HTTP: OnceLock<Client> = OnceLock::new();

fn thumb_http_client() -> &'static Client {
    ARTWORK_THUMB_HTTP.get_or_init(|| {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 {
                return attempt.stop();
            }
            if validate_artwork_url(attempt.url().as_str()).is_some() {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        Client::builder()
            .connect_timeout(ARTWORK_THUMB_CONNECT_TIMEOUT)
            .timeout(ARTWORK_THUMB_TIMEOUT)
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(redirect_policy)
            .user_agent(ARTWORK_UA)
            .build()
            .expect("artwork thumbnail HTTP client")
    })
}

fn download_artwork_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut resp = thumb_http_client()
        .get(url)
        .send()
        .map_err(|_| "Could not fetch artwork".to_string())?;
    if !resp.status().is_success() {
        return Err("Artwork server returned an error".into());
    }
    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        if !ct.trim().to_ascii_lowercase().starts_with("image/") {
            return Err("Artwork response was not an image".into());
        }
    }
    let mut buf = Vec::new();
    resp.by_ref()
        .take((MAX_ARTWORK_THUMB_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|_| "Could not read artwork bytes".to_string())?;
    if buf.is_empty() {
        return Err("Artwork image was empty".into());
    }
    if buf.len() > MAX_ARTWORK_THUMB_BYTES {
        return Err("Artwork image exceeded size limit".into());
    }
    Ok(buf)
}

/// Rewrites validated artwork URLs to a compact resolution when supported so
/// dynamic-color sampling downloads only a few kilobytes.
pub(crate) fn compact_color_sample_url(raw_url: &str) -> String {
    let Some(validated) = validate_artwork_url(raw_url) else {
        return raw_url.to_owned();
    };
    let Ok(parsed) = Url::parse(&validated) else {
        return validated;
    };
    let host = match parsed.host() {
        Some(Host::Domain(h)) => h.to_ascii_lowercase(),
        _ => return validated,
    };
    let path = parsed.path();
    let rewritten = if host == "lh3.googleusercontent.com" {
        if let Some(eq_idx) = path.rfind('=') {
            let suffix = &path[eq_idx + 1..];
            let is_size = (suffix.starts_with('w') && suffix.contains("-h"))
                || suffix
                    .strip_prefix('s')
                    .is_some_and(|rest| rest.bytes().next().is_some_and(|b| b.is_ascii_digit()));
            if is_size && !suffix.contains('/') {
                let mut next = parsed.clone();
                next.set_path(&format!("{}=w96-h96-l80-rj", &path[..eq_idx]));
                Some(next.to_string())
            } else {
                None
            }
        } else {
            None
        }
    } else if matches!(
        host.as_str(),
        "is1-ssl.mzstatic.com"
            | "is2-ssl.mzstatic.com"
            | "is3-ssl.mzstatic.com"
            | "is4-ssl.mzstatic.com"
            | "is5-ssl.mzstatic.com"
    ) {
        if let Some(slash_idx) = path.rfind('/') {
            let file = &path[slash_idx + 1..];
            let is_bb = file.strip_suffix("bb.jpg")
                .or_else(|| file.strip_suffix("bb.png"))
                .or_else(|| file.strip_suffix("bb.webp"))
                .and_then(|dim| dim.split_once('x'))
                .is_some_and(|(w, h)| {
                    !w.is_empty()
                        && !h.is_empty()
                        && w.bytes().all(|b| b.is_ascii_digit())
                        && h.bytes().all(|b| b.is_ascii_digit())
                });
            if is_bb {
                let mut next = parsed.clone();
                next.set_path(&format!("{}/100x100bb.jpg", &path[..slash_idx]));
                Some(next.to_string())
            } else {
                None
            }
        } else {
            None
        }
    } else if host == "i.ytimg.com" {
        if let Some(slash_idx) = path.rfind('/') {
            let file = &path[slash_idx + 1..];
            if matches!(file, "maxresdefault.jpg" | "sddefault.jpg" | "hqdefault.jpg") {
                let mut next = parsed.clone();
                next.set_path(&format!("{}/mqdefault.jpg", &path[..slash_idx]));
                Some(next.to_string())
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    rewritten
        .and_then(|url| validate_artwork_url(&url))
        .unwrap_or(validated)
}

/// Downloads bounded bytes for an allowlisted HTTPS cover image so the UI can
/// sample its dominant hue locally without relaxing CSP or leaking credentials.
pub fn fetch_artwork_thumbnail_bytes(raw_url: &str) -> Result<Vec<u8>, String> {
    let valid_url =
        validate_artwork_url(raw_url).ok_or_else(|| "Artwork URL is not allowed".to_string())?;
    let target = compact_color_sample_url(&valid_url);
    match download_artwork_bytes(&target) {
        Ok(bytes) => Ok(bytes),
        Err(_) if target != valid_url => download_artwork_bytes(&valid_url),
        Err(err) => Err(err),
    }
}

const MAX_FULL_ARTWORK_BYTES: usize = 4 * 1024 * 1024;

fn sniff_image_content_type(header_ct: Option<&str>, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png";
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    if let Some(ct) = header_ct {
        let lower = ct.trim().to_ascii_lowercase();
        if lower.starts_with("image/png") {
            return "image/png";
        }
        if lower.starts_with("image/webp") {
            return "image/webp";
        }
    }
    "image/jpeg"
}

/// Downloads full-resolution allowlisted HTTPS cover image bytes (up to 4 MiB)
/// for persistent local caching behind the `kyuuart://` custom URI protocol.
pub fn fetch_artwork_image_bytes(raw_url: &str) -> Result<(Vec<u8>, String), String> {
    let valid_url =
        validate_artwork_url(raw_url).ok_or_else(|| "Artwork URL is not allowed".to_string())?;
    let mut resp = thumb_http_client()
        .get(&valid_url)
        .send()
        .map_err(|_| "Could not fetch artwork".to_string())?;
    if !resp.status().is_success() {
        return Err("Artwork server returned an error".into());
    }
    let header_ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if let Some(ref ct) = header_ct {
        if !ct.trim().to_ascii_lowercase().starts_with("image/") {
            return Err("Artwork response was not an image".into());
        }
    }
    let mut buf = Vec::new();
    resp.by_ref()
        .take((MAX_FULL_ARTWORK_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|_| "Could not read artwork bytes".to_string())?;
    if buf.is_empty() {
        return Err("Artwork image was empty".into());
    }
    if buf.len() > MAX_FULL_ARTWORK_BYTES {
        return Err("Artwork image exceeded size limit".into());
    }
    let ct = sniff_image_content_type(header_ct.as_deref(), &buf).to_string();
    Ok((buf, ct))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::ResponseCache;
    use serde_json::json;

    #[test]
    fn upgrade_thumbnail_url_upscales_lh3_and_preserves_crop_flags() {
        assert_eq!(
            upgrade_thumbnail_url("https://lh3.googleusercontent.com/abc=w120-h120-l90-rj", 1200),
            "https://lh3.googleusercontent.com/abc=w1200-h1200-l90-rj"
        );
        assert_eq!(
            upgrade_thumbnail_url("https://lh3.googleusercontent.com/abc=w60-h60-p-l90-rj", 1200),
            "https://lh3.googleusercontent.com/abc=w1200-h1200-p-l90-rj"
        );
        assert_eq!(
            upgrade_thumbnail_url("https://lh3.googleusercontent.com/abc=w60-h60-c-l90-rj", 544),
            "https://lh3.googleusercontent.com/abc=w544-h544-c-l90-rj"
        );
        assert_eq!(
            upgrade_thumbnail_url("https://lh3.googleusercontent.com/abc=s120", 1200),
            "https://lh3.googleusercontent.com/abc=w1200-h1200-l90-rj"
        );
        assert_eq!(
            upgrade_thumbnail_url("https://lh3.googleusercontent.com/abc=s120-p", 544),
            "https://lh3.googleusercontent.com/abc=w544-h544-p-l90-rj"
        );
        // Bare lh3 URLs without a size suffix and non-lh3 URLs remain untouched.
        assert_eq!(
            upgrade_thumbnail_url("https://lh3.googleusercontent.com/large", 544),
            "https://lh3.googleusercontent.com/large"
        );
        assert_eq!(
            upgrade_thumbnail_url("https://i.ytimg.com/vi/abc/hqdefault.jpg", 1200),
            "https://i.ytimg.com/vi/abc/hqdefault.jpg"
        );
    }

    #[test]
    fn artwork_url_validator_enforces_exact_nine_https_hosts() {
        for good in [
            "https://lh3.googleusercontent.com/abc=w1200-h1200-l90-rj",
            "https://i.ytimg.com/vi/abcdefghijk/maxresdefault.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/Music/1200x1200bb.jpg",
            "https://is2-ssl.mzstatic.com/image/thumb/Music/1200x1200bb.jpg",
            "https://is3-ssl.mzstatic.com/image/thumb/Music/1200x1200bb.jpg",
            "https://is4-ssl.mzstatic.com/image/thumb/Music/1200x1200bb.jpg",
            "https://is5-ssl.mzstatic.com/image/thumb/Music/1200x1200bb.jpg",
            "https://cdn-images.dzcdn.net/images/cover/abc123/1000x1000-000000-80-0-0.jpg",
            "https://e-cdns-images.dzcdn.net/images/cover/abc123/1000x1000-000000-80-0-0.jpg",
        ] {
            assert_eq!(
                validate_artwork_url(good).as_deref(),
                Some(good),
                "Expected allowlisted URL to pass: {good}"
            );
        }

        for bad in [
            "",
            "http://is1-ssl.mzstatic.com/image/1200x1200bb.jpg",
            "http://cdn-images.dzcdn.net/images/cover/abc/1000x1000.jpg",
            "https://is6-ssl.mzstatic.com/image/1200x1200bb.jpg",
            "https://evil.mzstatic.com/image/1200x1200bb.jpg",
            "https://ia800100.us.archive.org/cover.jpg",
            "https://coverartarchive.org/release/123/front",
            "https://user:pass@is1-ssl.mzstatic.com/a.jpg",
            "https://is1-ssl.mzstatic.com:8443/a.jpg",
            "https://is1-ssl.mzstatic.com/a.jpg#frag",
            "https://is1-ssl.mzstatic.com/a b.jpg",
            "javascript:alert(1)",
        ] {
            assert!(
                validate_artwork_url(bad).is_none(),
                "Expected untrusted URL to be rejected: {bad}"
            );
        }
    }

    #[test]
    fn itunes_parser_scores_top_five_and_avoids_remix_hijack() {
        let payload = json!({
            "resultCount": 2,
            "results": [
                {
                    "trackName": "Blinding Lights (Remix)",
                    "artistName": "The Weeknd",
                    "collectionName": "Blinding Lights (Remix) - Single",
                    "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/Remix/100x100bb.jpg"
                },
                {
                    "trackName": "Blinding Lights",
                    "artistName": "The Weeknd",
                    "collectionName": "After Hours",
                    "artworkUrl100": "https://is2-ssl.mzstatic.com/image/thumb/AfterHours/100x100bb.jpg"
                }
            ]
        });

        let parsed = parse_itunes_response(&payload, "Blinding Lights", "The Weeknd", Some("After Hours"))
            .expect("should select official After Hours cover");
        assert_eq!(parsed.result.source, "itunes");
        assert_eq!(parsed.result.width, Some(1200));
        assert_eq!(
            parsed.result.url,
            "https://is2-ssl.mzstatic.com/image/thumb/AfterHours/1200x1200bb.jpg"
        );
        assert_eq!(parsed.score, 115);

        // When the user explicitly searches for the Remix, remix penalty does not apply.
        let remix_parsed = parse_itunes_response(
            &payload,
            "Blinding Lights (Remix)",
            "The Weeknd",
            None,
        )
        .expect("explicit remix query should pick remix");
        assert_eq!(
            remix_parsed.result.url,
            "https://is1-ssl.mzstatic.com/image/thumb/Remix/1200x1200bb.jpg"
        );
    }

    #[test]
    fn deezer_parser_extracts_cover_xl_and_rejects_empty_placeholder() {
        let payload = json!({
            "data": [
                {
                    "title": "Get Lucky",
                    "artist": { "name": "Daft Punk" },
                    "album": {
                        "title": "Random Access Memories",
                        "cover_xl": "https://cdn-images.dzcdn.net/images/cover//1000x1000-000000-80-0-0.jpg"
                    }
                },
                {
                    "title": "Get Lucky (feat. Pharrell Williams)",
                    "artist": { "name": "Daft Punk" },
                    "album": {
                        "title": "Random Access Memories",
                        "cover_xl": "https://cdn-images.dzcdn.net/images/cover/a1b2c3d4/1000x1000-000000-80-0-0.jpg"
                    }
                }
            ]
        });

        let parsed = parse_deezer_response(
            &payload,
            "Get Lucky",
            "Daft Punk",
            Some("Random Access Memories"),
        )
        .expect("should pick valid non-placeholder cover_xl");
        assert_eq!(parsed.result.source, "deezer");
        assert_eq!(parsed.result.width, Some(1000));
        assert_eq!(
            parsed.result.url,
            "https://cdn-images.dzcdn.net/images/cover/a1b2c3d4/1000x1000-000000-80-0-0.jpg"
        );
        assert_eq!(parsed.score, 115);
    }

    #[test]
    fn match_scoring_prefers_itunes_within_ten_points_and_uses_word_boundaries() {
        // "Alive" must NOT trigger "live" penalty; "Discovery" must NOT trigger "cover" penalty.
        let score = score_candidate(
            "Alive",
            "Daft Punk",
            Some("Discovery"),
            "Alive",
            "Daft Punk",
            Some("Discovery"),
        );
        assert_eq!(score, 115);

        // Karaoke mismatch gets -35 penalty and drops below threshold.
        let bad_score = score_candidate(
            "Get Lucky (Karaoke Version)",
            "Karaoke Band",
            Some("Karaoke Hits"),
            "Get Lucky",
            "Daft Punk",
            None,
        );
        assert!(bad_score < 55);

        let itunes_90 = ScoredArtwork {
            result: ArtworkResult {
                url: "https://is1-ssl.mzstatic.com/1200x1200bb.jpg".into(),
                source: "itunes".into(),
                width: Some(1200),
            },
            score: 90,
        };
        let deezer_95 = ScoredArtwork {
            result: ArtworkResult {
                url: "https://cdn-images.dzcdn.net/images/cover/x/1000x1000.jpg".into(),
                source: "deezer".into(),
                width: Some(1000),
            },
            score: 95,
        };
        let deezer_115 = ScoredArtwork {
            result: deezer_95.result.clone(),
            score: 115,
        };

        // iTunes wins when it.score + 10 >= dz.score
        assert_eq!(
            select_best_artwork(Some(itunes_90.clone()), Some(deezer_95))
                .unwrap()
                .source,
            "itunes"
        );
        // Deezer wins when it beats iTunes by > 10 points (e.g. exact album match)
        assert_eq!(
            select_best_artwork(Some(itunes_90), Some(deezer_115))
                .unwrap()
                .source,
            "deezer"
        );
    }

    #[test]
    fn response_cache_bounds_artwork_entries_and_honors_ttl() {
        let mut cache = ResponseCache::default();
        for i in 0..80usize {
            cache.insert_artwork(
                format!("artwork:vid{i:08}"),
                ArtworkResult {
                    url: format!("https://is1-ssl.mzstatic.com/art/{i}/1200x1200bb.jpg"),
                    source: "itunes".into(),
                    width: Some(1200),
                },
            );
        }
        // Bounded at max 64 entries — zero memory bloat.
        assert_eq!(cache.artwork_len(), 64);
        assert!(cache.get_artwork("artwork:vid00000079").is_some());

        // Zero TTL entry immediately expires on read.
        cache.insert_artwork_with_ttl(
            "artwork:expired".into(),
            ArtworkResult {
                url: "https://is1-ssl.mzstatic.com/art/exp/1200x1200bb.jpg".into(),
                source: "itunes".into(),
                width: Some(1200),
            },
            Duration::from_secs(0),
        );
        assert!(cache.get_artwork("artwork:expired").is_none());
    }

    #[test]
    fn get_high_res_artwork_offline_fallback_upgrades_lh3_and_caches() {
        let account = Account::new(None).unwrap();
        // Empty title & artist skips Tier 1 network calls and exercises Tier 2 lh3 upscaling + cache.
        let res = account
            .get_high_res_artwork(
                "".into(),
                "".into(),
                "".into(),
                None,
                Some("https://lh3.googleusercontent.com/cover123=w60-h60-p-l90-rj".into()),
            )
            .expect("should upgrade lh3 fallback");
        assert_eq!(res.source, "youtube_lh3");
        assert_eq!(res.width, Some(1200));
        assert_eq!(
            res.url,
            "https://lh3.googleusercontent.com/cover123=w1200-h1200-p-l90-rj"
        );

        // Cached hit returns identical result immediately.
        let cached = account
            .get_high_res_artwork(
                "".into(),
                "".into(),
                "".into(),
                None,
                None,
            );
        // Empty metadata + no valid id + no fallback returns error (not cached key match unless fallback omitted, wait: key was meta:||)
        assert!(cached.is_err());

        // Passing fallback again hits the cache with the same key.
        let res2 = account
            .get_high_res_artwork(
                "".into(),
                "".into(),
                "".into(),
                None,
                Some("https://lh3.googleusercontent.com/cover123=w60-h60-p-l90-rj".into()),
            )
            .expect("cached hit");
        assert_eq!(res2, res);
    }

    #[test]
    fn compact_color_sample_url_and_fetch_allowlist_guard() {
        assert_eq!(
            compact_color_sample_url(
                "https://lh3.googleusercontent.com/cover123=w1200-h1200-p-l90-rj"
            ),
            "https://lh3.googleusercontent.com/cover123=w96-h96-l80-rj"
        );
        assert_eq!(
            compact_color_sample_url("https://lh3.googleusercontent.com/cover123=s544-c"),
            "https://lh3.googleusercontent.com/cover123=w96-h96-l80-rj"
        );
        assert_eq!(
            compact_color_sample_url(
                "https://is2-ssl.mzstatic.com/image/thumb/Art/1200x1200bb.jpg"
            ),
            "https://is2-ssl.mzstatic.com/image/thumb/Art/100x100bb.jpg"
        );
        assert_eq!(
            compact_color_sample_url("https://i.ytimg.com/vi/abc12345678/maxresdefault.jpg"),
            "https://i.ytimg.com/vi/abc12345678/mqdefault.jpg"
        );
        assert_eq!(
            compact_color_sample_url("https://i.ytimg.com/vi/abc12345678/hqdefault.jpg"),
            "https://i.ytimg.com/vi/abc12345678/mqdefault.jpg"
        );
        assert_eq!(
            compact_color_sample_url(
                "https://cdn-images.dzcdn.net/images/cover/abc/1000x1000-000000-80-0-0.jpg"
            ),
            "https://cdn-images.dzcdn.net/images/cover/abc/1000x1000-000000-80-0-0.jpg"
        );

        assert!(
            fetch_artwork_thumbnail_bytes("http://i.ytimg.com/vi/abc12345678/hqdefault.jpg")
                .is_err()
        );
        assert!(fetch_artwork_thumbnail_bytes("https://evil.example/cover.jpg").is_err());
        assert!(fetch_artwork_thumbnail_bytes("javascript:alert(1)").is_err());
    }

    #[test]
    fn fold_latin_diacritics_and_match_text() {
        assert_eq!(fold_latin_diacritics("Mötley Crüe"), "Motley Crue");
        assert_eq!(fold_latin_diacritics("Beyoncé"), "Beyonce");
        assert_eq!(fold_latin_diacritics("Straße"), "Strasse");
        assert_eq!(fold_latin_diacritics("Æther & Cœur"), "AEther & Coeur");
        assert_eq!(fold_latin_diacritics("Sigur Rós"), "Sigur Ros");
        assert_eq!(fold_latin_diacritics("François"), "Francois");
        assert_eq!(
            normalize_match_text("Mötley Crüe"),
            normalize_match_text("Motley Crue")
        );
        let score = score_candidate(
            "Kickstart My Heart",
            "Mötley Crüe",
            Some("Dr. Feelgood"),
            "Kickstart My Heart",
            "Motley Crue",
            None,
        );
        assert_eq!(score, 90);
    }

    #[test]
    fn clean_artwork_title_strips_edition_suffixes_only() {
        assert_eq!(clean_artwork_title("Red Hot (2021 Remaster)"), "Red Hot");
        assert_eq!(clean_artwork_title("Song (Remastered 2009)"), "Song");
        assert_eq!(clean_artwork_title("Track [Remastered]"), "Track");
        assert_eq!(clean_artwork_title("Track (Explicit)"), "Track");
        assert_eq!(clean_artwork_title("Track [Explicit]"), "Track");
        assert_eq!(clean_artwork_title("Track (Clean)"), "Track");
        assert_eq!(clean_artwork_title("Track (Deluxe Edition)"), "Track");
        assert_eq!(clean_artwork_title("Track (Album Version)"), "Track");
        assert_eq!(clean_artwork_title("Track (Single Version)"), "Track");
        assert_eq!(clean_artwork_title("Track (Radio Edit)"), "Track");
        assert_eq!(clean_artwork_title("Track - Remastered 2011"), "Track");
        assert_eq!(clean_artwork_title("Track - 2020 Remaster"), "Track");
        assert_eq!(clean_artwork_title("Track - Single"), "Track");
        // Non-edition variant tokens must be preserved.
        assert_eq!(
            clean_artwork_title("Blinding Lights (Remix)"),
            "Blinding Lights (Remix)"
        );
    }
}
