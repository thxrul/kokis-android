//! Playback queue state, deterministic shuffle, repeat modes, and resume persistence.
use crate::storage::{
    atomic_write_bytes, read_json_optional, sanitize_bounded_text, sanitize_bounded_text_in_place,
    sanitize_thumbnail_url, sanitize_thumbnail_url_in_place, schedule_deferred_flush,
    validate_safe_id, DeferredFlushable, MAX_DURATION_TEXT_LEN, MAX_TEXT_FIELD_LEN,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};

pub const MAX_QUEUE_LEN: usize = 500;
const DEFAULT_SHUFFLE_SEED: u64 = 0x517C_C1B7_2722_0A95;

/// Copy-on-write shared track slice so returning state snapshots avoids deep-cloning up to 500 tracks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SharedTracks(Arc<Vec<QueueTrack>>);

impl SharedTracks {
    pub fn new(tracks: Vec<QueueTrack>) -> Self {
        Self(Arc::new(tracks))
    }

    pub fn make_mut(&mut self) -> &mut Vec<QueueTrack> {
        Arc::make_mut(&mut self.0)
    }
}

impl Deref for SharedTracks {
    type Target = [QueueTrack];

    fn deref(&self) -> &Self::Target {
        self.0.as_slice()
    }
}

impl AsRef<[QueueTrack]> for SharedTracks {
    fn as_ref(&self) -> &[QueueTrack] {
        self.0.as_slice()
    }
}

impl From<Vec<QueueTrack>> for SharedTracks {
    fn from(tracks: Vec<QueueTrack>) -> Self {
        Self::new(tracks)
    }
}

impl IntoIterator for SharedTracks {
    type Item = QueueTrack;
    type IntoIter = std::vec::IntoIter<QueueTrack>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::try_unwrap(self.0)
            .unwrap_or_else(|arc| (*arc).clone())
            .into_iter()
    }
}

impl<'a> IntoIterator for &'a SharedTracks {
    type Item = &'a QueueTrack;
    type IntoIter = std::slice::Iter<'a, QueueTrack>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Serialize for SharedTracks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SharedTracks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<QueueTrack>::deserialize(deserializer).map(|v| Self(Arc::new(v)))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QueueTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration_text: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

impl QueueTrack {
    pub fn validated(&self) -> Result<Self, String> {
        let id = validate_safe_id(&self.id, "track")?.to_string();
        let title = sanitize_bounded_text(&self.title, MAX_TEXT_FIELD_LEN);
        if title.is_empty() {
            return Err("Track title cannot be empty".into());
        }
        let artist = sanitize_bounded_text(&self.artist, MAX_TEXT_FIELD_LEN);
        let album = self
            .album
            .as_deref()
            .map(|v| sanitize_bounded_text(v, MAX_TEXT_FIELD_LEN))
            .filter(|v| !v.is_empty());
        let duration_text = self
            .duration_text
            .as_deref()
            .map(|v| sanitize_bounded_text(v, MAX_DURATION_TEXT_LEN))
            .filter(|v| !v.is_empty());
        let thumbnail_url = sanitize_thumbnail_url(self.thumbnail_url.as_deref());
        Ok(Self {
            id,
            title,
            artist,
            album,
            duration_text,
            thumbnail_url,
        })
    }

