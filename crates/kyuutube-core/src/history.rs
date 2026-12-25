//! Local listening history ring buffer and offline listening statistics (zero telemetry).
use crate::{
    queue::QueueTrack,
    storage::{
        atomic_write_bytes, now_unix_secs, read_json_optional, schedule_deferred_flush,
        DeferredFlushable,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};

const FX_SEED: u64 = 0x517C_C1B7_2722_0A95;

#[derive(Default)]
struct FxHasher(u64);

impl FxHasher {
    #[inline]
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(FX_SEED);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[..8]);
            self.add(u64::from_ne_bytes(chunk));
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let mut chunk = [0u8; 4];
            chunk.copy_from_slice(&bytes[..4]);
            self.add(u32::from_ne_bytes(chunk) as u64);
            bytes = &bytes[4..];
        }
        if bytes.len() >= 2 {
            let mut chunk = [0u8; 2];
            chunk.copy_from_slice(&bytes[..2]);
            self.add(u16::from_ne_bytes(chunk) as u64);
            bytes = &bytes[2..];
        }
        if let Some(&b) = bytes.first() {
            self.add(b as u64);
        }
    }
}

#[derive(Default)]
struct FxBuildHasher;

impl BuildHasher for FxBuildHasher {
    type Hasher = FxHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FxHasher::default()
    }
}

