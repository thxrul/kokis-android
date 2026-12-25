//! Bounded JSON parsers and strict validators for YouTube Music InnerTube responses.
//! All recursion depths, item counts, string lengths, IDs, and thumbnail hosts are capped.
use super::{
    AlbumDetail, ArtistDetail, BrowseItem, FeedSection, HomeFeed, LibrarySection, LyricLine,
    LyricsResult, MusicTrack, SearchFilter,
};
use serde_json::Value;
use std::collections::HashSet;
use url::{Host, Url};

pub(super) const MAX_DEPTH: u8 = 24;
pub(super) const MAX_SEARCH_ITEMS: usize = 25;
pub(super) const MAX_SECTIONS: usize = 12;
pub(super) const MAX_SECTION_ITEMS: usize = 20;
pub(super) const MAX_ALBUM_TRACKS: usize = 100;
pub(super) const MAX_ARTIST_TRACKS: usize = 25;
pub(super) const MAX_ARTIST_ALBUMS: usize = 25;
pub(super) const MAX_RELATED_TRACKS: usize = 25;
pub(super) const MAX_LIBRARY_TRACKS: usize = 100;
pub(super) const MAX_LIBRARY_COLLECTIONS: usize = 50;
pub(crate) const MAX_LYRIC_LINES: usize = 500;
pub(crate) const MAX_LYRICS_CHARS: usize = 32_768;
pub(crate) const MAX_TEXT_CHARS: usize = 512;
pub(super) const MAX_DESC_CHARS: usize = 2048;
pub(super) const MAX_DURATION_CHARS: usize = 32;

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

