//! Local user playlists with bounded names, bounded track counts, and atomic persistence.
use crate::{
    queue::{QueueTrack, SharedTracks},
    storage::{
        atomic_write_bytes, generate_local_id, now_unix_secs, read_json_optional,
        sanitize_bounded_text, sanitize_bounded_text_in_place, schedule_deferred_flush,
        validate_safe_id, DeferredFlushable,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};

pub const MAX_PLAYLISTS: usize = 100;
pub const MAX_PLAYLIST_NAME_LEN: usize = 100;
pub const MAX_TRACKS_PER_PLAYLIST: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalPlaylist {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub tracks: SharedTracks,
}

fn validate_playlist_name(name: &str) -> Result<String, String> {
    let clean = sanitize_bounded_text(name, MAX_PLAYLIST_NAME_LEN);
    if clean.is_empty() {
        return Err("Playlist name cannot be empty".into());
    }
    Ok(clean)
}

pub fn validate_playlist(playlist: &LocalPlaylist) -> Result<LocalPlaylist, String> {
    let id = validate_safe_id(&playlist.id, "playlist")?.to_string();
    let name = validate_playlist_name(&playlist.name)?;
    if playlist.tracks.len() > MAX_TRACKS_PER_PLAYLIST {
        return Err(format!(
            "Playlist cannot exceed {MAX_TRACKS_PER_PLAYLIST} tracks"
        ));
    }
    let tracks = playlist
        .tracks
        .iter()
        .map(QueueTrack::validated)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(LocalPlaylist {
        id,
        name,
        created_at: playlist.created_at,
        updated_at: playlist.updated_at,
        tracks: SharedTracks::new(tracks),
    })
}

pub fn validate_playlist_owned(mut playlist: LocalPlaylist) -> Result<LocalPlaylist, String> {
    validate_safe_id(&playlist.id, "playlist")?;
    sanitize_bounded_text_in_place(&mut playlist.name, MAX_PLAYLIST_NAME_LEN);
    if playlist.name.is_empty() {
        return Err("Playlist name cannot be empty".into());
    }
    if playlist.tracks.len() > MAX_TRACKS_PER_PLAYLIST {
        return Err(format!(
            "Playlist cannot exceed {MAX_TRACKS_PER_PLAYLIST} tracks"
        ));
    }
    let tracks = playlist
        .tracks
        .into_iter()
        .map(QueueTrack::into_validated)
        .collect::<Result<Vec<_>, _>>()?;
    playlist.tracks = SharedTracks::new(tracks);
    Ok(playlist)
}

struct PlaylistInner {
    path: PathBuf,
    playlists: Mutex<Vec<LocalPlaylist>>,
    dirty: AtomicBool,
    scheduled: AtomicBool,
    flush_lock: Mutex<()>,
}

impl PlaylistInner {
    fn flush_inner(&self, force: bool) -> Result<(), String> {
        let _flush_guard = self
            .flush_lock
            .lock()
            .map_err(|_| "Playlist flush lock unavailable")?;
        let bytes = {
            let guard = self
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            let was_dirty = self.dirty.swap(false, Ordering::AcqRel);
            if !force && !was_dirty {
                return Ok(());
            }
            serde_json::to_vec(&*guard)
                .map_err(|_| "Could not serialize playlists to JSON".to_string())?
        };
        if let Err(err) = atomic_write_bytes(&self.path, &bytes) {
            self.dirty.store(true, Ordering::Release);
            return Err(err);
        }
        Ok(())
    }
}

impl DeferredFlushable for PlaylistInner {
    fn flush_if_dirty(&self) {
        self.scheduled.store(false, Ordering::Release);
        let _ = self.flush_inner(false);
    }
}

pub struct PlaylistManager {
    inner: Arc<PlaylistInner>,
}

impl Drop for PlaylistManager {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl PlaylistManager {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("playlists.json");
        let loaded = read_json_optional::<Vec<LocalPlaylist>>(&path)
            .ok()
            .flatten()
            .unwrap_or_default()
            .into_iter()
            .take(MAX_PLAYLISTS)
            .filter_map(|p| validate_playlist_owned(p).ok())
            .collect();
        Self {
            inner: Arc::new(PlaylistInner {
                path,
                playlists: Mutex::new(loaded),
                dirty: AtomicBool::new(false),
                scheduled: AtomicBool::new(false),
                flush_lock: Mutex::new(()),
            }),
        }
    }

    pub(crate) fn with_ref<R>(&self, f: impl FnOnce(&[LocalPlaylist]) -> R) -> R {
        let guard = self.inner.playlists.lock().unwrap_or_else(|e| e.into_inner());
        f(guard.as_slice())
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

    pub fn list(&self) -> Vec<LocalPlaylist> {
        self.inner
            .playlists
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<LocalPlaylist> {
        self.inner
            .playlists
            .lock()
            .ok()?
            .iter()
            .find(|p| p.id == id)
            .cloned()
    }

    pub fn create(&self, name: &str) -> Result<LocalPlaylist, String> {
        let name = validate_playlist_name(name)?;
        let now = now_unix_secs();
        let playlist = LocalPlaylist {
            id: generate_local_id("pl"),
            name,
            created_at: now,
            updated_at: now,
            tracks: SharedTracks::default(),
        };
        {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            if guard.len() >= MAX_PLAYLISTS {
                return Err(format!("Cannot exceed {MAX_PLAYLISTS} local playlists"));
            }
            guard.push(playlist.clone());
        }
        self.mark_dirty();
        Ok(playlist)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<LocalPlaylist, String> {
        validate_safe_id(id, "playlist")?;
        let name = validate_playlist_name(name)?;
        let updated = {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            let playlist = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("Playlist not found")?;
            playlist.name = name;
            playlist.updated_at = now_unix_secs();
            playlist.clone()
        };
        self.mark_dirty();
        Ok(updated)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        validate_safe_id(id, "playlist")?;
        {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            let before = guard.len();
            guard.retain(|p| p.id != id);
            if guard.len() == before {
                return Err("Playlist not found".into());
            }
        }
        self.mark_dirty();
        Ok(())
    }

    pub fn add_track(&self, id: &str, track: QueueTrack) -> Result<LocalPlaylist, String> {
        validate_safe_id(id, "playlist")?;
        let track = track.into_validated()?;
        let updated = {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            let playlist = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("Playlist not found")?;
            if playlist.tracks.len() >= MAX_TRACKS_PER_PLAYLIST {
                return Err(format!(
                    "Playlist cannot exceed {MAX_TRACKS_PER_PLAYLIST} tracks"
                ));
            }
            playlist.tracks.make_mut().push(track);
            playlist.updated_at = now_unix_secs();
            playlist.clone()
        };
        self.mark_dirty();
        Ok(updated)
    }

    pub fn remove_track(&self, id: &str, index: usize) -> Result<LocalPlaylist, String> {
        validate_safe_id(id, "playlist")?;
        let updated = {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            let playlist = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("Playlist not found")?;
            if index >= playlist.tracks.len() {
                return Err("Playlist track index out of bounds".into());
            }
            playlist.tracks.make_mut().remove(index);
            playlist.updated_at = now_unix_secs();
            playlist.clone()
        };
        self.mark_dirty();
        Ok(updated)
    }

    pub fn move_track(&self, id: &str, from: usize, to: usize) -> Result<LocalPlaylist, String> {
        validate_safe_id(id, "playlist")?;
        let updated = {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            let playlist = guard
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("Playlist not found")?;
            let len = playlist.tracks.len();
            if from >= len || to >= len {
                return Err("Playlist track index out of bounds".into());
            }
            if from != to {
                let tracks = playlist.tracks.make_mut();
                let item = tracks.remove(from);
                tracks.insert(to, item);
                playlist.updated_at = now_unix_secs();
            }
            playlist.clone()
        };
        if from != to {
            self.mark_dirty();
        }
        Ok(updated)
    }

    pub fn replace_all(&self, playlists: Vec<LocalPlaylist>) -> Result<(), String> {
        if playlists.len() > MAX_PLAYLISTS {
            return Err(format!("Cannot exceed {MAX_PLAYLISTS} local playlists"));
        }
        let validated = playlists
            .into_iter()
            .map(validate_playlist_owned)
            .collect::<Result<Vec<_>, _>>()?;
        {
            let mut guard = self
                .inner
                .playlists
                .lock()
                .map_err(|_| "Playlist state unavailable")?;
            *guard = validated;
        }
        self.mark_dirty();
        Ok(())
    }
}