pub const MAX_HISTORY_ENTRIES: usize = 500;
pub const MAX_ENTRY_DURATION_SECONDS: u64 = 86_400;
pub const TOP_STATS_LIMIT: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub track: QueueTrack,
    pub played_at: u64,
    pub duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackStat {
    pub track: QueueTrack,
    pub play_count: u64,
    pub total_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArtistStat {
    pub artist: String,
    pub play_count: u64,
    pub total_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ListeningStats {
    pub recent: Vec<HistoryEntry>,
    pub total_plays: u64,
    pub total_seconds: u64,
    pub top_tracks: Vec<TrackStat>,
    pub top_artists: Vec<ArtistStat>,
    #[serde(default)]
    pub track_play_counts: HashMap<String, u64>,
}

pub fn validate_history_entry(entry: &HistoryEntry) -> Result<HistoryEntry, String> {
    let track = entry.track.validated()?;
    Ok(HistoryEntry {
        track,
        played_at: entry.played_at,
        duration_seconds: entry.duration_seconds.min(MAX_ENTRY_DURATION_SECONDS),
    })
}

pub fn validate_history_entry_owned(mut entry: HistoryEntry) -> Result<HistoryEntry, String> {
    entry.track = entry.track.into_validated()?;
    entry.duration_seconds = entry.duration_seconds.min(MAX_ENTRY_DURATION_SECONDS);
    Ok(entry)
}

struct HistoryInner {
    path: PathBuf,
    entries: Mutex<VecDeque<HistoryEntry>>,
    dirty: AtomicBool,
    scheduled: AtomicBool,
    flush_lock: Mutex<()>,
}

impl HistoryInner {
    fn flush_inner(&self, force: bool) -> Result<(), String> {
        let _flush_guard = self
            .flush_lock
            .lock()
            .map_err(|_| "History flush lock unavailable")?;
        let bytes = {
            let guard = self
                .entries
                .lock()
                .map_err(|_| "History state unavailable")?;
            let was_dirty = self.dirty.swap(false, Ordering::AcqRel);
            if !force && !was_dirty {
                return Ok(());
            }
            serde_json::to_vec(&*guard)
                .map_err(|_| "Could not serialize history state to JSON".to_string())?
        };
        if let Err(err) = atomic_write_bytes(&self.path, &bytes) {
            self.dirty.store(true, Ordering::Release);
            return Err(err);
        }
        Ok(())
    }
}

impl DeferredFlushable for HistoryInner {
    fn flush_if_dirty(&self) {
        self.scheduled.store(false, Ordering::Release);
        let _ = self.flush_inner(false);
    }
}

pub struct HistoryManager {
    inner: Arc<HistoryInner>,
}

impl Drop for HistoryManager {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl HistoryManager {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("history.json");
        let loaded: VecDeque<HistoryEntry> = read_json_optional::<Vec<HistoryEntry>>(&path)
            .ok()
            .flatten()
            .unwrap_or_default()
            .into_iter()
            .take(MAX_HISTORY_ENTRIES)
            .filter_map(|e| validate_history_entry_owned(e).ok())
            .collect();
        Self {
            inner: Arc::new(HistoryInner {
                path,
                entries: Mutex::new(loaded),
                dirty: AtomicBool::new(false),
                scheduled: AtomicBool::new(false),
                flush_lock: Mutex::new(()),
            }),
        }
    }

    pub(crate) fn with_ref<R>(&self, f: impl FnOnce(&VecDeque<HistoryEntry>) -> R) -> R {
        let guard = self.inner.entries.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    fn mark_dirty(&self) {
        self.inner.dirty.store(true, Ordering::Release);
        if !self.inner.scheduled.swap(true, Ordering::AcqRel) {
            let weak: Weak<dyn DeferredFlushable> = Arc::downgrade(&self.inner) as _;
            schedule_deferred_flush(weak);
        }
    }

    pub fn flush(&self) -> Result<(), String> {
        self.inner.flush_inner(false)
    }

    pub fn record_play(
        &self,
        track: QueueTrack,
        duration_seconds: u64,
    ) -> Result<HistoryEntry, String> {
        let entry = HistoryEntry {
            track: track.into_validated()?,
            played_at: now_unix_secs(),
            duration_seconds: duration_seconds.min(MAX_ENTRY_DURATION_SECONDS),
        };
        {
            let mut guard = self
                .inner
                .entries
                .lock()
                .map_err(|_| "History state unavailable")?;
            if guard.capacity() == 0 {
                guard.reserve(128);
            }
            guard.push_front(entry.clone());
            while guard.len() > MAX_HISTORY_ENTRIES {
                guard.pop_back();
            }
        }
        self.mark_dirty();
        Ok(entry)
    }

    pub fn entries(&self) -> Vec<HistoryEntry> {
        self.inner
            .entries
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn stats(&self, recent_limit: Option<usize>) -> ListeningStats {
        let Ok(guard) = self.inner.entries.lock() else {
            return ListeningStats::default();
        };
        let limit = recent_limit.unwrap_or(50).min(MAX_HISTORY_ENTRIES);
        let mut total_plays: u64 = 0;
        let mut total_seconds: u64 = 0;
        let mut track_map: HashMap<&str, (&QueueTrack, u64, u64), FxBuildHasher> =
            HashMap::with_capacity_and_hasher(guard.len().min(128), FxBuildHasher);
        let mut artist_map: HashMap<&str, (u64, u64), FxBuildHasher> =
            HashMap::with_capacity_and_hasher(guard.len().min(64), FxBuildHasher);

        for entry in guard.iter() {
            total_plays = total_plays.saturating_add(1);
            total_seconds = total_seconds.saturating_add(entry.duration_seconds);

            track_map
                .entry(entry.track.id.as_str())
                .and_modify(|stat| {
                    stat.1 = stat.1.saturating_add(1);
                    stat.2 = stat.2.saturating_add(entry.duration_seconds);
                })
                .or_insert((&entry.track, 1, entry.duration_seconds));

            let artist = entry.track.artist.trim();
            if !artist.is_empty() {
                artist_map
                    .entry(artist)
                    .and_modify(|stat| {
                        stat.0 = stat.0.saturating_add(1);
                        stat.1 = stat.1.saturating_add(entry.duration_seconds);
                    })
                    .or_insert((1, entry.duration_seconds));
            }
        }

        let mut track_play_counts: HashMap<String, u64> =
            HashMap::with_capacity(track_map.len());
        let mut track_refs: Vec<(&QueueTrack, u64, u64)> = Vec::with_capacity(track_map.len());
        for (id, stat) in track_map {
            track_play_counts.insert(id.to_owned(), stat.1);
            track_refs.push(stat);
        }

        let cmp_track = |a: &(&QueueTrack, u64, u64), b: &(&QueueTrack, u64, u64)| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.id.cmp(&b.0.id))
        };
        if track_refs.len() > TOP_STATS_LIMIT {
            track_refs.select_nth_unstable_by(TOP_STATS_LIMIT, cmp_track);
            track_refs.truncate(TOP_STATS_LIMIT);
        }
        track_refs.sort_unstable_by(cmp_track);
        let top_tracks: Vec<TrackStat> = track_refs
            .into_iter()
            .map(|(track, play_count, total_seconds)| TrackStat {
                track: track.clone(),
                play_count,
                total_seconds,
            })
            .collect();

        let mut artist_refs: Vec<(&str, u64, u64)> = artist_map
            .into_iter()
            .map(|(artist, (play_count, total_seconds))| (artist, play_count, total_seconds))
            .collect();
        let cmp_artist = |a: &(&str, u64, u64), b: &(&str, u64, u64)| {
            b.1.cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.cmp(b.0))
        };
        if artist_refs.len() > TOP_STATS_LIMIT {
            artist_refs.select_nth_unstable_by(TOP_STATS_LIMIT, cmp_artist);
            artist_refs.truncate(TOP_STATS_LIMIT);
        }
        artist_refs.sort_unstable_by(cmp_artist);
        let top_artists: Vec<ArtistStat> = artist_refs
            .into_iter()
            .map(|(artist, play_count, total_seconds)| ArtistStat {
                artist: artist.to_owned(),
                play_count,
                total_seconds,
            })
            .collect();

        let mut recent: Vec<HistoryEntry> = Vec::with_capacity(guard.len().min(limit));
        recent.extend(guard.iter().take(limit).cloned());

        ListeningStats {
            recent,
            total_plays,
            total_seconds,
            top_tracks,
            top_artists,
            track_play_counts,
        }
    }

    pub fn replace_all(&self, entries: Vec<HistoryEntry>) -> Result<(), String> {
        if entries.len() > MAX_HISTORY_ENTRIES {
            return Err(format!(
                "History backup cannot exceed {MAX_HISTORY_ENTRIES} entries"
            ));
        }
        let validated = entries
            .into_iter()
            .map(validate_history_entry_owned)
            .collect::<Result<Vec<_>, _>>()?;
        {
            let mut guard = self
                .inner
                .entries
                .lock()
                .map_err(|_| "History state unavailable")?;
            *guard = VecDeque::from(validated);
        }
        self.mark_dirty();
        Ok(())
    }

    pub fn clear(&self) -> Result<(), String> {
        {
            let mut guard = self
                .inner
                .entries
                .lock()
                .map_err(|_| "History state unavailable")?;
            guard.clear();
        }
        self.mark_dirty();
        Ok(())
    }
}