pub(super) fn valid_browse_id(id: &str) -> bool {
    (2..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

pub(crate) const ALLOWED_ARTWORK_HOSTS: &[&str] = &[
    "lh3.googleusercontent.com",
    "i.ytimg.com",
    "is1-ssl.mzstatic.com",
    "is2-ssl.mzstatic.com",
    "is3-ssl.mzstatic.com",
    "is4-ssl.mzstatic.com",
    "is5-ssl.mzstatic.com",
    "cdn-images.dzcdn.net",
    "e-cdns-images.dzcdn.net",
];

pub(crate) fn is_allowed_artwork_host(host: &str) -> bool {
    ALLOWED_ARTWORK_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

pub(crate) fn validate_thumbnail_url(raw: &str) -> Option<String> {
    if raw.is_empty()
        || raw.len() > 2048
        || raw
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    match url.host() {
        Some(Host::Domain(host)) if is_allowed_artwork_host(host) => Some(url.into()),
        _ => None,
    }
}

fn is_numeric_size_token(token: &str, prefix: u8) -> bool {
    let bytes = token.as_bytes();
    bytes.len() >= 2
        && bytes[0] == prefix
        && bytes[1..].iter().all(|b| b.is_ascii_digit())
}

/// Upgrades Google `lh3.googleusercontent.com` CDN thumbnail size parameters
/// (e.g. `=w120-h120-l90-rj`, `=w60-h60-p-l90-rj`, `=s120-c`) to a square
/// `target_size`×`target_size` rendition while preserving `-p` (smart crop) or
/// `-c` (center crop) flags so square aspect ratio is maintained.
/// Non-`lh3` URLs or paths without an explicit size parameter are returned unchanged.
pub(crate) fn upgrade_thumbnail_url(raw: &str, target_size: u32) -> String {
    let Ok(mut url) = Url::parse(raw) else {
        return raw.to_owned();
    };
    if url.scheme() != "https" {
        return raw.to_owned();
    }
    let is_lh3 = matches!(
        url.host(),
        Some(Host::Domain(host)) if host.eq_ignore_ascii_case("lh3.googleusercontent.com")
    );
    if !is_lh3 {
        return raw.to_owned();
    }
    let path = url.path().to_owned();
    let last_slash = path.rfind('/').map(|i| i + 1).unwrap_or(0);
    let Some(rel_eq) = path[last_slash..].rfind('=') else {
        return raw.to_owned();
    };
    let eq_idx = last_slash + rel_eq;
    let params = &path[eq_idx + 1..];
    if params.is_empty() {
        return raw.to_owned();
    }

    let mut has_w = false;
    let mut has_h = false;
    let mut has_s = false;
    let mut has_p = false;
    let mut has_c = false;
    for token in params.split('-') {
        if is_numeric_size_token(token, b'w') {
            has_w = true;
        } else if is_numeric_size_token(token, b'h') {
            has_h = true;
        } else if is_numeric_size_token(token, b's') {
            has_s = true;
        } else if token == "p" {
            has_p = true;
        } else if token == "c" {
            has_c = true;
        }
    }
    if !(has_s || (has_w && has_h)) {
        return raw.to_owned();
    }

    let size = target_size.clamp(60, 2400);
    let new_suffix = if has_p {
        format!("=w{size}-h{size}-p-l90-rj")
    } else if has_c {
        format!("=w{size}-h{size}-c-l90-rj")
    } else {
        format!("=w{size}-h{size}-l90-rj")
    };
    let mut new_path = String::with_capacity(eq_idx + new_suffix.len());
    new_path.push_str(&path[..eq_idx]);
    new_path.push_str(&new_suffix);
    url.set_path(&new_path);
    url.into()
}

pub(super) fn extract_thumbnail(value: &Value) -> Option<String> {
    let candidates = [
        &value["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnail"]["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnail"]["musicThumbnailRenderer"]["thumbnails"],
        &value["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnailRenderer"]["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnails"],
        &value["foregroundThumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["foregroundThumbnail"]["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["foregroundThumbnail"]["thumbnail"]["thumbnails"],
        &value["overlay"]["musicItemThumbnailOverlayRenderer"]["thumbnail"]
            ["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["overlay"]["musicItemThumbnailOverlayRenderer"]["thumbnail"]
            ["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["overlay"]["musicItemThumbnailOverlayRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnailOverlay"]["musicItemThumbnailOverlayRenderer"]["thumbnail"]
            ["musicThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnailOverlay"]["musicItemThumbnailOverlayRenderer"]["thumbnail"]
            ["croppedSquareThumbnailRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnailOverlay"]["musicItemThumbnailOverlayRenderer"]["thumbnail"]["thumbnails"],
        &value["thumbnail"]["thumbnails"],
        &value["thumbnails"],
    ];
    for list in candidates {
        if let Some(items) = list.as_array() {
            let mut best: Option<(u64, String)> = None;
            for item in items.iter().take(16) {
                let Some(raw) = item["url"].as_str() else {
                    continue;
                };
                let Some(valid) = validate_thumbnail_url(raw) else {
                    continue;
                };
                let width = item["width"].as_u64().unwrap_or(0);
                if best.as_ref().is_none_or(|(best_w, _)| width >= *best_w) {
                    best = Some((width, valid));
                }
            }
            if let Some((_, url)) = best {
                return Some(upgrade_thumbnail_url(&url, 544));
            }
        }
    }
    None
}

pub(super) fn runs_bounded(value: &Value, max_chars: usize, max_runs: usize) -> String {
    if let Some(simple) = value["simpleText"].as_str() {
        return simple.chars().take(max_chars).collect();
    }
    value["runs"]
        .as_array()
        .map(|items| {
            let mut out = String::new();
            let mut count = 0usize;
            for item in items.iter().take(max_runs) {
                let Some(part) = item["text"].as_str() else {
                    continue;
                };
                for ch in part.chars() {
                    if count >= max_chars {
                        return out;
                    }
                    out.push(ch);
                    count += 1;
                }
            }
            out
        })
        .unwrap_or_default()
}

pub(super) fn runs(value: &Value) -> String {
    runs_bounded(value, MAX_TEXT_CHARS, 32)
}

pub(super) fn format_duration_seconds(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn looks_like_duration(s: &str) -> bool {
    let s = s.trim();
    if s.len() < 4 || s.len() > 12 {
        return false;
    }
    let parts: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return false;
    }
    if parts.last().is_none_or(|sec| sec.len() != 2) {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn looks_like_year(s: &str) -> bool {
    let s = s.trim();
    s.len() == 4
        && (s.starts_with("19") || s.starts_with("20"))
        && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_type_label(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "song" | "video" | "episode" | "album" | "single" | "ep" | "playlist" | "artist" | "podcast"
    )
}

fn endpoint_page_type(endpoint: &Value) -> Option<&str> {
    endpoint["browseEndpoint"]["browseEndpointContextSupportedConfigs"]
        ["browseEndpointContextMusicConfig"]["pageType"]
        .as_str()
}

pub(super) fn is_playlist_browse_id(browse_id: &str) -> bool {
    browse_id.starts_with("VL")
        || browse_id.starts_with("PL")
        || browse_id.starts_with("OLAK5uy_")
        || browse_id.starts_with("RDCLAK5uy_")
        || browse_id == "LM"
        || browse_id == "FEmusic_liked_videos"
        || browse_id == "VLLM"
}

fn infer_kind(page_type: Option<&str>, browse_id: Option<&str>, has_video: bool) -> &'static str {
    if let Some(pt) = page_type {
        match pt {
            "MUSIC_PAGE_TYPE_ALBUM" => return "album",
            "MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL" => return "artist",
            "MUSIC_PAGE_TYPE_PLAYLIST" => return "playlist",
            "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE" => return "podcast",
            _ => {}
        }
    }
    if has_video {
        return "song";
    }
    if let Some(bid) = browse_id {
        if bid.starts_with("MPREb_") {
            return "album";
        }
        if bid.starts_with("UC") || bid.starts_with("MPLAUC") {
            return "artist";
        }
        if bid.starts_with("MPSPP") {
            return "podcast";
        }
        if is_playlist_browse_id(bid) {
            return "playlist";
        }
    }
    "item"
}

fn extract_video_id(renderer: &Value) -> Option<&str> {
    let first = &renderer["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    renderer["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| renderer["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        .or_else(|| {
            renderer["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]
                ["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"]
                .as_str()
        })
        .or_else(|| {
            renderer["thumbnailOverlay"]["musicItemThumbnailOverlayRenderer"]["content"]
                ["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"]
                .as_str()
        })
        .or_else(|| first["runs"][0]["navigationEndpoint"]["watchEndpoint"]["videoId"].as_str())
        .or_else(|| renderer["videoId"].as_str())
        .filter(|id| valid_id(id))
}

fn is_primary_collection_browse(renderer: &Value) -> bool {
    if renderer["playlistItemData"]["videoId"]
        .as_str()
        .is_some_and(valid_id)
        || renderer["navigationEndpoint"]["watchEndpoint"]["videoId"]
            .as_str()
            .is_some_and(valid_id)
    {
        return false;
    }
    renderer["navigationEndpoint"]["browseEndpoint"]["browseId"]
        .as_str()
        .is_some_and(valid_browse_id)
        || renderer["title"]["runs"][0]["navigationEndpoint"]["browseEndpoint"]["browseId"]
            .as_str()
            .is_some_and(valid_browse_id)
}

fn extract_browse_endpoint(renderer: &Value) -> Option<(&str, Option<&str>)> {
    let first_run =
        &renderer["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"][0];
    let endpoints = [
        &renderer["navigationEndpoint"],
        &first_run["navigationEndpoint"],
        &renderer["title"]["runs"][0]["navigationEndpoint"],
        &renderer["clickCommand"],
    ];
    for ep in endpoints {
        if let Some(bid) = ep["browseEndpoint"]["browseId"]
            .as_str()
            .filter(|id| valid_browse_id(id))
        {
            return Some((bid, endpoint_page_type(ep)));
        }
    }
    None
}

#[derive(Default)]
struct MetadataParts {
    artist: Option<String>,
    album: Option<String>,
    duration: Option<String>,
    year: Option<String>,
}

fn split_metadata_runs(value: &Value) -> MetadataParts {
    let mut parts = MetadataParts::default();
    let mut segments: Vec<String> = Vec::new();

    if let Some(items) = value["runs"].as_array() {
        for run in items.iter().take(32) {
            let Some(raw) = run["text"].as_str() else {
                continue;
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed == "•" || trimmed == "·" {
                continue;
            }
            let text: String = trimmed.chars().take(MAX_TEXT_CHARS).collect();
            if looks_like_duration(&text) {
                parts.duration = Some(text.chars().take(MAX_DURATION_CHARS).collect());
                continue;
            }
            if looks_like_year(&text) {
                parts.year = Some(text);
                continue;
            }
            match endpoint_page_type(&run["navigationEndpoint"]) {
                Some("MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL")
                    if parts.artist.is_none() =>
                {
                    parts.artist = Some(text);
                    continue;
                }
                Some("MUSIC_PAGE_TYPE_ALBUM") if parts.album.is_none() => {
                    parts.album = Some(text);
                    continue;
                }
                _ => {}
            }
            if !is_type_label(&text) {
                segments.push(text);
            }
        }
    } else if let Some(simple) = value["simpleText"].as_str() {
        for part in simple.split('•').take(16) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let text: String = trimmed.chars().take(MAX_TEXT_CHARS).collect();
            if looks_like_duration(&text) {
                parts.duration = Some(text.chars().take(MAX_DURATION_CHARS).collect());
            } else if looks_like_year(&text) {
                parts.year = Some(text);
            } else if !is_type_label(&text) {
                segments.push(text);
            }
        }
    }

    let mut seg_iter = segments.into_iter();
    if parts.artist.is_none() {
        parts.artist = seg_iter.next();
    }
    if parts.album.is_none() {
        parts.album = seg_iter.next();
    }
    parts
}

fn parse_responsive_track(renderer: &Value) -> Option<MusicTrack> {
    let id = extract_video_id(renderer)?;
    let first = &renderer["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title = if renderer["title"].is_object() {
        runs(&renderer["title"])
    } else {
        runs(first)
    };
    if title.is_empty() {
        return None;
    }

    let second = &renderer["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let third = &renderer["flexColumns"][2]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let fixed = &renderer["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"];

    let parts = split_metadata_runs(second);

    let artist = if renderer["subtitle"].is_object() {
        runs(&renderer["subtitle"])
    } else if let Some(a) = parts.artist {
        a
    } else {
        runs(second)
    };

    let fixed_text = runs_bounded(fixed, MAX_DURATION_CHARS, 4);
    let duration_text = if !fixed_text.is_empty() && looks_like_duration(&fixed_text) {
        Some(fixed_text)
    } else {
        parts.duration
    };

    let third_text = runs(third);
    let album = parts.album.or_else(|| {
        if !third_text.is_empty() && !looks_like_duration(&third_text) {
            Some(third_text)
        } else {
            None
        }
    });

    Some(MusicTrack {
        id: id.into(),
        title,
        artist,
        album,
        duration_text,
        thumbnail_url: extract_thumbnail(renderer),
    })
}

fn parse_two_row_track(renderer: &Value) -> Option<MusicTrack> {
    if is_primary_collection_browse(renderer) {
        return None;
    }
    let id = extract_video_id(renderer)?;
    let title = runs(&renderer["title"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = &renderer["subtitle"];
    let parts = split_metadata_runs(subtitle);
    let artist = parts.artist.unwrap_or_else(|| runs(subtitle));
    Some(MusicTrack {
        id: id.into(),
        title,
        artist,
        album: parts.album,
        duration_text: parts.duration,
        thumbnail_url: extract_thumbnail(renderer),
    })
}

fn parse_panel_video_track(renderer: &Value) -> Option<MusicTrack> {
    let id = renderer["videoId"].as_str().filter(|id| valid_id(id))?;
    let title = runs(&renderer["title"]);
    if title.is_empty() {
        return None;
    }
    let byline = if renderer["longBylineText"].is_object() {
        &renderer["longBylineText"]
    } else {
        &renderer["shortBylineText"]
    };
    let parts = split_metadata_runs(byline);
    let artist = parts.artist.unwrap_or_else(|| runs(byline));
    let len_text = runs_bounded(&renderer["lengthText"], MAX_DURATION_CHARS, 4);
    let duration_text = if !len_text.is_empty() && looks_like_duration(&len_text) {
        Some(len_text)
    } else {
        parts.duration
    };
    Some(MusicTrack {
        id: id.into(),
        title,
        artist,
        album: parts.album,
        duration_text,
        thumbnail_url: extract_thumbnail(renderer),
    })
}

pub(super) fn collect_tracks(
    value: &Value,
    depth: u8,
    limit: usize,
    seen: &mut HashSet<String>,
    tracks: &mut Vec<MusicTrack>,
) {
    if depth > MAX_DEPTH || tracks.len() >= limit {
        return;
    }
    if let Some(renderer) = value.get("musicResponsiveListItemRenderer") {
        if let Some(track) = parse_responsive_track(renderer) {
            if seen.insert(track.id.clone()) {
                tracks.push(track);
                if tracks.len() >= limit {
                    return;
                }
            }
        }
    }
    if let Some(renderer) = value.get("musicTwoRowItemRenderer") {
        if let Some(track) = parse_two_row_track(renderer) {
            if seen.insert(track.id.clone()) {
                tracks.push(track);
                if tracks.len() >= limit {
                    return;
                }
            }
        }
    }
    if let Some(renderer) = value.get("playlistPanelVideoRenderer") {
        if let Some(track) = parse_panel_video_track(renderer) {
            if seen.insert(track.id.clone()) {
                tracks.push(track);
                if tracks.len() >= limit {
                    return;
                }
            }
        }
    }
    match value {
        Value::Object(map) => {
            for child in map.values() {
                if tracks.len() >= limit {
                    break;
                }
                collect_tracks(child, depth + 1, limit, seen, tracks);
            }
        }
        Value::Array(items) => {
            for child in items {
                if tracks.len() >= limit {
                    break;
                }
                collect_tracks(child, depth + 1, limit, seen, tracks);
            }
        }
        _ => (),
    }
}

fn parse_browse_item_from_renderer(
    renderer: &Value,
    forced_kind: Option<&str>,
    expect_video: Option<bool>,
) -> Option<BrowseItem> {
    let first = &renderer["flexColumns"][0]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title = if renderer["title"].is_object() {
        runs(&renderer["title"])
    } else if renderer["buttonText"].is_object() {
        runs(&renderer["buttonText"])
    } else {
        runs(first)
    };
    if title.is_empty() {
        return None;
    }

    let subtitle = if renderer["subtitle"].is_object() {
        runs(&renderer["subtitle"])
    } else {
        runs(&renderer["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"])
    };

    let video_id = extract_video_id(renderer);
    let browse = extract_browse_endpoint(renderer);
    let primary_collection = is_primary_collection_browse(renderer);
    let thumbnail_url = extract_thumbnail(renderer);

    match expect_video {
        Some(true) => {
            let vid = video_id?;
            Some(BrowseItem {
                id: Some(vid.into()),
                browse_id: None,
                kind: forced_kind.unwrap_or("song").into(),
                title,
                subtitle,
                thumbnail_url,
            })
        }
        Some(false) => {
            if video_id.is_some() && !primary_collection {
                return None;
            }
            let (bid, page_type) = browse?;
            let kind = forced_kind.unwrap_or_else(|| infer_kind(page_type, Some(bid), false));
            Some(BrowseItem {
                id: None,
                browse_id: Some(bid.into()),
                kind: kind.into(),
                title,
                subtitle,
                thumbnail_url,
            })
        }
        None => {
            if primary_collection {
                if let Some((bid, page_type)) = browse {
                    let kind =
                        forced_kind.unwrap_or_else(|| infer_kind(page_type, Some(bid), false));
                    return Some(BrowseItem {
                        id: None,
                        browse_id: Some(bid.into()),
                        kind: kind.into(),
                        title,
                        subtitle,
                        thumbnail_url,
                    });
                }
            }
            if let Some(vid) = video_id {
                Some(BrowseItem {
                    id: Some(vid.into()),
                    browse_id: None,
                    kind: forced_kind.unwrap_or("song").into(),
                    title,
                    subtitle,
                    thumbnail_url,
                })
            } else if let Some((bid, page_type)) = browse {
                let kind = forced_kind.unwrap_or_else(|| infer_kind(page_type, Some(bid), false));
                Some(BrowseItem {
                    id: None,
                    browse_id: Some(bid.into()),
                    kind: kind.into(),
                    title,
                    subtitle,
                    thumbnail_url,
                })
            } else {
                None
            }
        }
    }
}

fn browse_item_key(item: &BrowseItem) -> String {
    match (&item.id, &item.browse_id) {
        (Some(id), _) => format!("v:{id}"),
        (None, Some(bid)) => format!("b:{bid}"),
        (None, None) => format!("t:{}", item.title),
    }
}

fn collect_browse_items_rec(
    value: &Value,
    depth: u8,
    limit: usize,
    forced_kind: Option<&str>,
    expect_video: Option<bool>,
    seen: &mut HashSet<String>,
    items: &mut Vec<BrowseItem>,
) {
    if depth > MAX_DEPTH || items.len() >= limit {
        return;
    }
    for key in [
        "musicResponsiveListItemRenderer",
        "musicTwoRowItemRenderer",
        "musicNavigationButtonRenderer",
    ] {
        if let Some(renderer) = value.get(key) {
            let kind_override = if key == "musicNavigationButtonRenderer" {
                forced_kind.or(Some("category"))
            } else {
                forced_kind
            };
            if let Some(item) =
                parse_browse_item_from_renderer(renderer, kind_override, expect_video)
            {
                if seen.insert(browse_item_key(&item)) {
                    items.push(item);
                    if items.len() >= limit {
                        return;
                    }
                }
            }
        }
    }
    match value {
        Value::Object(map) => {
            for child in map.values() {
                if items.len() >= limit {
                    break;
                }
                collect_browse_items_rec(
                    child,
                    depth + 1,
                    limit,
                    forced_kind,
                    expect_video,
                    seen,
                    items,
                );
            }
        }
        Value::Array(list) => {
            for child in list {
                if items.len() >= limit {
                    break;
                }
                collect_browse_items_rec(
                    child,
                    depth + 1,
                    limit,
                    forced_kind,
                    expect_video,
                    seen,
                    items,
                );
            }
        }
        _ => (),
    }
}

pub(super) fn collect_search_items(value: &Value, filter: SearchFilter) -> Vec<BrowseItem> {
    let (forced_kind, expect_video) = match filter {
        SearchFilter::Songs => (Some("song"), Some(true)),
        SearchFilter::Videos => (Some("video"), Some(true)),
        SearchFilter::Albums => (Some("album"), Some(false)),
        SearchFilter::Artists => (Some("artist"), Some(false)),
        SearchFilter::Playlists => (Some("playlist"), Some(false)),
    };
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    collect_browse_items_rec(
        value,
        0,
        MAX_SEARCH_ITEMS,
        forced_kind,
        expect_video,
        &mut seen,
        &mut items,
    );
    items
}

fn collect_sections(value: &Value, depth: u8, sections: &mut Vec<FeedSection>) {
    if depth > MAX_DEPTH || sections.len() >= MAX_SECTIONS {
        return;
    }
    if let Some(shelf) = value.get("musicCarouselShelfRenderer") {
        let title = runs(&shelf["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        collect_browse_items_rec(
            &shelf["contents"],
            depth + 1,
            MAX_SECTION_ITEMS,
            None,
            None,
            &mut seen,
            &mut items,
        );
        if !items.is_empty() {
            sections.push(FeedSection {
                title: if title.is_empty() {
                    "Featured".into()
                } else {
                    title
                },
                items,
            });
        }
        return;
    }
    if let Some(shelf) = value.get("musicShelfRenderer") {
        let title = runs(&shelf["title"]);
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        collect_browse_items_rec(
            &shelf["contents"],
            depth + 1,
            MAX_SECTION_ITEMS,
            None,
            None,
            &mut seen,
            &mut items,
        );
        if !items.is_empty() {
            sections.push(FeedSection {
                title: if title.is_empty() {
                    "Songs".into()
                } else {
                    title
                },
                items,
            });
        }
        return;
    }
    if let Some(grid) = value
        .get("musicGridRenderer")
        .or_else(|| value.get("gridRenderer"))
    {
        let title = runs(&grid["header"]["gridHeaderRenderer"]["title"]);
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        collect_browse_items_rec(
            &grid["items"],
            depth + 1,
            MAX_SECTION_ITEMS,
            None,
            None,
            &mut seen,
            &mut items,
        );
        if !items.is_empty() {
            sections.push(FeedSection {
                title: if title.is_empty() {
                    "Explore".into()
                } else {
                    title
                },
                items,
            });
        }
        return;
    }
    match value {
        Value::Object(map) => {
            for child in map.values() {
                if sections.len() >= MAX_SECTIONS {
                    break;
                }
                collect_sections(child, depth + 1, sections);
            }
        }
        Value::Array(list) => {
            for child in list {
                if sections.len() >= MAX_SECTIONS {
                    break;
                }
                collect_sections(child, depth + 1, sections);
            }
        }
        _ => (),
    }
}

pub(super) fn parse_home_feed(value: &Value) -> HomeFeed {
    let mut sections = Vec::new();
    collect_sections(value, 0, &mut sections);
    HomeFeed { sections }
}

fn find_first_object<'a>(value: &'a Value, keys: &[&str], depth: u8) -> Option<&'a Value> {
    if depth > MAX_DEPTH {
        return None;
    }
    for key in keys {
        if let Some(found) = value.get(*key) {
            if found.is_object() {
                return Some(found);
            }
        }
    }
    match value {
        Value::Object(map) => {
            for child in map.values() {
                if let Some(found) = find_first_object(child, keys, depth + 1) {
                    return Some(found);
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                if let Some(found) = find_first_object(child, keys, depth + 1) {
                    return Some(found);
                }
            }
        }
        _ => (),
    }
    None
}

pub(super) fn parse_album_detail(value: &Value, browse_id: &str) -> Result<AlbumDetail, String> {
    let header = find_first_object(
        value,
        &[
            "musicResponsiveHeaderRenderer",
            "musicDetailHeaderRenderer",
            "musicHeaderRenderer",
        ],
        0,
    );

    let mut seen = HashSet::new();
    let mut tracks = Vec::new();
    collect_tracks(value, 0, MAX_ALBUM_TRACKS, &mut seen, &mut tracks);

    let is_playlist = is_playlist_browse_id(browse_id);
    let header_thumb = header.and_then(extract_thumbnail);

    let (title, artist, year, thumbnail_url) = if let Some(header) = header {
        let mut title = runs(&header["title"]);
        if title.is_empty() && !tracks.is_empty() {
            title = fallback_collection_title(browse_id).into();
        }
        if title.is_empty() {
            return Err("Album details are missing".into());
        }
        let sub = split_metadata_runs(&header["subtitle"]);
        let strapline_artist = runs(&header["straplineTextOne"]);
        let facepile_artist = header["facepile"]["avatarStackViewModel"]["text"]["content"]
            .as_str()
            .map(|s| s.trim().chars().take(MAX_TEXT_CHARS).collect::<String>())
            .unwrap_or_default();
        let artist = if !strapline_artist.is_empty() {
            strapline_artist
        } else if !facepile_artist.is_empty() {
            facepile_artist
        } else {
            sub.artist.unwrap_or_default()
        };
        let second = split_metadata_runs(&header["secondSubtitle"]);
        let year = sub.year.or(second.year);
        let thumbnail_url = header_thumb
            .clone()
            .or_else(|| tracks.iter().find_map(|t| t.thumbnail_url.clone()));
        (title, artist, year, thumbnail_url)
    } else if !tracks.is_empty() {
        let title = find_first_object(value, &["musicShelfRenderer"], 0)
            .map(|shelf| runs(&shelf["title"]))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| fallback_collection_title(browse_id).into());
        let thumbnail_url = tracks.iter().find_map(|t| t.thumbnail_url.clone());
        (title, String::new(), None, thumbnail_url)
    } else {
        return Err("Album details are missing".into());
    };

    for track in &mut tracks {
        if track.album.is_none() {
            track.album = Some(title.clone());
        }
        if track.artist.is_empty() && !artist.is_empty() {
            track.artist = artist.clone();
        }
        if is_playlist {
            let clones_header = header_thumb.is_some() && track.thumbnail_url == header_thumb;
            if (track.thumbnail_url.is_none() || clones_header) && valid_id(&track.id) {
                track.thumbnail_url =
                    Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", track.id));
            }
        } else if track.thumbnail_url.is_none() {
            track.thumbnail_url = thumbnail_url.clone();
        }
    }

    Ok(AlbumDetail {
        id: browse_id.into(),
        title,
        artist,
        year,
        thumbnail_url,
        tracks,
    })
}

fn fallback_collection_title(browse_id: &str) -> &'static str {
    if browse_id == "FEmusic_liked_videos" || browse_id == "VLLM" || browse_id == "LM" {
        "Liked Music"
    } else if is_playlist_browse_id(browse_id) {
        "Playlist"
    } else {
        "Collection"
    }
}

pub(super) fn parse_artist_detail(value: &Value, browse_id: &str) -> Result<ArtistDetail, String> {
    let header = find_first_object(
        value,
        &[
            "musicImmersiveHeaderRenderer",
            "musicVisualHeaderRenderer",
            "musicDetailHeaderRenderer",
        ],
        0,
    )
    .ok_or("Artist details are missing")?;

    let name = runs(&header["title"]);
    if name.is_empty() {
        return Err("Artist details are missing".into());
    }
    let description = runs_bounded(&header["description"], MAX_DESC_CHARS, 64);
    let thumbnail_url = extract_thumbnail(header);

    let mut seen_tracks = HashSet::new();
    let mut top_tracks = Vec::new();
    collect_tracks(
        value,
        0,
        MAX_ARTIST_TRACKS,
        &mut seen_tracks,
        &mut top_tracks,
    );
    for track in &mut top_tracks {
        if track.artist.is_empty() {
            track.artist = name.clone();
        }
    }

    let mut seen_albums = HashSet::new();
    let mut albums = Vec::new();
    collect_browse_items_rec(
        value,
        0,
        MAX_ARTIST_ALBUMS,
        None,
        Some(false),
        &mut seen_albums,
        &mut albums,
    );

    Ok(ArtistDetail {
        id: browse_id.into(),
        name,
        description,
        thumbnail_url,
        top_tracks,
        albums,
    })
}

pub(super) fn find_lyrics_browse_id(value: &Value, depth: u8) -> Option<String> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(tab) = value.get("tabRenderer") {
        if tab["unselectable"].as_bool() != Some(true) {
            let endpoint = &tab["endpoint"];
            if let Some(bid) = endpoint["browseEndpoint"]["browseId"]
                .as_str()
                .filter(|id| valid_browse_id(id))
            {
                let page_type = endpoint_page_type(endpoint);
                let title = tab["title"].as_str().unwrap_or_default();
                if page_type == Some("MUSIC_PAGE_TYPE_TRACK_LYRICS")
                    || bid.starts_with("MPLYt_")
                    || title.eq_ignore_ascii_case("lyrics")
                {
                    return Some(bid.to_owned());
                }
            }
        }
    }
    match value {
        Value::Object(map) => {
            for child in map.values() {
                if let Some(bid) = find_lyrics_browse_id(child, depth + 1) {
                    return Some(bid);
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                if let Some(bid) = find_lyrics_browse_id(child, depth + 1) {
                    return Some(bid);
                }
            }
        }
        _ => (),
    }
    None
}

fn find_timed_lyrics(value: &Value, depth: u8) -> Option<(&[Value], String)> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(list) = value.get("timedLyricsData").and_then(|v| v.as_array()) {
        let mut source = value["sourceMessage"]
            .as_str()
            .map(|s| s.chars().take(MAX_TEXT_CHARS).collect::<String>())
            .unwrap_or_else(|| runs(&value["sourceMessage"]));
        if source.is_empty() {
            source = runs(&value["footer"]);
        }
        return Some((list.as_slice(), source));
    }
    match value {
        Value::Object(map) => {
            for child in map.values() {
                if let Some(found) = find_timed_lyrics(child, depth + 1) {
                    return Some(found);
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                if let Some(found) = find_timed_lyrics(child, depth + 1) {
                    return Some(found);
                }
            }
        }
        _ => (),
    }
    None
}

pub(crate) fn strip_source_prefix(raw: &str) -> String {
    let mut s = raw.trim();
    while s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("source:")) {
        s = s[7..].trim();
    }
    s.chars().take(MAX_TEXT_CHARS).collect()
}

pub(super) fn parse_lyrics(value: &Value) -> Result<LyricsResult, String> {
    if let Some((timed, source)) = find_timed_lyrics(value, 0) {
        let mut lines = Vec::new();
        let mut plain = String::new();
        let mut total_chars = 0usize;
        for entry in timed.iter().take(MAX_LYRIC_LINES) {
            let Some(raw_line) = entry["lyricLine"].as_str() else {
                continue;
            };
            let text: String = raw_line.chars().take(MAX_TEXT_CHARS).collect();
            if crate::lyrics::has_control_or_excess_replacement(&text)
                || crate::lyrics::is_junk_lyric_line(&text)
            {
                continue;
            }
            let line_chars = text.chars().count();
            if total_chars + line_chars > MAX_LYRICS_CHARS {
                break;
            }
            let start_ms = entry["cueRange"]["startTimeMilliseconds"]
                .as_u64()
                .or_else(|| {
                    entry["cueRange"]["startTimeMilliseconds"]
                        .as_str()
                        .and_then(|s| s.parse::<u64>().ok())
                });
            if !plain.is_empty() {
                plain.push('\n');
                total_chars += 1;
            }
            plain.push_str(&text);
            total_chars += line_chars;
            lines.push(LyricLine { start_ms, text });
        }
        if !lines.is_empty() {
            let synced = lines.iter().any(|l| l.start_ms.is_some());
            let res = LyricsResult {
                lines,
                plain,
                source: strip_source_prefix(&source),
                synced,
            };
            if crate::lyrics::is_valid_lyrics_result(&res) {
                return Ok(res);
            }
        }
    }

    if let Some(shelf) = find_first_object(value, &["musicDescriptionShelfRenderer"], 0) {
        let source = strip_source_prefix(&runs(&shelf["footer"]));
        let source_lower = source.to_ascii_lowercase();
        // Only accept a description shelf when it is clearly lyrics-attributed.
        // Other shelves (artist bios, video descriptions, "Lyrics not available"
        // notices) must never be shown as song lyrics.
        let lyrics_attribution = source_lower.contains("lyric")
            || source_lower.contains("musixmatch")
            || source_lower.contains("genius")
            || source_lower.contains("lrc");
        if !lyrics_attribution {
            return Err("Lyrics are not available for this track".into());
        }
        let plain = runs_bounded(&shelf["description"], MAX_LYRICS_CHARS, 512);
        let plain_lower = plain.to_ascii_lowercase();
        let looks_like_noise = plain_lower.contains("<script")
            || plain_lower.contains("</script")
            || plain_lower.contains("<!doctype")
            || plain_lower.contains("<html")
            || plain.trim().is_empty();
        if !looks_like_noise {
            let lines: Vec<LyricLine> = plain
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .lines()
                .filter(|line| {
                    let t = line.trim();
                    !t.is_empty()
                        && !t.starts_with('<')
                        && !t.to_ascii_lowercase().starts_with("source:")
                        && !crate::lyrics::has_control_or_excess_replacement(t)
                        && !crate::lyrics::is_junk_lyric_line(t)
                })
                .take(MAX_LYRIC_LINES)
                .map(|line| LyricLine {
                    start_ms: None,
                    text: line.chars().take(MAX_TEXT_CHARS).collect(),
                })
                .collect();
            if !lines.is_empty() {
                let res = LyricsResult {
                    lines,
                    plain,
                    source,
                    synced: false,
                };
                if crate::lyrics::is_valid_lyrics_result(&res) {
                    return Ok(res);
                }
            }
        }
    }

    Err("Lyrics are not available for this track".into())
}

pub(super) fn parse_library_section(value: &Value, section: &str) -> LibrarySection {
    let mut seen_tracks = HashSet::new();
    let mut tracks = Vec::new();
    collect_tracks(
        value,
        0,
        MAX_LIBRARY_TRACKS,
        &mut seen_tracks,
        &mut tracks,
    );

    let default_kind = match section {
        "podcasts" => Some("podcast"),
        "playlists" => Some("playlist"),
        _ => None,
    };
    let mut seen_collections = HashSet::new();
    let mut collections = Vec::new();
    collect_browse_items_rec(
        value,
        0,
        MAX_LIBRARY_COLLECTIONS,
        default_kind,
        Some(false),
        &mut seen_collections,
        &mut collections,
    );

    LibrarySection {
        section: section.to_owned(),
        tracks,
        collections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn is_playlist_browse_id_matches_all_playlist_prefixes() {
        for pid in [
            "VLPLabc123",
            "PLxyz789",
            "OLAK5uy_abc",
            "RDCLAK5uy_mix",
            "LM",
            "FEmusic_liked_videos",
            "VLLM",
        ] {
            assert!(is_playlist_browse_id(pid), "expected playlist id: {pid}");
        }
        for non_pid in ["MPREb_album01", "UCartist01", "MPLAUCartist", ""] {
            assert!(
                !is_playlist_browse_id(non_pid),
                "expected non-playlist id: {non_pid}"
            );
        }
    }

    #[test]
    fn extract_thumbnail_supports_all_music_list_item_paths() {
        let cases = [
            (
                "thumbnail.musicThumbnailRenderer",
                json!({ "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/aaaaaaaaaaa/hqdefault.jpg", "width": 480 }] } } } }),
                "https://i.ytimg.com/vi/aaaaaaaaaaa/hqdefault.jpg",
            ),
            (
                "thumbnail.croppedSquareThumbnailRenderer",
                json!({ "thumbnail": { "croppedSquareThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/bbbbbbbbbbb/hqdefault.jpg", "width": 480 }] } } } }),
                "https://i.ytimg.com/vi/bbbbbbbbbbb/hqdefault.jpg",
            ),
            (
                "thumbnailRenderer.musicThumbnailRenderer",
                json!({ "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/ccccccccccc/hqdefault.jpg", "width": 480 }] } } } }),
                "https://i.ytimg.com/vi/ccccccccccc/hqdefault.jpg",
            ),
            (
                "foregroundThumbnail.croppedSquareThumbnailRenderer",
                json!({ "foregroundThumbnail": { "croppedSquareThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/ddddddddddd/hqdefault.jpg", "width": 480 }] } } } }),
                "https://i.ytimg.com/vi/ddddddddddd/hqdefault.jpg",
            ),
            (
                "overlay.musicItemThumbnailOverlayRenderer.thumbnail",
                json!({ "overlay": { "musicItemThumbnailOverlayRenderer": { "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/eeeeeeeeeee/hqdefault.jpg", "width": 480 }] } } } } } }),
                "https://i.ytimg.com/vi/eeeeeeeeeee/hqdefault.jpg",
            ),
            (
                "thumbnailOverlay.musicItemThumbnailOverlayRenderer.thumbnail",
                json!({ "thumbnailOverlay": { "musicItemThumbnailOverlayRenderer": { "thumbnail": { "thumbnails": [{ "url": "https://i.ytimg.com/vi/fffffffffff/hqdefault.jpg", "width": 480 }] } } } }),
                "https://i.ytimg.com/vi/fffffffffff/hqdefault.jpg",
            ),
        ];
        for (label, value, expected) in cases {
            assert_eq!(
                extract_thumbnail(&value).as_deref(),
                Some(expected),
                "failed for {label}"
            );
        }
    }

    #[test]
    fn playlist_tracks_never_clone_header_thumbnail_and_use_per_track_covers() {
        let playlist_cover = "https://lh3.googleusercontent.com/pl_header_cover=w544-h544-l90-rj";
        let track1_cover = "https://lh3.googleusercontent.com/song_one_art=w544-h544-l90-rj";
        let payload = json!({
            "header": {
                "musicResponsiveHeaderRenderer": {
                    "title": {"runs": [{"text": "Daily Mix"}]},
                    "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                        {"url": playlist_cover, "width": 544}
                    ]}}}
                }
            },
            "contents": [
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "song0000001"},
                        "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                            {"url": track1_cover, "width": 120}
                        ]}}},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Own Cover"}]}}}
                        ]
                    }
                },
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "song0000002"},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "No Inline Cover"}]}}}
                        ]
                    }
                },
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "song0000003"},
                        "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                            {"url": playlist_cover, "width": 544}
                        ]}}},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Cloned Header Cover"}]}}}
                        ]
                    }
                }
            ]
        });

        let detail = parse_album_detail(&payload, "VLPLdailyMix01").unwrap();
        assert_eq!(detail.thumbnail_url.as_deref(), Some(playlist_cover));
        assert_eq!(detail.tracks.len(), 3);
        assert_eq!(detail.tracks[0].thumbnail_url.as_deref(), Some(track1_cover));
        assert_eq!(
            detail.tracks[1].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/song0000002/hqdefault.jpg")
        );
        assert_eq!(
            detail.tracks[2].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/song0000003/hqdefault.jpg")
        );
        assert_ne!(detail.tracks[1].thumbnail_url.as_deref(), Some(playlist_cover));
        assert_ne!(detail.tracks[2].thumbnail_url.as_deref(), Some(playlist_cover));
    }

    #[test]
    fn playlist_without_header_preserves_track_zero_cover() {
        let track1_cover = "https://lh3.googleusercontent.com/real_track_one=w544-h544-l90-rj";
        let payload = json!({
            "contents": [
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "liked000001"},
                        "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                            {"url": track1_cover, "width": 120}
                        ]}}},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Track One"}]}}}
                        ]
                    }
                },
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "liked000002"},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Track Two"}]}}}
                        ]
                    }
                }
            ]
        });

        let detail = parse_album_detail(&payload, "FEmusic_liked_videos").unwrap();
        assert_eq!(detail.thumbnail_url.as_deref(), Some(track1_cover));
        assert_eq!(detail.tracks[0].thumbnail_url.as_deref(), Some(track1_cover));
        assert_eq!(
            detail.tracks[1].thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/liked000002/hqdefault.jpg")
        );
    }

    #[test]
    fn album_tracks_keep_own_thumbnail_when_present() {
        let album_cover = "https://lh3.googleusercontent.com/album_hdr=w544-h544-l90-rj";
        let single_cover = "https://lh3.googleusercontent.com/single_art=w544-h544-l90-rj";
        let payload = json!({
            "header": {
                "musicDetailHeaderRenderer": {
                    "title": {"runs": [{"text": "Test Album"}]},
                    "thumbnail": {"croppedSquareThumbnailRenderer": {"thumbnail": {"thumbnails": [
                        {"url": album_cover, "width": 544}
                    ]}}}
                }
            },
            "contents": [
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "albumtrk001"},
                        "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                            {"url": single_cover, "width": 544}
                        ]}}},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Lead Single"}]}}}
                        ]
                    }
                },
                {
                    "musicResponsiveListItemRenderer": {
                        "playlistItemData": {"videoId": "albumtrk002"},
                        "flexColumns": [
                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Album Cut"}]}}}
                        ]
                    }
                }
            ]
        });

        let detail = parse_album_detail(&payload, "MPREb_test01").unwrap();
        assert_eq!(detail.tracks[0].thumbnail_url.as_deref(), Some(single_cover));
        assert_eq!(detail.tracks[1].thumbnail_url.as_deref(), Some(album_cover));
    }
}