    pub fn into_validated(mut self) -> Result<Self, String> {
        validate_safe_id(&self.id, "track")?;
        sanitize_bounded_text_in_place(&mut self.title, MAX_TEXT_FIELD_LEN);
        if self.title.is_empty() {
            return Err("Track title cannot be empty".into());
        }
        sanitize_bounded_text_in_place(&mut self.artist, MAX_TEXT_FIELD_LEN);
        if let Some(ref mut album) = self.album {
            sanitize_bounded_text_in_place(album, MAX_TEXT_FIELD_LEN);
            if album.is_empty() {
                self.album = None;
            }
        }
        if let Some(ref mut dur) = self.duration_text {
            sanitize_bounded_text_in_place(dur, MAX_DURATION_TEXT_LEN);
            if dur.is_empty() {
                self.duration_text = None;
            }
        }
        sanitize_thumbnail_url_in_place(&mut self.thumbnail_url);
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    One,
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct QueueState {
    pub tracks: SharedTracks,
    pub current_index: Option<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub shuffle_order: Vec<usize>,
    pub shuffle_seed: u64,
}

impl Default for QueueState {
    fn default() -> Self {
        Self {
            tracks: SharedTracks::default(),
            current_index: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            shuffle_order: Vec::new(),
            shuffle_seed: DEFAULT_SHUFFLE_SEED,
        }
    }
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn build_shuffle_order(len: usize, anchor: Option<usize>, seed: u64) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    let anchor = anchor.filter(|&idx| idx < len);
    let mut order = Vec::with_capacity(len);
    let start = if let Some(cur) = anchor {
        order.push(cur);
        order.extend((0..len).filter(|&i| i != cur));
        1
    } else {
        order.extend(0..len);
        0
    };
    let rest = &mut order[start..];
    let mut rng = if seed == 0 {
        DEFAULT_SHUFFLE_SEED
    } else {
        seed
    };
    for i in (1..rest.len()).rev() {
        let j = (splitmix64(&mut rng) as usize) % (i + 1);
        rest.swap(i, j);
    }
    order
}

fn is_valid_permutation(order: &[usize], len: usize) -> bool {
    if order.len() != len {
        return false;
    }
    if len <= 512 {
        let mut seen = [0u64; 8];
        for &idx in order {
            if idx >= len {
                return false;
            }
            let word = idx >> 6;
            let bit = 1u64 << (idx & 63);
            if (seen[word] & bit) != 0 {
                return false;
            }
            seen[word] |= bit;
        }
        return true;
    }
    let mut seen = vec![false; len];
    for &idx in order {
        if idx >= len || seen[idx] {
            return false;
        }
        seen[idx] = true;
    }
    true
}

impl QueueState {
    fn normalize(&mut self) {
        if self.tracks.len() > MAX_QUEUE_LEN {
            self.tracks.make_mut().truncate(MAX_QUEUE_LEN);
        }
        if self.tracks.is_empty() {
            self.current_index = None;
            self.shuffle_order.clear();
            return;
        }
        if let Some(idx) = self.current_index {
            if idx >= self.tracks.len() {
                self.current_index = Some(self.tracks.len() - 1);
            }
        }
        if self.shuffle {
            if !is_valid_permutation(&self.shuffle_order, self.tracks.len()) {
                self.shuffle_order =
                    build_shuffle_order(self.tracks.len(), self.current_index, self.shuffle_seed);
            }
        } else {
            self.shuffle_order.clear();
        }
    }
}

struct QueueRuntime {
    state: QueueState,
    shuffle_pos: Option<usize>,
}

struct QueueInner {
    path: PathBuf,
    state: Mutex<QueueRuntime>,
    dirty: AtomicBool,
    scheduled: AtomicBool,
    flush_lock: Mutex<()>,
}

impl QueueInner {
    fn flush_inner(&self, force: bool) -> Result<(), String> {
        let _flush_guard = self
            .flush_lock
            .lock()
            .map_err(|_| "Queue flush lock unavailable")?;
        let bytes = {
            let guard = self.state.lock().map_err(|_| "Queue state unavailable")?;
            let was_dirty = self.dirty.swap(false, Ordering::AcqRel);
            if !force && !was_dirty {
                return Ok(());
            }
            serde_json::to_vec(&guard.state)
                .map_err(|_| "Could not serialize queue state to JSON".to_string())?
        };
        if let Err(err) = atomic_write_bytes(&self.path, &bytes) {
            self.dirty.store(true, Ordering::Release);
            return Err(err);
        }
        Ok(())
    }
}

impl DeferredFlushable for QueueInner {
    fn flush_if_dirty(&self) {
        self.scheduled.store(false, Ordering::Release);
        let _ = self.flush_inner(false);
    }
}

pub struct QueueManager {
    inner: Arc<QueueInner>,
}

impl Drop for QueueManager {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl QueueManager {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("queue.json");
        let mut loaded = read_json_optional::<QueueState>(&path)
            .ok()
            .flatten()
            .unwrap_or_default();
        let validated: Vec<QueueTrack> = loaded
            .tracks
            .into_iter()
            .take(MAX_QUEUE_LEN)
            .filter_map(|t| t.into_validated().ok())
            .collect();
        loaded.tracks = SharedTracks::new(validated);
        loaded.normalize();
        Self {
            inner: Arc::new(QueueInner {
                path,
                state: Mutex::new(QueueRuntime {
                    state: loaded,
                    shuffle_pos: None,
                }),
                dirty: AtomicBool::new(false),
                scheduled: AtomicBool::new(false),
                flush_lock: Mutex::new(()),
            }),
        }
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

    pub fn state(&self) -> QueueState {
        self.inner
            .state
            .lock()
            .map(|g| g.state.clone())
            .unwrap_or_default()
    }

    pub fn current_track(&self) -> Option<QueueTrack> {
        let guard = self.inner.state.lock().ok()?;
        guard
            .state
            .current_index
            .and_then(|idx| guard.state.tracks.get(idx).cloned())
    }

    pub fn save(&self) -> Result<(), String> {
        self.inner.flush_inner(true)
    }

    pub fn load(&self) -> Result<QueueState, String> {
        let mut loaded = read_json_optional::<QueueState>(&self.inner.path)?.unwrap_or_default();
        let validated: Vec<QueueTrack> = loaded
            .tracks
            .into_iter()
            .take(MAX_QUEUE_LEN)
            .filter_map(|t| t.into_validated().ok())
            .collect();
        loaded.tracks = SharedTracks::new(validated);
        loaded.normalize();
        let mut guard = self
            .inner
            .state
            .lock()
            .map_err(|_| "Queue state unavailable")?;
        guard.state = loaded.clone();
        guard.shuffle_pos = None;
        self.inner.dirty.store(false, Ordering::Release);
        Ok(loaded)
    }

    pub fn set_queue(
        &self,
        tracks: Vec<QueueTrack>,
        start_index: Option<usize>,
    ) -> Result<QueueState, String> {
        if tracks.len() > MAX_QUEUE_LEN {
            return Err(format!("Queue cannot exceed {MAX_QUEUE_LEN} tracks"));
        }
        let validated: Vec<QueueTrack> = tracks
            .into_iter()
            .map(QueueTrack::into_validated)
            .collect::<Result<_, _>>()?;
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            let state = &mut guard.state;
            state.tracks = SharedTracks::new(validated);
            state.current_index = if state.tracks.is_empty() {
                None
            } else {
                Some(start_index.unwrap_or(0).min(state.tracks.len() - 1))
            };
            if state.shuffle {
                state.shuffle_order =
                    build_shuffle_order(state.tracks.len(), state.current_index, state.shuffle_seed);
                guard.shuffle_pos = state.current_index.map(|_| 0);
            } else {
                state.shuffle_order.clear();
                guard.shuffle_pos = None;
            }
            guard.state.clone()
        };
        self.mark_dirty();
        Ok(snapshot)
    }

    pub fn add_track(&self, track: QueueTrack, play_next: bool) -> Result<QueueState, String> {
        let track = track.into_validated()?;
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            let state = &mut guard.state;
            if state.tracks.len() >= MAX_QUEUE_LEN {
                return Err(format!("Queue cannot exceed {MAX_QUEUE_LEN} tracks"));
            }
            if play_next {
                let insert_idx = state
                    .current_index
                    .map(|c| (c + 1).min(state.tracks.len()))
                    .unwrap_or(0);
                state.tracks.make_mut().insert(insert_idx, track);
                if state.shuffle {
                    for slot in &mut state.shuffle_order {
                        if *slot >= insert_idx {
                            *slot += 1;
                        }
                    }
                    if let Some(cur) = state.current_index {
                        if let Some(pos) = state.shuffle_order.iter().position(|&x| x == cur) {
                            state.shuffle_order.insert(pos + 1, insert_idx);
                        } else {
                            state.shuffle_order.insert(0, insert_idx);
                        }
                    } else {
                        state.shuffle_order.insert(0, insert_idx);
                    }
                }
            } else {
                let new_idx = state.tracks.len();
                state.tracks.make_mut().push(track);
                if state.shuffle {
                    state.shuffle_order.push(new_idx);
                }
            }
            guard.shuffle_pos = None;
            guard.state.normalize();
            guard.state.clone()
        };
        self.mark_dirty();
        Ok(snapshot)
    }

    pub fn remove(&self, index: usize) -> Result<QueueState, String> {
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            let state = &mut guard.state;
            if index >= state.tracks.len() {
                return Err("Queue track index out of bounds".into());
            }
            state.tracks.make_mut().remove(index);
            state.current_index = match state.current_index {
                None => None,
                Some(_) if state.tracks.is_empty() => None,
                Some(cur) if index < cur => Some(cur - 1),
                Some(cur) if index == cur => Some(cur.min(state.tracks.len() - 1)),
                Some(cur) => Some(cur),
            };
            if state.shuffle {
                state.shuffle_order.retain(|&x| x != index);
                for slot in &mut state.shuffle_order {
                    if *slot > index {
                        *slot -= 1;
                    }
                }
            }
            guard.shuffle_pos = None;
            guard.state.normalize();
            guard.state.clone()
        };
        self.mark_dirty();
        Ok(snapshot)
    }

