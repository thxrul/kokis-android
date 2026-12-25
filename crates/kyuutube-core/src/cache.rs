//! Persistent local disk cache for artwork resolutions/bytes, playlist/feed/lyrics JSON,
//! and cross-session audio playback files with strict bounds, LRU eviction, and safe paths.
use crate::{
    downloads::{safe_audio_extension, safe_track_id},
    queue::QueueTrack,
    storage::{
        atomic_write_bytes, now_unix_secs, read_json_optional, sanitize_thumbnail_url,
        schedule_deferred_flush, DeferredFlushable,
    },
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};

pub const MAX_ARTWORK_RESOLUTIONS: usize = 1_500;
pub const ARTWORK_RESOLUTION_TTL_SECS: u64 = 30 * 24 * 60 * 60;
pub const MAX_ARTWORK_BLOB_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ARTWORK_CACHE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ARTWORK_CACHE_FILES: usize = 1_500;

pub const MAX_COLLECTION_CACHE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_COLLECTION_CACHE_FILES: usize = 300;
pub const MAX_COLLECTION_ENTRY_BYTES: u64 = 8 * 1024 * 1024;

pub const MAX_AUDIO_CACHE_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_AUDIO_CACHE_FILES: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedArtworkRecord {
    pub url: String,
    pub source: String,
    #[serde(default)]
    pub width: Option<u32>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct CachedBlobRecord {
    file_name: String,
    content_type: String,
    bytes: u64,
    last_accessed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct ArtworkIndex {
    resolutions: HashMap<String, CachedArtworkRecord>,
    blobs: HashMap<String, CachedBlobRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CollectionEnvelope<T> {
    updated_at: u64,
    payload: T,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedAudioEntry {
    pub track: QueueTrack,
    pub file_name: String,
    pub bytes: u64,
    pub last_accessed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
struct AudioCacheIndex {
    items: HashMap<String, CachedAudioEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CacheStats {
    pub artwork_bytes: u64,
    pub artwork_count: usize,
    pub metadata_bytes: u64,
    pub metadata_count: usize,
    pub audio_bytes: u64,
    pub audio_count: usize,
}

/// Deterministic 128-bit hex hash (two independent FNV-1a lanes) for safe cache filenames.
/// Avoids adding external dependencies while keeping collision probability negligible.
pub fn cache_hash_hex(input: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for (i, b) in input.bytes().enumerate() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
        h2 ^= (b as u64) ^ ((i as u64).wrapping_mul(0x9e37));
        h2 = h2.wrapping_mul(0x0000_0100_0000_01d7).rotate_left(7);
    }
    format!("{h1:016x}{h2:016x}")
}

fn sanitize_namespace(ns: &str) -> Result<&str, String> {
    if ns.is_empty()
        || ns.len() > 32
        || !ns
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Invalid cache namespace".into());
    }
    Ok(ns)
}

fn ext_for_content_type(ct: &str) -> &'static str {
    let lower = ct.to_ascii_lowercase();
    if lower.contains("png") {
        "png"
    } else if lower.contains("webp") {
        "webp"
    } else {
        "jpg"
    }
}

fn is_temp_file_name(name: &str) -> bool {
    name.starts_with('.') || name.contains(".tmp.") || name.contains(".part.")
}

fn cleanup_temp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if is_temp_file_name(name) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

struct MediaCacheInner {
    artwork_dir: PathBuf,
    artwork_index_path: PathBuf,
    collections_dir: PathBuf,
    audio_dir: PathBuf,
    audio_index_path: PathBuf,
    artwork_index: Mutex<ArtworkIndex>,
    audio_index: Mutex<AudioCacheIndex>,
    artwork_dirty: AtomicBool,
    audio_dirty: AtomicBool,
    scheduled: AtomicBool,
    flush_lock: Mutex<()>,
}

impl MediaCacheInner {
    fn flush_inner(&self, force: bool) -> Result<(), String> {
        let _flush_guard = self
            .flush_lock
            .lock()
            .map_err(|_| "Cache flush lock unavailable")?;

        if force || self.artwork_dirty.swap(false, Ordering::AcqRel) {
            let bytes = {
                let guard = self
                    .artwork_index
                    .lock()
                    .map_err(|_| "Artwork cache index unavailable")?;
                serde_json::to_vec(&*guard)
                    .map_err(|_| "Could not serialize artwork cache index".to_string())?
            };
            if let Err(err) = atomic_write_bytes(&self.artwork_index_path, &bytes) {
                self.artwork_dirty.store(true, Ordering::Release);
                return Err(err);
            }
        }

        if force || self.audio_dirty.swap(false, Ordering::AcqRel) {
            let bytes = {
                let guard = self
                    .audio_index
                    .lock()
                    .map_err(|_| "Audio cache index unavailable")?;
                serde_json::to_vec(&*guard)
                    .map_err(|_| "Could not serialize audio cache index".to_string())?
            };
            if let Err(err) = atomic_write_bytes(&self.audio_index_path, &bytes) {
                self.audio_dirty.store(true, Ordering::Release);
                return Err(err);
            }
        }

        Ok(())
    }
}

impl DeferredFlushable for MediaCacheInner {
    fn flush_if_dirty(&self) {
        self.scheduled.store(false, Ordering::Release);
        let _ = self.flush_inner(false);
    }
}

#[derive(Clone)]
pub struct MediaCache {
    inner: Arc<MediaCacheInner>,
}

impl Drop for MediaCache {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            let _ = self.flush();
        }
    }
}

impl MediaCache {
    pub fn new(data_dir: &Path) -> Self {
        let root = data_dir.join("cache");
        let artwork_dir = root.join("artwork");
        let collections_dir = root.join("collections");
        let audio_dir = root.join("audio");
        let artwork_index_path = root.join("artwork_index.json");
        let audio_index_path = root.join("audio_index.json");

        let _ = fs::create_dir_all(&artwork_dir);
        let _ = fs::create_dir_all(&collections_dir);
        let _ = fs::create_dir_all(&audio_dir);

        cleanup_temp_files(&artwork_dir);
        cleanup_temp_files(&collections_dir);
        cleanup_temp_files(&audio_dir);

        let mut artwork_index = read_json_optional::<ArtworkIndex>(&artwork_index_path)
            .ok()
            .flatten()
            .unwrap_or_default();
        artwork_index
            .blobs
            .retain(|_, rec| artwork_dir.join(&rec.file_name).is_file());

        let mut audio_index = read_json_optional::<AudioCacheIndex>(&audio_index_path)
            .ok()
            .flatten()
            .unwrap_or_default();
        audio_index.items.retain(|id, entry| {
            safe_track_id(id).is_ok()
                && !entry.file_name.contains(['/', '\\'])
                && !entry.file_name.contains("..")
                && audio_dir.join(&entry.file_name).is_file()
        });

        Self {
            inner: Arc::new(MediaCacheInner {
                artwork_dir,
                artwork_index_path,
                collections_dir,
                audio_dir,
                audio_index_path,
                artwork_index: Mutex::new(artwork_index),
                audio_index: Mutex::new(audio_index),
                artwork_dirty: AtomicBool::new(false),
                audio_dirty: AtomicBool::new(false),
                scheduled: AtomicBool::new(false),
                flush_lock: Mutex::new(()),
            }),
        }
    }

    fn schedule_flush(&self) {
        if !self.inner.scheduled.swap(true, Ordering::AcqRel) {
            let weak: Weak<dyn DeferredFlushable> = Arc::downgrade(&self.inner) as _;
            schedule_deferred_flush(weak);
        }
    }

    pub fn flush(&self) -> Result<(), String> {
        self.inner.flush_inner(false)
    }

    // ------------------------------------------------------------------
    // Artwork resolution & image blob cache
    // ------------------------------------------------------------------

    pub fn get_artwork_resolution(&self, key: &str) -> Option<CachedArtworkRecord> {
        let now = now_unix_secs();
        let guard = self.inner.artwork_index.lock().ok()?;
        let rec = guard.resolutions.get(key)?;
        if now.saturating_sub(rec.updated_at) > ARTWORK_RESOLUTION_TTL_SECS {
            return None;
        }
        sanitize_thumbnail_url(Some(&rec.url))?;
        Some(rec.clone())
    }

    pub fn put_artwork_resolution(
        &self,
        key: String,
        url: String,
        source: String,
        width: Option<u32>,
    ) {
        let Some(clean_url) = sanitize_thumbnail_url(Some(&url)) else {
            return;
        };
        let now = now_unix_secs();
        if let Ok(mut guard) = self.inner.artwork_index.lock() {
            guard.resolutions.insert(
                key,
                CachedArtworkRecord {
                    url: clean_url,
                    source,
                    width,
                    updated_at: now,
                },
            );
            if guard.resolutions.len() > MAX_ARTWORK_RESOLUTIONS {
                let mut entries: Vec<(String, u64)> = guard
                    .resolutions
                    .iter()
                    .map(|(k, v)| (k.clone(), v.updated_at))
                    .collect();
                entries.sort_unstable_by_key(|(_, ts)| *ts);
                let drop_count = guard.resolutions.len().saturating_sub(MAX_ARTWORK_RESOLUTIONS);
                for (old_key, _) in entries.into_iter().take(drop_count) {
                    guard.resolutions.remove(&old_key);
                }
            }
            self.inner.artwork_dirty.store(true, Ordering::Release);
            self.schedule_flush();
        }
    }

    pub fn get_artwork_blob(&self, url: &str) -> Option<(Vec<u8>, String)> {
        let hash = cache_hash_hex(url);
        let (file_name, content_type) = {
            let mut guard = self.inner.artwork_index.lock().ok()?;
            let rec = guard.blobs.get_mut(&hash)?;
            rec.last_accessed = now_unix_secs();
            self.inner.artwork_dirty.store(true, Ordering::Release);
            (rec.file_name.clone(), rec.content_type.clone())
        };
        let path = self.inner.artwork_dir.join(&file_name);
        if path.parent() != Some(&self.inner.artwork_dir) {
            return None;
        }
        let mut file = match File::open(&path) {
            Ok(f) => f,
            Err(_) => {
                if let Ok(mut guard) = self.inner.artwork_index.lock() {
                    guard.blobs.remove(&hash);
                    self.inner.artwork_dirty.store(true, Ordering::Release);
                }
                return None;
            }
        };
        let mut buf = Vec::new();
        file.by_ref()
            .take((MAX_ARTWORK_BLOB_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .ok()?;
        if buf.is_empty() || buf.len() > MAX_ARTWORK_BLOB_BYTES {
            return None;
        }
        Some((buf, content_type))
    }

    pub fn put_artwork_blob(
        &self,
        url: &str,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<(), String> {
        if sanitize_thumbnail_url(Some(url)).is_none() {
            return Err("Artwork URL is not allowlisted".into());
        }
        if bytes.is_empty() || bytes.len() > MAX_ARTWORK_BLOB_BYTES {
            return Err("Artwork blob outside allowed size bounds".into());
        }
        let hash = cache_hash_hex(url);
        let ext = ext_for_content_type(content_type);
        let file_name = format!("{hash}.{ext}");
        let path = self.inner.artwork_dir.join(&file_name);
        atomic_write_bytes(&path, bytes)?;

        let clean_ct = match ext {
            "png" => "image/png",
            "webp" => "image/webp",
            _ => "image/jpeg",
        }
        .to_string();

        let to_delete = {
            let mut guard = self
                .inner
                .artwork_index
                .lock()
                .map_err(|_| "Artwork cache index unavailable")?;
            if let Some(prev) = guard.blobs.insert(
                hash.clone(),
                CachedBlobRecord {
                    file_name: file_name.clone(),
                    content_type: clean_ct,
                    bytes: bytes.len() as u64,
                    last_accessed: now_unix_secs(),
                },
            ) {
                if prev.file_name != file_name {
                    let _ = fs::remove_file(self.inner.artwork_dir.join(&prev.file_name));
                }
            }
            let mut total: u64 = guard.blobs.values().map(|r| r.bytes).sum();
            let mut victims = Vec::new();
            if total > MAX_ARTWORK_CACHE_BYTES || guard.blobs.len() > MAX_ARTWORK_CACHE_FILES {
                let mut sorted: Vec<(String, String, u64, u64)> = guard
                    .blobs
                    .iter()
                    .filter(|(k, _)| *k != &hash)
                    .map(|(k, v)| (k.clone(), v.file_name.clone(), v.bytes, v.last_accessed))
                    .collect();
                sorted.sort_unstable_by_key(|(_, _, _, ts)| *ts);
                for (old_key, old_file, old_bytes, _) in sorted {
                    if total <= MAX_ARTWORK_CACHE_BYTES
                        && guard.blobs.len() <= MAX_ARTWORK_CACHE_FILES
                    {
                        break;
                    }
                    guard.blobs.remove(&old_key);
                    total = total.saturating_sub(old_bytes);
                    victims.push(old_file);
                }
            }
            victims
        };

        for file in to_delete {
            let _ = fs::remove_file(self.inner.artwork_dir.join(file));
        }
        self.inner.artwork_dirty.store(true, Ordering::Release);
        self.schedule_flush();
        Ok(())
    }

    // ------------------------------------------------------------------
    // Collection / feed / lyrics JSON cache
    // ------------------------------------------------------------------

    pub fn get_json<T: DeserializeOwned>(
        &self,
        namespace: &str,
        key: &str,
        max_age_secs: u64,
    ) -> Option<(T, bool)> {
        let ns = sanitize_namespace(namespace).ok()?;
        let path = self
            .inner
            .collections_dir
            .join(format!("{ns}_{}.json", cache_hash_hex(key)));
        let env: CollectionEnvelope<T> = read_json_optional(&path).ok().flatten()?;
        let age = now_unix_secs().saturating_sub(env.updated_at);
        let is_stale = max_age_secs != u64::MAX && age > max_age_secs;
        Some((env.payload, is_stale))
    }

    pub fn put_json<T: Serialize>(
        &self,
        namespace: &str,
        key: &str,
        value: &T,
    ) -> Result<(), String> {
        let ns = sanitize_namespace(namespace)?;
        let env = CollectionEnvelope {
            updated_at: now_unix_secs(),
            payload: value,
        };
        let bytes = serde_json::to_vec(&env)
            .map_err(|_| "Could not serialize cache entry".to_string())?;
        if bytes.len() as u64 > MAX_COLLECTION_ENTRY_BYTES {
            return Err("Cache entry exceeds size limit".into());
        }
        let path = self
            .inner
            .collections_dir
            .join(format!("{ns}_{}.json", cache_hash_hex(key)));
        atomic_write_bytes(&path, &bytes)?;
        self.prune_collections_dir();
        Ok(())
    }

    pub fn remove_json(&self, namespace: &str, key: &str) {
        let Ok(ns) = sanitize_namespace(namespace) else {
            return;
        };
        let path = self
            .inner
            .collections_dir
            .join(format!("{ns}_{}.json", cache_hash_hex(key)));
        let _ = fs::remove_file(path);
    }

    fn prune_collections_dir(&self) {
        let Ok(read) = fs::read_dir(&self.inner.collections_dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
        let mut total: u64 = 0;
        for entry in read.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                let len = meta.len();
                let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                total = total.saturating_add(len);
                files.push((path, len, mtime));
            }
        }
        if total <= MAX_COLLECTION_CACHE_BYTES && files.len() <= MAX_COLLECTION_CACHE_FILES {
            return;
        }
        files.sort_unstable_by_key(|(_, _, mtime)| *mtime);
        let mut remaining = files.len();
        for (path, len, _) in files {
            if total <= MAX_COLLECTION_CACHE_BYTES && remaining <= MAX_COLLECTION_CACHE_FILES {
                break;
            }
            let _ = fs::remove_file(path);
            total = total.saturating_sub(len);
            remaining = remaining.saturating_sub(1);
        }
    }

    // ------------------------------------------------------------------
    // Cross-session audio playback cache (LRU, separate from Downloads)
    // ------------------------------------------------------------------

    pub fn audio_target_path(&self, track_id: &str, ext: &str) -> Result<PathBuf, String> {
        let id = safe_track_id(track_id)?;
        let clean_ext = safe_audio_extension(ext)?;
        let path = self.inner.audio_dir.join(format!("{id}.{clean_ext}"));
        if path.parent() != Some(&self.inner.audio_dir) {
            return Err("Invalid audio cache path".into());
        }
        Ok(path)
    }

    pub fn audio_path_for(&self, track_id: &str) -> Option<(PathBuf, Option<QueueTrack>)> {
        let id = safe_track_id(track_id).ok()?;
        let (file_name, track) = {
            let mut guard = self.inner.audio_index.lock().ok()?;
            let entry = guard.items.get_mut(id)?;
            entry.last_accessed = now_unix_secs();
            self.inner.audio_dirty.store(true, Ordering::Release);
            (entry.file_name.clone(), entry.track.clone())
        };
        let path = self.inner.audio_dir.join(&file_name);
        if path.parent() != Some(&self.inner.audio_dir) {
            return None;
        }
        if path.is_file() {
            self.schedule_flush();
            Some((path, Some(track)))
        } else {
            if let Ok(mut guard) = self.inner.audio_index.lock() {
                guard.items.remove(id);
                self.inner.audio_dirty.store(true, Ordering::Release);
            }
            None
        }
    }

    pub fn register_cached_audio(
        &self,
        track: QueueTrack,
        file_name: String,
        bytes: u64,
    ) -> Result<(), String> {
        let track = track.into_validated()?;
        if file_name.contains(['/', '\\']) || file_name.contains("..") || file_name.contains('\0') {
            return Err("Invalid cached audio file name".into());
        }
        let target = self.inner.audio_dir.join(&file_name);
        if target.parent() != Some(&self.inner.audio_dir) || !target.is_file() {
            return Err("Cached audio file is missing".into());
        }
        if bytes > MAX_AUDIO_CACHE_BYTES {
            let _ = fs::remove_file(&target);
            return Err("Audio file exceeds playback cache limit".into());
        }

        let track_id = track.id.clone();
        let victims = {
            let mut guard = self
                .inner
                .audio_index
                .lock()
                .map_err(|_| "Audio cache index unavailable")?;
            if let Some(prev) = guard.items.insert(
                track_id.clone(),
                CachedAudioEntry {
                    track,
                    file_name: file_name.clone(),
                    bytes,
                    last_accessed: now_unix_secs(),
                },
            ) {
                if prev.file_name != file_name {
                    let _ = fs::remove_file(self.inner.audio_dir.join(&prev.file_name));
                }
            }
            let mut total: u64 = guard.items.values().map(|e| e.bytes).sum();
            let mut to_remove = Vec::new();
            if total > MAX_AUDIO_CACHE_BYTES || guard.items.len() > MAX_AUDIO_CACHE_FILES {
                let mut sorted: Vec<(String, String, u64, u64)> = guard
                    .items
                    .iter()
                    .filter(|(k, _)| *k != &track_id)
                    .map(|(k, v)| (k.clone(), v.file_name.clone(), v.bytes, v.last_accessed))
                    .collect();
                sorted.sort_unstable_by_key(|(_, _, _, ts)| *ts);
                for (old_id, old_file, old_bytes, _) in sorted {
                    if total <= MAX_AUDIO_CACHE_BYTES && guard.items.len() <= MAX_AUDIO_CACHE_FILES
                    {
                        break;
                    }
                    guard.items.remove(&old_id);
                    total = total.saturating_sub(old_bytes);
                    to_remove.push(old_file);
                }
            }
            to_remove
        };
        for file in victims {
            let _ = fs::remove_file(self.inner.audio_dir.join(file));
        }
        self.inner.audio_dirty.store(true, Ordering::Release);
        self.schedule_flush();
        Ok(())
    }

    pub fn stats(&self) -> CacheStats {
        let (artwork_bytes, artwork_count) = self
            .inner
            .artwork_index
            .lock()
            .map(|g| (g.blobs.values().map(|r| r.bytes).sum(), g.blobs.len()))
            .unwrap_or((0, 0));
        let (audio_bytes, audio_count) = self
            .inner
            .audio_index
            .lock()
            .map(|g| (g.items.values().map(|e| e.bytes).sum(), g.items.len()))
            .unwrap_or((0, 0));
        let (mut metadata_bytes, mut metadata_count) = (0u64, 0usize);
        if let Ok(read) = fs::read_dir(&self.inner.collections_dir) {
            for entry in read.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        metadata_bytes = metadata_bytes.saturating_add(meta.len());
                        metadata_count += 1;
                    }
                }
            }
        }
        CacheStats {
            artwork_bytes,
            artwork_count,
            metadata_bytes,
            metadata_count,
            audio_bytes,
            audio_count,
        }
    }

    pub fn clear_all(&self) -> Result<(), String> {
        if let Ok(mut guard) = self.inner.artwork_index.lock() {
            guard.resolutions.clear();
            guard.blobs.clear();
            self.inner.artwork_dirty.store(true, Ordering::Release);
        }
        if let Ok(mut guard) = self.inner.audio_index.lock() {
            guard.items.clear();
            self.inner.audio_dirty.store(true, Ordering::Release);
        }
        for dir in [
            &self.inner.artwork_dir,
            &self.inner.collections_dir,
            &self.inner.audio_dir,
        ] {
            if let Ok(read) = fs::read_dir(dir) {
                for entry in read.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        let _ = fs::remove_file(path);
                    }
                }
            }
        }
        self.inner.flush_inner(true)
    }
}
