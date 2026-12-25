//! Offline audio download index, quota enforcement, path-traversal safety, and orphan cleanup.
use crate::{
    queue::QueueTrack,
    storage::{atomic_write_json, now_unix_secs, read_json_optional, validate_safe_id},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const DEFAULT_QUOTA_MB: u64 = 512;
pub const MIN_QUOTA_MB: u64 = 64;
pub const MAX_QUOTA_MB: u64 = 16_384;
pub const BYTES_PER_MB: u64 = 1024 * 1024;
pub const ALLOWED_AUDIO_EXTENSIONS: [&str; 7] =
    ["m4a", "webm", "opus", "ogg", "mp3", "wav", "flac"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadedTrack {
    pub track: QueueTrack,
    pub file_name: String,
    pub bytes: u64,
    pub sha256: String,
    pub downloaded_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadsOverview {
    pub items: Vec<DownloadedTrack>,
    pub used_bytes: u64,
    pub quota_bytes: u64,
    pub cache_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct DownloadIndex {
    quota_bytes: u64,
    items: Vec<DownloadedTrack>,
}

impl Default for DownloadIndex {
    fn default() -> Self {
        Self {
            quota_bytes: DEFAULT_QUOTA_MB * BYTES_PER_MB,
            items: Vec::new(),
        }
    }
}

pub fn safe_track_id(id: &str) -> Result<&str, String> {
    validate_safe_id(id, "track")
}

pub fn safe_audio_extension(ext: &str) -> Result<&str, String> {
    let lower = ext.trim().trim_start_matches('.');
    ALLOWED_AUDIO_EXTENSIONS
        .iter()
        .copied()
        .find(|allowed| allowed.eq_ignore_ascii_case(lower))
        .ok_or_else(|| "Unsupported offline audio format".into())
}

const MAX_EXPORT_STEM_CHARS: usize = 120;

fn is_windows_reserved_name(stem: &str) -> bool {
    let base = stem.split('.').next().unwrap_or(stem).trim_end();
    let upper = base.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn sanitize_filename_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        let mapped = match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    out.trim_matches(|c: char| c == ' ' || c == '.').to_string()
}

/// Builds a safe, cross-platform/Windows-compatible audio export filename:
/// `<Artist - Title>.<ext>`. Strips control characters, path separators, Windows
/// reserved characters, trailing dots/spaces, avoids reserved device names, caps
/// length safely, and validates `ext` against `ALLOWED_AUDIO_EXTENSIONS`.
pub fn sanitize_export_filename(artist: &str, title: &str, ext: &str) -> String {
    let safe_ext = safe_audio_extension(ext).unwrap_or("m4a");
    let clean_artist = sanitize_filename_component(artist);
    let clean_title = sanitize_filename_component(title);

    let combined = match (clean_artist.is_empty(), clean_title.is_empty()) {
        (false, false) => format!("{clean_artist} - {clean_title}"),
        (true, false) => clean_title,
        (false, true) => clean_artist,
        (true, true) => "kYuutube Track".to_string(),
    };

    let mut stem: String = combined.chars().take(MAX_EXPORT_STEM_CHARS).collect();
    while stem.ends_with(' ') || stem.ends_with('.') {
        stem.pop();
    }
    if stem.is_empty() {
        stem = "kYuutube Track".to_string();
    } else if is_windows_reserved_name(&stem) {
        stem = format!("_{stem}");
    }
    format!("{stem}.{safe_ext}")
}

fn validate_file_name_for_track(track_id: &str, file_name: &str) -> Result<(), String> {
    safe_track_id(track_id)?;
    if file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains("..")
        || file_name.contains('\0')
    {
        return Err("Invalid download file name".into());
    }
    let Some((stem, ext)) = file_name.split_once('.') else {
        return Err("Download file name must include a supported extension".into());
    };
    if stem != track_id || ext.contains('.') {
        return Err("Download file name does not match track ID".into());
    }
    let _ = safe_audio_extension(ext)?;
    Ok(())
}

fn is_valid_sha256_hex(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub struct DownloadManager {
    cache_dir: PathBuf,
    index_path: PathBuf,
    state: Mutex<DownloadIndex>,
}

impl DownloadManager {
    pub fn new(data_dir: &Path, initial_quota_mb: Option<u64>) -> Self {
        let cache_dir = data_dir.join("downloads");
        let index_path = data_dir.join("downloads_index.json");
        let _ = fs::create_dir_all(&cache_dir);

        let mut index = read_json_optional::<DownloadIndex>(&index_path)
            .ok()
            .flatten()
            .unwrap_or_default();

        if let Some(mb) = initial_quota_mb {
            let clamped = mb.clamp(MIN_QUOTA_MB, MAX_QUOTA_MB);
            index.quota_bytes = clamped * BYTES_PER_MB;
        } else {
            let min_bytes = MIN_QUOTA_MB * BYTES_PER_MB;
            let max_bytes = MAX_QUOTA_MB * BYTES_PER_MB;
            index.quota_bytes = index.quota_bytes.clamp(min_bytes, max_bytes);
        }

        let changed = Self::reconcile_index(&cache_dir, &mut index);
        if changed {
            let _ = atomic_write_json(&index_path, &index);
        }

        Self {
            cache_dir,
            index_path,
            state: Mutex::new(index),
        }
    }

    fn reconcile_index(cache_dir: &Path, index: &mut DownloadIndex) -> bool {
        let mut changed = false;
        let mut seen_ids = HashSet::new();
        let mut live_files = HashSet::new();
        let mut kept = Vec::with_capacity(index.items.len());

        for mut item in std::mem::take(&mut index.items) {
            let Ok(valid_track) = item.track.validated() else {
                changed = true;
                continue;
            };
            item.track = valid_track;
            if validate_file_name_for_track(&item.track.id, &item.file_name).is_err()
                || !is_valid_sha256_hex(&item.sha256)
                || !seen_ids.insert(item.track.id.clone())
            {
                changed = true;
                continue;
            }
            let file_path = cache_dir.join(&item.file_name);
            let Ok(meta) = fs::metadata(&file_path) else {
                changed = true;
                continue;
            };
            if !meta.is_file() || meta.len() == 0 {
                let _ = fs::remove_file(&file_path);
                changed = true;
                continue;
            }
            if item.bytes != meta.len() {
                item.bytes = meta.len();
                changed = true;
            }
            live_files.insert(item.file_name.clone());
            kept.push(item);
        }

        index.items = kept;

        // Remove any orphaned or partial files in the download cache directory.
        if let Ok(entries) = fs::read_dir(cache_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !live_files.contains(&name) {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }

        changed
    }

    pub fn flush(&self) -> Result<(), String> {
        Ok(())
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn target_path_for(&self, id: &str, ext: &str) -> Result<PathBuf, String> {
        let id = safe_track_id(id)?;
        let ext = safe_audio_extension(ext)?;
        let file_name = format!("{id}.{ext}");
        let target = self.cache_dir.join(&file_name);
        if target.parent() != Some(self.cache_dir.as_path()) {
            return Err("Invalid download path".into());
        }
        Ok(target)
    }

    pub fn local_path_for(&self, id: &str) -> Option<PathBuf> {
        let id = safe_track_id(id).ok()?;
        let guard = self.state.lock().ok()?;
        let item = guard.items.iter().find(|i| i.track.id == id)?;
        validate_file_name_for_track(&item.track.id, &item.file_name).ok()?;
        let path = self.cache_dir.join(&item.file_name);
        path.is_file().then_some(path)
    }

    pub fn verify_integrity(&self, track_id: &str) -> Result<bool, String> {
        let id = safe_track_id(track_id)?;
        let (path, expected) = {
            let guard = self
                .state
                .lock()
                .map_err(|_| "Download state unavailable")?;
            let item = guard
                .items
                .iter()
                .find(|item| item.track.id == id)
                .ok_or("Downloaded track not found")?;
            let path = self.cache_dir.join(&item.file_name);
            if path.parent() != Some(self.cache_dir.as_path()) {
                return Ok(false);
            }
            (path, item.sha256.clone())
        };
        let mut file = fs::File::open(&path).map_err(|_| "Saved download is missing")?;
        let mut hasher = Sha256::new();
        let mut buf = [0_u8; 64 * 1024];
        loop {
            let read = file
                .read(&mut buf)
                .map_err(|_| "Could not read saved download")?;
            if read == 0 {
                break;
            }
            hasher.update(&buf[..read]);
        }
        let actual = format!("{:x}", hasher.finalize());
        Ok(actual == expected)
    }

    pub fn remaining_quota_bytes(&self, replacing_track_id: Option<&str>) -> u64 {
        let Ok(guard) = self.state.lock() else {
            return 0;
        };
        let used: u64 = guard
            .items
            .iter()
            .filter(|item| Some(item.track.id.as_str()) != replacing_track_id)
            .map(|item| item.bytes)
            .fold(0_u64, u64::saturating_add);
        guard.quota_bytes.saturating_sub(used)
    }

    fn build_overview(&self, index: &DownloadIndex) -> DownloadsOverview {
        let used_bytes = index
            .items
            .iter()
            .map(|i| i.bytes)
            .fold(0_u64, u64::saturating_add);
        DownloadsOverview {
            items: index.items.clone(),
            used_bytes,
            quota_bytes: index.quota_bytes,
            cache_dir: self.cache_dir.to_string_lossy().into_owned(),
        }
    }

    pub fn overview(&self) -> DownloadsOverview {
        let guard = self
            .state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        self.build_overview(&guard)
    }

    pub fn register_download(
        &self,
        track: QueueTrack,
        file_name: String,
        bytes: u64,
        sha256: String,
    ) -> Result<DownloadedTrack, String> {
        let track = track.validated()?;
        validate_file_name_for_track(&track.id, &file_name)?;
        if !is_valid_sha256_hex(&sha256) {
            return Err("Invalid SHA-256 digest".into());
        }
        let path = self.cache_dir.join(&file_name);
        let meta = fs::metadata(&path).map_err(|_| "Downloaded file does not exist")?;
        if !meta.is_file() || meta.len() == 0 {
            return Err("Downloaded file is empty or invalid".into());
        }
        let actual_bytes = meta.len();
        if bytes != actual_bytes {
            return Err("Downloaded file size mismatch".into());
        }

        let record = DownloadedTrack {
            track: track.clone(),
            file_name: file_name.clone(),
            bytes: actual_bytes,
            sha256,
            downloaded_at: now_unix_secs(),
        };

        let (old_file_to_remove, snapshot) = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "Download state unavailable")?;
            let used_other: u64 = guard
                .items
                .iter()
                .filter(|item| item.track.id != track.id)
                .map(|item| item.bytes)
                .fold(0_u64, u64::saturating_add);
            if used_other.saturating_add(actual_bytes) > guard.quota_bytes {
                let _ = fs::remove_file(&path);
                return Err("Download storage quota exceeded".into());
            }
            let mut old_file = None;
            if let Some(pos) = guard.items.iter().position(|i| i.track.id == track.id) {
                let prev = guard.items.remove(pos);
                if prev.file_name != file_name {
                    old_file = Some(prev.file_name);
                }
            }
            guard.items.insert(0, record.clone());
            (old_file, guard.clone())
        };

        if let Some(old_name) = old_file_to_remove {
            let _ = fs::remove_file(self.cache_dir.join(old_name));
        }
        atomic_write_json(&self.index_path, &snapshot)?;
        Ok(record)
    }

    pub fn remove(&self, track_id: &str) -> Result<DownloadsOverview, String> {
        let track_id = safe_track_id(track_id)?;
        let (removed_file, snapshot) = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "Download state unavailable")?;
            let pos = guard
                .items
                .iter()
                .position(|i| i.track.id == track_id)
                .ok_or("Downloaded track not found")?;
            let removed = guard.items.remove(pos);
            (removed.file_name, guard.clone())
        };
        let _ = fs::remove_file(self.cache_dir.join(removed_file));
        atomic_write_json(&self.index_path, &snapshot)?;
        Ok(self.build_overview(&snapshot))
    }

    pub fn set_quota_mb(&self, quota_mb: u64) -> Result<DownloadsOverview, String> {
        if !(MIN_QUOTA_MB..=MAX_QUOTA_MB).contains(&quota_mb) {
            return Err(format!(
                "Download quota must be between {MIN_QUOTA_MB} MB and {MAX_QUOTA_MB} MB"
            ));
        }
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "Download state unavailable")?;
            guard.quota_bytes = quota_mb * BYTES_PER_MB;
            guard.clone()
        };
        atomic_write_json(&self.index_path, &snapshot)?;
        Ok(self.build_overview(&snapshot))
    }

    pub fn clear_all(&self) -> Result<DownloadsOverview, String> {
        let snapshot = {
            let mut guard = self
                .state
                .lock()
                .map_err(|_| "Download state unavailable")?;
            guard.items.clear();
            guard.clone()
        };
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = fs::remove_file(path);
                }
            }
        }
        atomic_write_json(&self.index_path, &snapshot)?;
        Ok(self.build_overview(&snapshot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_audio_extension_accepts_webm_and_rejects_executables() {
        assert_eq!(safe_audio_extension("webm").unwrap(), "webm");
        assert_eq!(safe_audio_extension(".WEBM").unwrap(), "webm");
        assert_eq!(safe_audio_extension("m4a").unwrap(), "m4a");
        assert_eq!(safe_audio_extension("ogg").unwrap(), "ogg");
        assert!(safe_audio_extension("exe").is_err());
    }

    #[test]
    fn sanitize_export_filename_cleans_reserved_chars_names_lengths_and_ext() {
        assert_eq!(
            sanitize_export_filename("AC/DC", "Back: In *Black*?", "webm"),
            "AC DC - Back In Black.webm"
        );
        assert_eq!(
            sanitize_export_filename("Artist\u{0000}\n", "Title...   ", ".OGG"),
            "Artist - Title.ogg"
        );
        assert_eq!(sanitize_export_filename("", "CON", "m4a"), "_CON.m4a");
        assert_eq!(sanitize_export_filename("", "lpt1.txt", "m4a"), "_lpt1.txt.m4a");
        assert_eq!(sanitize_export_filename("", "aux", "mp3"), "_aux.mp3");
        assert_eq!(sanitize_export_filename("...", "..\\//..", "exe"), "kYuutube Track.m4a");
        assert_eq!(sanitize_export_filename("Only Artist", "", "m4a"), "Only Artist.m4a");
        assert_eq!(sanitize_export_filename("", "Only Title", "webm"), "Only Title.webm");

        let long_title = "a".repeat(300);
        let result = sanitize_export_filename("Band", &long_title, "m4a");
        assert!(result.ends_with(".m4a"));
        let stem = result.strip_suffix(".m4a").unwrap();
        assert!(stem.chars().count() <= MAX_EXPORT_STEM_CHARS);
        assert!(!stem.ends_with(' '));
        assert!(!stem.ends_with('.'));
    }
}