    pub fn move_track(&self, from: usize, to: usize) -> Result<QueueState, String> {
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            let state = &mut guard.state;
            let len = state.tracks.len();
            if from >= len || to >= len {
                return Err("Queue track index out of bounds".into());
            }
            if from != to {
                let tracks = state.tracks.make_mut();
                let item = tracks.remove(from);
                tracks.insert(to, item);
                state.current_index = state.current_index.map(|cur| {
                    if cur == from {
                        to
                    } else if from < cur && cur <= to {
                        cur - 1
                    } else if to <= cur && cur < from {
                        cur + 1
                    } else {
                        cur
                    }
                });
                if state.shuffle {
                    for slot in &mut state.shuffle_order {
                        if *slot == from {
                            *slot = to;
                        } else if from < *slot && *slot <= to {
                            *slot -= 1;
                        } else if to <= *slot && *slot < from {
                            *slot += 1;
                        }
                    }
                }
                guard.shuffle_pos = None;
            }
            guard.state.clone()
        };
        if from != to {
            self.mark_dirty();
        }
        Ok(snapshot)
    }

    pub fn clear(&self) -> Result<QueueState, String> {
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            guard.state.tracks = SharedTracks::default();
            guard.state.current_index = None;
            guard.state.shuffle_order.clear();
            guard.shuffle_pos = None;
            guard.state.clone()
        };
        self.mark_dirty();
        Ok(snapshot)
    }

    pub fn set_current_index(&self, index: usize) -> Result<QueueTrack, String> {
        let track = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            let track = guard
                .state
                .tracks
                .get(index)
                .cloned()
                .ok_or("Queue track index out of bounds")?;
            guard.state.current_index = Some(index);
            guard.shuffle_pos = None;
            if guard.state.shuffle && guard.state.shuffle_order.len() != guard.state.tracks.len() {
                guard.state.normalize();
            }
            track
        };
        self.mark_dirty();
        Ok(track)
    }

    pub fn set_modes(
        &self,
        shuffle: Option<bool>,
        repeat: Option<RepeatMode>,
    ) -> Result<QueueState, String> {
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            let mut rebuilt_shuffle = false;
            if let Some(r) = repeat {
                guard.state.repeat = r;
            }
            if let Some(s) = shuffle {
                if s != guard.state.shuffle {
                    guard.state.shuffle = s;
                    if s {
                        guard.state.shuffle_order = build_shuffle_order(
                            guard.state.tracks.len(),
                            guard.state.current_index,
                            guard.state.shuffle_seed,
                        );
                        guard.shuffle_pos = guard.state.current_index.map(|_| 0);
                        rebuilt_shuffle = true;
                    } else {
                        guard.state.shuffle_order.clear();
                        guard.shuffle_pos = None;
                    }
                }
            }
            if !rebuilt_shuffle
                && ((guard.state.shuffle
                    && guard.state.shuffle_order.len() != guard.state.tracks.len())
                    || guard
                        .state
                        .current_index
                        .is_some_and(|i| i >= guard.state.tracks.len()))
            {
                guard.state.normalize();
                guard.shuffle_pos = None;
            }
            guard.state.clone()
        };
        self.mark_dirty();
        Ok(snapshot)
    }

    pub fn set_shuffle_seed(&self, seed: u64) -> Result<QueueState, String> {
        let snapshot = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            guard.state.shuffle_seed = if seed == 0 {
                DEFAULT_SHUFFLE_SEED
            } else {
                seed
            };
            if guard.state.shuffle {
                guard.state.shuffle_order = build_shuffle_order(
                    guard.state.tracks.len(),
                    guard.state.current_index,
                    guard.state.shuffle_seed,
                );
                guard.shuffle_pos = guard.state.current_index.map(|_| 0);
            } else {
                guard.shuffle_pos = None;
            }
            guard.state.clone()
        };
        self.mark_dirty();
        Ok(snapshot)
    }

    pub fn peek_next_track(&self) -> Option<QueueTrack> {
        let guard = self.inner.state.lock().ok()?;
        let state = &guard.state;
        if state.tracks.is_empty() {
            return None;
        }
        if state.repeat == RepeatMode::One {
            let idx = state.current_index.unwrap_or(0);
            return state.tracks.get(idx).cloned();
        }
        let next_idx = if state.shuffle && state.shuffle_order.len() == state.tracks.len() {
            match state.current_index {
                None => state.shuffle_order.first().copied(),
                Some(cur) => {
                    let pos = match guard.shuffle_pos {
                        Some(p) if state.shuffle_order.get(p) == Some(&cur) => p,
                        _ => state
                            .shuffle_order
                            .iter()
                            .position(|&x| x == cur)
                            .unwrap_or(0),
                    };
                    if pos + 1 < state.shuffle_order.len() {
                        Some(state.shuffle_order[pos + 1])
                    } else if state.repeat == RepeatMode::All {
                        state.shuffle_order.first().copied()
                    } else {
                        None
                    }
                }
            }
        } else {
            match state.current_index {
                None => Some(0),
                Some(cur) if cur + 1 < state.tracks.len() => Some(cur + 1),
                Some(_) if state.repeat == RepeatMode::All => Some(0),
                Some(_) => None,
            }
        };
        next_idx.and_then(|idx| state.tracks.get(idx).cloned())
    }

    pub fn next_track(&self) -> Result<Option<QueueTrack>, String> {
        let result = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            if guard.state.tracks.is_empty() {
                return Ok(None);
            }
            if (guard.state.shuffle && guard.state.shuffle_order.len() != guard.state.tracks.len())
                || guard
                    .state
                    .current_index
                    .is_some_and(|i| i >= guard.state.tracks.len())
            {
                guard.state.normalize();
                guard.shuffle_pos = None;
            }
            if guard.state.repeat == RepeatMode::One {
                let idx = guard.state.current_index.unwrap_or(0);
                guard.state.current_index = Some(idx);
                guard.state.tracks.get(idx).cloned()
            } else if guard.state.shuffle {
                let (next_idx, next_pos) = match guard.state.current_index {
                    None => (guard.state.shuffle_order.first().copied(), Some(0)),
                    Some(cur) => {
                        let pos = match guard.shuffle_pos {
                            Some(p) if guard.state.shuffle_order.get(p) == Some(&cur) => p,
                            _ => guard
                                .state
                                .shuffle_order
                                .iter()
                                .position(|&x| x == cur)
                                .unwrap_or(0),
                        };
                        if pos + 1 < guard.state.shuffle_order.len() {
                            let np = pos + 1;
                            (Some(guard.state.shuffle_order[np]), Some(np))
                        } else if guard.state.repeat == RepeatMode::All {
                            (guard.state.shuffle_order.first().copied(), Some(0))
                        } else {
                            (None, None)
                        }
                    }
                };
                if let Some(idx) = next_idx {
                    guard.state.current_index = Some(idx);
                    guard.shuffle_pos = next_pos;
                    guard.state.tracks.get(idx).cloned()
                } else {
                    return Ok(None);
                }
            } else {
                let next_idx = match guard.state.current_index {
                    None => Some(0),
                    Some(cur) if cur + 1 < guard.state.tracks.len() => Some(cur + 1),
                    Some(_) if guard.state.repeat == RepeatMode::All => Some(0),
                    Some(_) => None,
                };
                if let Some(idx) = next_idx {
                    guard.state.current_index = Some(idx);
                    guard.state.tracks.get(idx).cloned()
                } else {
                    return Ok(None);
                }
            }
        };
        self.mark_dirty();
        Ok(result)
    }

    pub fn prev_track(&self) -> Result<Option<QueueTrack>, String> {
        let result = {
            let mut guard = self
                .inner
                .state
                .lock()
                .map_err(|_| "Queue state unavailable")?;
            if guard.state.tracks.is_empty() {
                return Ok(None);
            }
            if (guard.state.shuffle && guard.state.shuffle_order.len() != guard.state.tracks.len())
                || guard
                    .state
                    .current_index
                    .is_some_and(|i| i >= guard.state.tracks.len())
            {
                guard.state.normalize();
                guard.shuffle_pos = None;
            }
            if guard.state.repeat == RepeatMode::One {
                let idx = guard.state.current_index.unwrap_or(0);
                guard.state.current_index = Some(idx);
                guard.state.tracks.get(idx).cloned()
            } else if guard.state.shuffle {
                let (prev_idx, prev_pos) = match guard.state.current_index {
                    None => {
                        let last = guard.state.shuffle_order.len().checked_sub(1);
                        (guard.state.shuffle_order.last().copied(), last)
                    }
                    Some(cur) => {
                        let pos = match guard.shuffle_pos {
                            Some(p) if guard.state.shuffle_order.get(p) == Some(&cur) => p,
                            _ => guard
                                .state
                                .shuffle_order
                                .iter()
                                .position(|&x| x == cur)
                                .unwrap_or(0),
                        };
                        if pos > 0 {
                            let np = pos - 1;
                            (Some(guard.state.shuffle_order[np]), Some(np))
                        } else if guard.state.repeat == RepeatMode::All {
                            let last = guard.state.shuffle_order.len().checked_sub(1);
                            (guard.state.shuffle_order.last().copied(), last)
                        } else {
                            (None, None)
                        }
                    }
                };
                if let Some(idx) = prev_idx {
                    guard.state.current_index = Some(idx);
                    guard.shuffle_pos = prev_pos;
                    guard.state.tracks.get(idx).cloned()
                } else {
                    return Ok(None);
                }
            } else {
                let prev_idx = match guard.state.current_index {
                    None => Some(guard.state.tracks.len() - 1),
                    Some(cur) if cur > 0 => Some(cur - 1),
                    Some(_) if guard.state.repeat == RepeatMode::All => {
                        Some(guard.state.tracks.len() - 1)
                    }
                    Some(_) => None,
                };
                if let Some(idx) = prev_idx {
                    guard.state.current_index = Some(idx);
                    guard.state.tracks.get(idx).cloned()
                } else {
                    return Ok(None);
                }
            }
        };
        self.mark_dirty();
        Ok(result)
    }
}
