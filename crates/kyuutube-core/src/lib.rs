//! Desktop domain core for kYuutube: persistent queue, local playlists, listening history,
//! sleep timer, offline download quota management, settings, and credential-free backups.
pub mod cache;
pub mod downloads;
pub mod history;
pub mod playlists;
pub mod queue;
pub mod settings;
pub mod sleep_timer;
pub mod storage;

pub use cache::{
    cache_hash_hex, CacheStats, CachedArtworkRecord, CachedAudioEntry, MediaCache,
    ARTWORK_RESOLUTION_TTL_SECS, MAX_ARTWORK_BLOB_BYTES, MAX_ARTWORK_CACHE_BYTES,
    MAX_AUDIO_CACHE_BYTES, MAX_AUDIO_CACHE_FILES,
};

pub use downloads::{
    safe_audio_extension, safe_track_id, DownloadManager, DownloadedTrack, DownloadsOverview,
    DEFAULT_QUOTA_MB, MAX_QUOTA_MB, MIN_QUOTA_MB,
};
pub use history::{
    ArtistStat, HistoryEntry, HistoryManager, ListeningStats, TrackStat, MAX_HISTORY_ENTRIES,
};
pub use playlists::{
    LocalPlaylist, PlaylistManager, MAX_PLAYLISTS, MAX_PLAYLIST_NAME_LEN, MAX_TRACKS_PER_PLAYLIST,
};
pub use queue::{
    build_shuffle_order, QueueManager, QueueState, QueueTrack, RepeatMode, SharedTracks,
    MAX_QUEUE_LEN,
};
pub use settings::{
    export_backup, export_backup_bundle, import_backup, AppSettings, BackupBundle,
    PinnedCollection, SettingsManager, BACKUP_SCHEMA_VERSION, MAX_PINNED_QUICK_ACCESS,
    VALID_BACKGROUND_STYLES, VALID_BLUR_INTENSITIES, VALID_CONTRASTS, VALID_CORNER_ROUNDNESS,
    VALID_FONT_SCALES, VALID_FULLSCREEN_ART_STYLES, VALID_GLASS_TRANSLUCENCIES, VALID_LYRICS_ALIGNS, VALID_LYRICS_FONT_SIZES,
    VALID_MOTION_MODES, VALID_PALETTES, VALID_PINNED_KINDS, VALID_PLAYER_BAR_STYLES,
    VALID_SCRUBBER_STYLES, VALID_SIDEBAR_MODES, VALID_SIDEBAR_POSITIONS, VALID_SIDEBAR_STYLES,
    VALID_STARTUP_VIEWS, VALID_THEMES, VALID_UI_DENSITIES,
};
pub use sleep_timer::{SleepTimer, SleepTimerStatus, MAX_SLEEP_MINUTES};
pub use storage::default_data_dir;

use std::path::PathBuf;

/// Unified thread-safe handle to all desktop core domain stores.
pub struct CoreState {
    pub data_dir: PathBuf,
    pub settings: SettingsManager,
    pub queue: QueueManager,
    pub playlists: PlaylistManager,
    pub history: HistoryManager,
    pub sleep_timer: SleepTimer,
    pub downloads: DownloadManager,
    pub cache: MediaCache,
}

impl CoreState {
    pub fn open_default() -> Self {
        Self::open(default_data_dir())
    }

    pub fn open(data_dir: PathBuf) -> Self {
        storage::ensure_deferred_flush_worker();
        let settings = SettingsManager::new(&data_dir);
        let current_settings = settings.get();
        let queue = QueueManager::new(&data_dir);
        if !current_settings.resume_queue {
            let _ = queue.clear();
        }
        let playlists = PlaylistManager::new(&data_dir);
        let history = HistoryManager::new(&data_dir);
        let sleep_timer = SleepTimer::new();
        let downloads = DownloadManager::new(&data_dir, Some(current_settings.download_quota_mb));
        let cache = MediaCache::new(&data_dir);
        Self {
            data_dir,
            settings,
            queue,
            playlists,
            history,
            sleep_timer,
            downloads,
            cache,
        }
    }

    pub fn flush(&self) -> Result<(), String> {
        self.settings.flush()?;
        self.queue.flush()?;
        self.playlists.flush()?;
        self.history.flush()?;
        self.downloads.flush()?;
        self.cache.flush()?;
        Ok(())
    }

    pub fn export_backup(&self) -> Result<String, String> {
        export_backup(&self.settings, &self.playlists, &self.history)
    }

    pub fn import_backup(&self, json: &str) -> Result<BackupBundle, String> {
        let bundle = import_backup(json, &self.settings, &self.playlists, &self.history)?;
        let _ = self.downloads.set_quota_mb(bundle.settings.download_quota_mb);
        Ok(bundle)
    }
}

impl Drop for CoreState {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyuutube_audio_spike::AudioFxConfig;
    use sha2::{Digest, Sha256};
    use std::{
        fs,
        sync::atomic::{AtomicU64, Ordering},
        thread,
        time::Duration,
    };

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kyuutube-core-test-{}-{}-{seq}",
            label,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_track(id: &str, title: &str, artist: &str) -> QueueTrack {
        QueueTrack {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: Some("Test Album".into()),
            duration_text: Some("3:30".into()),
            thumbnail_url: Some("https://lh3.googleusercontent.com/test-thumb".into()),
        }
    }

    #[test]
    fn queue_operations_shuffle_repeat_and_resume_persistence() {
        let dir = temp_dir("queue");
        let qm = QueueManager::new(&dir);
        let tracks = vec![
            sample_track("track_00001", "Song One", "Artist A"),
            sample_track("track_00002", "Song Two", "Artist B"),
            sample_track("track_00003", "Song Three", "Artist C"),
            sample_track("track_00004", "Song Four", "Artist D"),
        ];

        let state = qm.set_queue(tracks.clone(), Some(0)).unwrap();
        assert_eq!(state.tracks.len(), 4);
        assert_eq!(state.current_index, Some(0));

        // Linear navigation + Repeat Off stops at end
        assert_eq!(qm.next_track().unwrap().unwrap().id, "track_00002");
        assert_eq!(qm.next_track().unwrap().unwrap().id, "track_00003");
        assert_eq!(qm.next_track().unwrap().unwrap().id, "track_00004");
        assert!(qm.next_track().unwrap().is_none());

        // Repeat All wraps around
        qm.set_modes(None, Some(RepeatMode::All)).unwrap();
        assert_eq!(qm.next_track().unwrap().unwrap().id, "track_00001");
        assert_eq!(qm.prev_track().unwrap().unwrap().id, "track_00004");

        // Repeat One stays on current track
        qm.set_modes(None, Some(RepeatMode::One)).unwrap();
        assert_eq!(qm.next_track().unwrap().unwrap().id, "track_00004");
        assert_eq!(qm.prev_track().unwrap().unwrap().id, "track_00004");

        // Deterministic shuffle order
        qm.set_modes(None, Some(RepeatMode::Off)).unwrap();
        qm.set_current_index(0).unwrap();
        qm.set_shuffle_seed(42).unwrap();
        let shuffled = qm.set_modes(Some(true), None).unwrap();
        let expected_order = build_shuffle_order(4, Some(0), 42);
        assert_eq!(shuffled.shuffle_order, expected_order);
        assert_eq!(shuffled.shuffle_order[0], 0);

        // Play-next inserts right after current track even in shuffle mode
        qm.add_track(sample_track("track_00005", "Urgent Next", "Artist E"), true)
            .unwrap();
        let next = qm.next_track().unwrap().unwrap();
        assert_eq!(next.id, "track_00005");

        // Move and remove adjust indices cleanly
        qm.move_track(1, 3).unwrap();
        assert_eq!(qm.current_track().unwrap().id, "track_00005");
        qm.remove(3).unwrap();

        // Flush and reload from disk resumes persisted queue state
        qm.flush().unwrap();
        let reloaded = QueueManager::new(&dir);
        assert_eq!(reloaded.state().tracks.len(), 4);
        assert!(reloaded.state().shuffle);

        // Untrusted thumbnail URLs are stripped
        let mut untrusted = sample_track("track_00009", "Safe Track", "Artist Z");
        untrusted.thumbnail_url = Some("https://evil.example/pixel.png".into());
        let after = reloaded.add_track(untrusted, false).unwrap();
        assert_eq!(after.tracks.last().unwrap().thumbnail_url, None);

        // Path-traversal track IDs rejected
        assert!(reloaded
            .add_track(sample_track("../bad", "Bad", "X"), false)
            .is_err());

        reloaded.clear().unwrap();
        assert!(reloaded.state().tracks.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_playlists_crud_bounds_and_persistence() {
        let dir = temp_dir("playlists");
        let pm = PlaylistManager::new(&dir);

        assert!(pm.create("   ").is_err());
        let pl = pm.create("Chill Coding").unwrap();
        assert_eq!(pl.name, "Chill Coding");

        let renamed = pm.rename(&pl.id, "Deep Focus").unwrap();
        assert_eq!(renamed.name, "Deep Focus");

        pm.add_track(&pl.id, sample_track("t1", "Alpha", "A"))
            .unwrap();
        pm.add_track(&pl.id, sample_track("t2", "Beta", "B"))
            .unwrap();
        let moved = pm.move_track(&pl.id, 0, 1).unwrap();
        assert_eq!(moved.tracks[0].id, "t2");
        assert_eq!(moved.tracks[1].id, "t1");

        let removed = pm.remove_track(&pl.id, 0).unwrap();
        assert_eq!(removed.tracks.len(), 1);
        assert_eq!(removed.tracks[0].id, "t1");

        // Flush and reload from disk
        pm.flush().unwrap();
        let reloaded = PlaylistManager::new(&dir);
        let list = reloaded.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Deep Focus");
        assert_eq!(list[0].tracks.len(), 1);

        reloaded.delete(&pl.id).unwrap();
        assert!(reloaded.list().is_empty());
        assert!(reloaded.delete(&pl.id).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_ring_buffer_stats_and_clear() {
        let dir = temp_dir("history");
        let hm = HistoryManager::new(&dir);

        let t1 = sample_track("song_1", "First", "Artist Alpha");
        let t2 = sample_track("song_2", "Second", "Artist Beta");
        hm.record_play(t1.clone(), 200).unwrap();
        hm.record_play(t2.clone(), 180).unwrap();
        hm.record_play(t1.clone(), 210).unwrap();

        let stats = hm.stats(Some(10));
        assert_eq!(stats.total_plays, 3);
        assert_eq!(stats.total_seconds, 590);
        assert_eq!(stats.recent[0].track.id, "song_1");
        assert_eq!(stats.top_tracks[0].track.id, "song_1");
        assert_eq!(stats.top_tracks[0].play_count, 2);
        assert_eq!(stats.top_artists[0].artist, "Artist Alpha");

        // Ring buffer caps at MAX_HISTORY_ENTRIES
        for i in 0..(MAX_HISTORY_ENTRIES + 15) {
            hm.record_play(
                sample_track(&format!("track_{i}"), "Title", "Artist"),
                10,
            )
            .unwrap();
        }
        assert_eq!(hm.entries().len(), MAX_HISTORY_ENTRIES);

        // Flush and reload persists
        hm.flush().unwrap();
        let reloaded = HistoryManager::new(&dir);
        assert_eq!(reloaded.entries().len(), MAX_HISTORY_ENTRIES);

        reloaded.clear().unwrap();
        assert_eq!(reloaded.stats(None).total_plays, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sleep_timer_counts_down_and_expires_once() {
        let timer = SleepTimer::new();
        assert!(!timer.status().active);
        assert!(!timer.poll_expired());
        assert!(timer.set_minutes(MAX_SLEEP_MINUTES + 1).is_err());

        let status = timer.set_minutes(15).unwrap();
        assert!(status.active);
        assert!(status.remaining_seconds >= 899);

        let cancelled = timer.set_minutes(0).unwrap();
        assert!(!cancelled.active);
        assert_eq!(cancelled.remaining_seconds, 0);
        assert!(!timer.poll_expired());

        timer.set_duration(Duration::from_millis(40));
        assert!(timer.status().active);
        thread::sleep(Duration::from_millis(70));
        assert!(!timer.status().active);
        assert!(timer.poll_expired(), "must trigger once on expiry");
        assert!(!timer.poll_expired(), "must not trigger a second time");
    }

    #[test]
    fn downloads_quota_path_safety_and_orphan_reconciliation() {
        let dir = temp_dir("downloads");
        let dm = DownloadManager::new(&dir, Some(64));

        // Path traversal rejected
        assert!(dm.target_path_for("../escape", "m4a").is_err());
        assert!(dm.target_path_for("a/b", "m4a").is_err());
        assert!(dm.target_path_for("ok_id", "exe").is_err());

        let track = sample_track("dl_track_01", "Offline Track", "Offline Artist");
        let target = dm.target_path_for(&track.id, "m4a").unwrap();
        let data = vec![0x42_u8; 4096];
        fs::write(&target, &data).unwrap();
        let sha = format!("{:x}", Sha256::digest(&data));

        let registered = dm
            .register_download(
                track.clone(),
                format!("{}.m4a", track.id),
                data.len() as u64,
                sha,
            )
            .unwrap();
        assert_eq!(registered.bytes, 4096);
        assert_eq!(dm.local_path_for(&track.id), Some(target.clone()));
        assert!(dm.verify_integrity(&track.id).unwrap());
        fs::write(&target, b"damaged").unwrap();
        assert!(!dm.verify_integrity(&track.id).unwrap());
        fs::write(&target, &data).unwrap();
        assert!(dm.verify_integrity(&track.id).unwrap());

        let overview = dm.overview();
        assert_eq!(overview.items.len(), 1);
        assert_eq!(overview.used_bytes, 4096);
        assert_eq!(overview.quota_bytes, 64 * 1024 * 1024);

        // Create an orphaned file + partial file and verify startup reconciliation deletes them
        let orphan = dm.cache_dir().join("orphan_unknown.m4a");
        let partial = dm.cache_dir().join(".partial.part.1");
        fs::write(&orphan, b"stray bytes").unwrap();
        fs::write(&partial, b"incomplete").unwrap();

        let reconciled = DownloadManager::new(&dir, Some(64));
        assert!(reconciled.local_path_for(&track.id).is_some());
        assert!(!orphan.exists(), "orphan file must be removed on startup");
        assert!(!partial.exists(), "partial file must be removed on startup");

        // Quota bounds
        assert!(reconciled.set_quota_mb(10).is_err());
        let updated = reconciled.set_quota_mb(256).unwrap();
        assert_eq!(updated.quota_bytes, 256 * 1024 * 1024);

        // Remove & clear_all
        let after_remove = reconciled.remove(&track.id).unwrap();
        assert!(after_remove.items.is_empty());
        assert!(!target.exists());

        let after_clear = reconciled.clear_all().unwrap();
        assert_eq!(after_clear.used_bytes, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_validation_and_credential_free_backup_roundtrip() {
        let dir1 = temp_dir("backup-src");
        let dir2 = temp_dir("backup-dst");
        let src = CoreState::open(dir1.clone());

        let mut custom = AppSettings {
            theme: "black".into(),
            contrast: "high".into(),
            palette: "ocean".into(),
            audio_fx: AudioFxConfig {
                eq_enabled: true,
                eq_preset: "bass_boost".into(),
                eq_bands: AudioFxConfig::preset_bands("bass_boost").unwrap(),
                tempo: 1.15,
                pitch: 0.95,
                normalize: true,
                skip_silence: true,
                gapless: true,
                quality: "normal".into(),
            },
            download_quota_mb: 1024,
            resume_queue: true,
            ..AppSettings::default()
        };
        src.settings.update(custom.clone()).unwrap();

        // Invalid settings rejected
        custom.theme = "neon".into();
        assert!(src.settings.update(custom.clone()).is_err());
        custom.theme = "black".into();
        custom.palette = "rainbow".into();
        assert!(src.settings.update(custom).is_err());

        let pl = src.playlists.create("Favorites").unwrap();
        src.playlists
            .add_track(&pl.id, sample_track("bk_01", "Backup Song", "Artist"))
            .unwrap();
        src.history
            .record_play(sample_track("bk_01", "Backup Song", "Artist"), 240)
            .unwrap();

        let exported = src.export_backup().unwrap();
        assert!(!exported.contains("cookie"));
        assert!(!exported.contains("token"));

        // Reject backup containing unexpected credential fields
        let poisoned = exported.replacen('{', "{\"cookies\":\"secret\",", 1);
        let dst = CoreState::open(dir2.clone());
        assert!(dst.import_backup(&poisoned).is_err());

        // Valid import restores settings, playlists, history, and download quota
        let imported = dst.import_backup(&exported).unwrap();
        assert_eq!(imported.settings.theme, "black");
        assert_eq!(imported.settings.contrast, "high");
        assert_eq!(imported.settings.palette, "ocean");
        assert_eq!(dst.playlists.list().len(), 1);
        assert_eq!(dst.history.stats(None).total_plays, 1);
        assert_eq!(dst.downloads.overview().quota_bytes, 1024 * 1024 * 1024);

        let _ = fs::remove_dir_all(&dir1);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn settings_backward_compatible_deserialization_validation_and_sanitization() {
        // Legacy settings.json containing only the original 6 fields must deserialize cleanly
        // with all 17 new customization fields populated from defaults.
        let legacy_json = r#"{
            "theme": "light",
            "contrast": "medium",
            "palette": "forest",
            "audio_fx": {
                "eq_enabled": false,
                "eq_preset": "flat",
                "eq_bands": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                "tempo": 1.0,
                "pitch": 1.0,
                "normalize": false,
                "skip_silence": false,
                "gapless": true,
                "quality": "high"
            },
            "download_quota_mb": 512,
            "resume_queue": false
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
        parsed.validate().unwrap();
        assert_eq!(parsed.theme, "light");
        assert_eq!(parsed.contrast, "medium");
        assert_eq!(parsed.palette, "forest");
        assert_eq!(parsed.download_quota_mb, 512);
        assert!(!parsed.resume_queue);
        assert_eq!(parsed.accent_hue, None);
        assert_eq!(parsed.blur_intensity, "balanced");
        assert_eq!(parsed.background_style, "ambient");
        assert_eq!(parsed.glass_translucency, "balanced");
        assert_eq!(parsed.sidebar_mode, "auto-hide");
        assert_eq!(parsed.sidebar_position, "left");
        assert_eq!(parsed.sidebar_style, "unified");
        assert!(!parsed.quick_access_enabled);
        assert!(parsed.pinned_quick_access.is_empty());
        assert_eq!(parsed.ui_density, "comfortable");
        assert_eq!(parsed.corner_roundness, "balanced");
        assert_eq!(parsed.player_bar_style, "docked");
        assert_eq!(parsed.font_scale, 100);
        assert_eq!(parsed.startup_view, "home");
        assert_eq!(parsed.lyrics_font_size, "medium");
        assert_eq!(parsed.lyrics_align, "left");
        assert!(parsed.lyrics_blur_inactive);
        assert!(parsed.lyrics_show_backdrop);
        assert_eq!(parsed.motion_mode, "system");
        assert_eq!(parsed.default_volume, 70);
        assert!(parsed.autoplay_related);
        assert_eq!(parsed.scrubber_style, "squiggly");

        // Full customization roundtrip via SettingsManager & BackupBundle
        let dir1 = temp_dir("custom-src");
        let dir2 = temp_dir("custom-dst");
        let src = CoreState::open(dir1.clone());
        let custom = AppSettings {
            theme: "dark".into(),
            contrast: "standard".into(),
            palette: "rose".into(),
            accent_hue: Some(215),
            blur_intensity: "deep".into(),
            background_style: "album-art".into(),
            glass_translucency: "subtle".into(),
            sidebar_mode: "pinned".into(),
            ui_density: "compact".into(),
            corner_roundness: "expressive".into(),
            player_bar_style: "floating".into(),
            font_scale: 110,
            startup_view: "library".into(),
            lyrics_font_size: "xlarge".into(),
            lyrics_align: "center".into(),
            lyrics_blur_inactive: false,
            lyrics_show_backdrop: false,
            motion_mode: "reduced".into(),
            default_volume: 45,
            autoplay_related: false,
            scrubber_style: "gentle".into(),
            ..AppSettings::default()
        };
        let saved = src.settings.update(custom.clone()).unwrap();
        assert_eq!(saved, custom);

        let exported = src.export_backup().unwrap();
        let dst = CoreState::open(dir2.clone());
        let imported = dst.import_backup(&exported).unwrap();
        assert_eq!(imported.settings, custom);

        // Validation must reject every invalid customization field
        let invalid_cases: [fn(&mut AppSettings); 16] = [
            |s| s.accent_hue = Some(360),
            |s| s.blur_intensity = "ultra".into(),
            |s| s.background_style = "video".into(),
            |s| s.glass_translucency = "frosted".into(),
            |s| s.sidebar_mode = "hidden".into(),
            |s| s.ui_density = "dense".into(),
            |s| s.corner_roundness = "pill".into(),
            |s| s.player_bar_style = "mini".into(),
            |s| s.font_scale = 125,
            |s| s.startup_view = "settings".into(),
            |s| s.lyrics_font_size = "huge".into(),
            |s| s.lyrics_align = "right".into(),
            |s| s.motion_mode = "off".into(),
            |s| s.default_volume = 101,
            |s| s.scrubber_style = "zigzag".into(),
            |s| s.lyrics_glow = 2.5,
        ];
        for mutate in invalid_cases {
            let mut bad = AppSettings::default();
            mutate(&mut bad);
            assert!(bad.validate().is_err());
        }

        // Sanitization clamps/wraps/falls back all out-of-range fields cleanly
        let broken = AppSettings {
            theme: "invalid".into(),
            contrast: "invalid".into(),
            palette: "invalid".into(),
            accent_hue: Some(400),
            blur_intensity: "invalid".into(),
            background_style: "invalid".into(),
            glass_translucency: "invalid".into(),
            sidebar_mode: "invalid".into(),
            ui_density: "invalid".into(),
            corner_roundness: "invalid".into(),
            player_bar_style: "invalid".into(),
            font_scale: 250,
            startup_view: "invalid".into(),
            lyrics_font_size: "invalid".into(),
            lyrics_align: "invalid".into(),
            motion_mode: "invalid".into(),
            default_volume: 200,
            scrubber_style: "invalid".into(),
            lyrics_glow: 9.0,
            ..AppSettings::default()
        };
        let clean = broken.sanitized();
        clean.validate().unwrap();
        assert_eq!(clean.accent_hue, Some(40));
        assert_eq!(clean.blur_intensity, "balanced");
        assert_eq!(clean.background_style, "ambient");
        assert_eq!(clean.glass_translucency, "balanced");
        assert_eq!(clean.sidebar_mode, "auto-hide");
        assert_eq!(clean.ui_density, "comfortable");
        assert_eq!(clean.corner_roundness, "balanced");
        assert_eq!(clean.player_bar_style, "docked");
        assert_eq!(clean.font_scale, 100);
        assert_eq!(clean.startup_view, "home");
        assert_eq!(clean.lyrics_font_size, "medium");
        assert_eq!(clean.lyrics_align, "left");
        assert_eq!(clean.motion_mode, "system");
        assert_eq!(clean.default_volume, 100);
        assert_eq!(clean.scrubber_style, "squiggly");
        assert_eq!(clean.lyrics_glow, 2.0);

        let _ = fs::remove_dir_all(&dir1);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn coalesced_persistence_flushes_on_drop_and_debounce() {
        // 1. Drop auto-flushes dirty Queue, Playlist, and History state without explicit flush()
        let dir = temp_dir("coalesced-drop");
        {
            let core = CoreState::open(dir.clone());
            core.queue
                .set_queue(vec![sample_track("drop_1", "Drop Song", "Artist")], Some(0))
                .unwrap();
            let pl = core.playlists.create("Drop Mix").unwrap();
            core.playlists
                .add_track(&pl.id, sample_track("drop_1", "Drop Song", "Artist"))
                .unwrap();
            core.history
                .record_play(sample_track("drop_1", "Drop Song", "Artist"), 120)
                .unwrap();
        }
        let reopened = CoreState::open(dir.clone());
        assert_eq!(reopened.queue.state().tracks.len(), 1);
        assert_eq!(reopened.playlists.list().len(), 1);
        assert_eq!(reopened.playlists.list()[0].tracks.len(), 1);
        assert_eq!(reopened.history.entries().len(), 1);
        drop(reopened);
        let _ = fs::remove_dir_all(&dir);

        // 2. Debounced background flusher persists dirty state automatically while alive
        let dir2 = temp_dir("coalesced-debounce");
        let qm = QueueManager::new(&dir2);
        qm.set_queue(vec![sample_track("deb_1", "Debounce Song", "Artist")], Some(0))
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut reloaded = QueueManager::new(&dir2);
        while reloaded.state().tracks.is_empty() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
            reloaded = QueueManager::new(&dir2);
        }
        assert_eq!(reloaded.state().tracks.len(), 1);
        assert_eq!(reloaded.state().tracks[0].id, "deb_1");
        drop(reloaded);
        drop(qm);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn sleep_timer_is_active_tracks_state_lock_free() {
        let timer = SleepTimer::new();
        assert!(!timer.is_active());
        timer.set_duration(Duration::from_millis(40));
        assert!(timer.is_active());
        thread::sleep(Duration::from_millis(60));
        assert!(timer.poll_expired());
        assert!(!timer.is_active());

        timer.set_minutes(5).unwrap();
        assert!(timer.is_active());
        timer.set_minutes(0).unwrap();
        assert!(!timer.is_active());
    }

    #[test]
    fn sidebar_and_quick_access_settings_validation_sanitization_and_backup() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.sidebar_position, "left");
        assert_eq!(defaults.sidebar_style, "unified");
        assert!(!defaults.quick_access_enabled);
        assert!(defaults.pinned_quick_access.is_empty());

        let allowed_urls = [
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj",
            "https://i.ytimg.com/vi/track000001/hqdefault.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is2-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is3-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is4-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://is5-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg",
            "https://cdn-images.dzcdn.net/images/cover/abc/500x500.jpg",
            "https://e-cdns-images.dzcdn.net/images/cover/abc/500x500.jpg",
        ];
        for url in allowed_urls {
            let mut s = AppSettings::default();
            s.pinned_quick_access.push(PinnedCollection {
                id: "VLPLtest_01".into(),
                title: "Mix".into(),
                kind: "playlist".into(),
                thumbnail_url: Some(url.into()),
                cover_urls: Vec::new(),
            });
            assert!(s.validate().is_ok(), "should accept {url}");
        }

        // Reject invalid sidebar position/style
        let bad_pos = AppSettings {
            sidebar_position: "top".into(),
            ..AppSettings::default()
        };
        assert!(bad_pos.validate().is_err());

        let bad_style = AppSettings {
            sidebar_style: "floating".into(),
            ..AppSettings::default()
        };
        assert!(bad_style.validate().is_err());

        // Reject >16 pinned collections
        let mut too_many = AppSettings::default();
        for i in 0..=MAX_PINNED_QUICK_ACCESS {
            too_many.pinned_quick_access.push(PinnedCollection {
                id: format!("pin_{i}"),
                title: format!("Pin {i}"),
                kind: "playlist".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            });
        }
        assert!(too_many.validate().is_err());

        // Reject invalid pin id, title, kind, and URL variants
        let bad_pins = [
            PinnedCollection {
                id: "".into(),
                title: "Empty Id".into(),
                kind: "playlist".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "a".repeat(129),
                title: "Too Long Id".into(),
                kind: "playlist".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "../escape".into(),
                title: "Bad Id".into(),
                kind: "playlist".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "   ".into(),
                kind: "album".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "t".repeat(201),
                kind: "album".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Bad\nTitle".into(),
                kind: "album".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Bad Kind".into(),
                kind: "artist".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "HTTP".into(),
                kind: "likes".into(),
                thumbnail_url: Some("http://i.ytimg.com/vi/abc/hqdefault.jpg".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Host".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://evil.example/a.jpg".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Creds".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://user:pass@i.ytimg.com/vi/abc/hqdefault.jpg".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Port".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://i.ytimg.com:443/vi/abc/hqdefault.jpg".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Fragment".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://i.ytimg.com/vi/abc/hqdefault.jpg#frag".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "Space".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://i.ytimg.com/vi/a b/hqdefault.jpg".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "TrailingSpace".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://i.ytimg.com/vi/abc/hqdefault.jpg ".into()),
                cover_urls: Vec::new(),
            },
            PinnedCollection {
                id: "ok_id".into(),
                title: "NoSlash".into(),
                kind: "likes".into(),
                thumbnail_url: Some("https://i.ytimg.com".into()),
                cover_urls: Vec::new(),
            },
        ];
        for bad in bad_pins {
            let mut s = AppSettings::default();
            s.pinned_quick_access.push(bad.clone());
            assert!(s.validate().is_err(), "should reject pin {bad:?}");
        }

        // Sanitization falls back choices, drops invalid pins, strips bad URLs, deduplicates, clamps
        let mut dirty = AppSettings {
            sidebar_position: "middle".into(),
            sidebar_style: "cards".into(),
            quick_access_enabled: true,
            pinned_quick_access: vec![
                PinnedCollection {
                    id: "bad id!".into(),
                    title: "Dropped".into(),
                    kind: "playlist".into(),
                    thumbnail_url: None,
                    cover_urls: Vec::new(),
                },
                PinnedCollection {
                    id: "dup_1".into(),
                    title: "  First\tKeep  ".into(),
                    kind: "playlist".into(),
                    thumbnail_url: Some("https://evil.example/x.jpg".into()),
                    cover_urls: Vec::new(),
                },
                PinnedCollection {
                    id: "dup_1".into(),
                    title: "Second Duplicate".into(),
                    kind: "playlist".into(),
                    thumbnail_url: Some("https://i.ytimg.com/vi/dup/hqdefault.jpg".into()),
                    cover_urls: Vec::new(),
                },
                PinnedCollection {
                    id: "bad_kind".into(),
                    title: "Dropped Kind".into(),
                    kind: "podcast".into(),
                    thumbnail_url: None,
                    cover_urls: Vec::new(),
                },
            ],
            ..AppSettings::default()
        };
        for i in 0..20 {
            dirty.pinned_quick_access.push(PinnedCollection {
                id: format!("extra_{i}"),
                title: format!("Extra {i}"),
                kind: "album".into(),
                thumbnail_url: None,
                cover_urls: Vec::new(),
            });
        }
        let clean = dirty.sanitized();
        clean.validate().unwrap();
        assert_eq!(clean.sidebar_position, "left");
        assert_eq!(clean.sidebar_style, "unified");
        assert!(clean.quick_access_enabled);
        assert_eq!(clean.pinned_quick_access.len(), MAX_PINNED_QUICK_ACCESS);
        assert_eq!(clean.pinned_quick_access[0].id, "dup_1");
        assert_eq!(clean.pinned_quick_access[0].title, "FirstKeep");
        assert_eq!(clean.pinned_quick_access[0].thumbnail_url, None);

        // Backup export/import roundtrip preserves sidebar & quick access fields
        let dir1 = temp_dir("quick-access-src");
        let dir2 = temp_dir("quick-access-dst");
        let src = CoreState::open(dir1.clone());
        let custom = AppSettings {
            sidebar_position: "right".into(),
            sidebar_style: "pills".into(),
            quick_access_enabled: true,
            pinned_quick_access: vec![
                PinnedCollection {
                    id: "FEmusic_liked_videos".into(),
                    title: "Liked Music".into(),
                    kind: "likes".into(),
                    thumbnail_url: Some("https://i.ytimg.com/vi/track000001/hqdefault.jpg".into()),
                    cover_urls: vec![
                        "https://i.ytimg.com/vi/track000001/hqdefault.jpg".into(),
                        "https://lh3.googleusercontent.com/cover2=w544-h544".into(),
                    ],
                },
                PinnedCollection {
                    id: "pl-123".into(),
                    title: "Local Mix".into(),
                    kind: "local_playlist".into(),
                    thumbnail_url: None,
                    cover_urls: Vec::new(),
                },
            ],
            ..AppSettings::default()
        };
        src.settings.update(custom.clone()).unwrap();
        let exported = src.export_backup().unwrap();
        let dst = CoreState::open(dir2.clone());
        let imported = dst.import_backup(&exported).unwrap();
        assert_eq!(imported.settings, custom);

        let _ = fs::remove_dir_all(&dir1);
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn history_stats_track_play_counts_beyond_top_limit() {
        let dir = temp_dir("history-counts");
        let hm = HistoryManager::new(&dir);

        // Record 15 unique tracks (> TOP_STATS_LIMIT of 10) with distinct play counts.
        // track_01 played 15 times, track_02 played 14 times, ..., track_15 played 1 time.
        for i in 1..=15_u64 {
            let track = sample_track(
                &format!("track_{i:02}"),
                &format!("Song {i}"),
                &format!("Artist {i}"),
            );
            let plays = 16 - i;
            for _ in 0..plays {
                hm.record_play(track.clone(), 100).unwrap();
            }
        }

        let stats = hm.stats(Some(5));
        assert_eq!(stats.top_tracks.len(), history::TOP_STATS_LIMIT);
        assert_eq!(stats.track_play_counts.len(), 15);
        for i in 1..=15_u64 {
            let key = format!("track_{i:02}");
            assert_eq!(
                stats.track_play_counts.get(&key).copied(),
                Some(16 - i),
                "exact play count for {key}"
            );
        }
        assert_eq!(stats.total_plays, 120);

        // Backward compatibility: older ListeningStats JSON without track_play_counts deserializes cleanly
        let legacy = r#"{"recent":[],"total_plays":3,"total_seconds":300,"top_tracks":[],"top_artists":[]}"#;
        let parsed: ListeningStats = serde_json::from_str(legacy).unwrap();
        assert!(parsed.track_play_counts.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_collection_cover_urls_validation_sanitization_and_compat() {
        let u1 = "https://lh3.googleusercontent.com/cover1=w544-h544-l90-rj";
        let u2 = "https://i.ytimg.com/vi/track000002/hqdefault.jpg";
        let u3 = "https://is1-ssl.mzstatic.com/image/thumb/a/600x600bb.jpg";
        let u4 = "https://cdn-images.dzcdn.net/images/cover/abc/500x500.jpg";
        let u5 = "https://e-cdns-images.dzcdn.net/images/cover/def/500x500.jpg";

        // Accepts up to 4 valid allowlisted HTTPS URLs
        let valid = PinnedCollection {
            id: "pl_mosaic".into(),
            title: "Mosaic Mix".into(),
            kind: "local_playlist".into(),
            thumbnail_url: Some(u1.into()),
            cover_urls: vec![u1.into(), u2.into(), u3.into(), u4.into()],
        };
        assert!(valid.validate().is_ok());

        // Rejects >4 cover URLs
        let too_many = PinnedCollection {
            cover_urls: vec![u1.into(), u2.into(), u3.into(), u4.into(), u5.into()],
            ..valid.clone()
        };
        assert!(too_many.validate().is_err());

        // Rejects untrusted hosts or non-HTTPS URLs inside cover_urls
        let untrusted = PinnedCollection {
            cover_urls: vec![u1.into(), "https://evil.example/cover.jpg".into()],
            ..valid.clone()
        };
        assert!(untrusted.validate().is_err());

        let non_https = PinnedCollection {
            cover_urls: vec!["http://i.ytimg.com/vi/abc/hqdefault.jpg".into()],
            ..valid.clone()
        };
        assert!(non_https.validate().is_err());

        // Sanitized drops invalid URLs, deduplicates, and caps at 4
        let dirty = PinnedCollection {
            id: "pl_dirty".into(),
            title: "Dirty Mosaic".into(),
            kind: "playlist".into(),
            thumbnail_url: None,
            cover_urls: vec![
                "https://evil.example/bad.jpg".into(),
                u1.into(),
                u1.into(),
                "http://i.ytimg.com/vi/bad/hqdefault.jpg".into(),
                u2.into(),
                u3.into(),
                u2.into(),
                u4.into(),
                u5.into(),
            ],
        };
        let clean = dirty.sanitized().expect("valid pin should survive");
        assert!(clean.validate().is_ok());
        assert_eq!(
            clean.cover_urls,
            vec![u1.to_string(), u2.to_string(), u3.to_string(), u4.to_string()]
        );

        // Deserializes older settings.json pinned collection lacking cover_urls
        let legacy_pin_json = r#"{
            "id": "VLPLlegacy_01",
            "title": "Legacy Mix",
            "kind": "playlist",
            "thumbnail_url": "https://i.ytimg.com/vi/legacy/hqdefault.jpg"
        }"#;
        let parsed: PinnedCollection = serde_json::from_str(legacy_pin_json).unwrap();
        assert!(parsed.cover_urls.is_empty());
        assert!(parsed.validate().is_ok());
    }

    #[test]
    fn dynamic_colors_setting_defaults_roundtrips_and_compat() {
        let defaults = AppSettings::default();
        assert!(!defaults.dynamic_colors);

        let enabled = AppSettings {
            dynamic_colors: true,
            ..AppSettings::default()
        };
        assert!(enabled.validate().is_ok());
        assert!(enabled.sanitized().dynamic_colors);

        let json = serde_json::to_string(&enabled).unwrap();
        let reloaded: AppSettings = serde_json::from_str(&json).unwrap();
        assert!(reloaded.dynamic_colors);

        // Older settings.json lacking dynamic_colors defaults cleanly to false.
        let legacy_json = r#"{"theme":"dark","contrast":"standard","palette":"violet"}"#;
        let legacy: AppSettings = serde_json::from_str(legacy_json).unwrap();
        assert!(!legacy.dynamic_colors);
        assert_eq!(legacy.fullscreen_art_style, "blended");
        assert!(legacy.validate().is_ok());

        let framed = AppSettings {
            fullscreen_art_style: "framed".into(),
            ..AppSettings::default()
        };
        assert!(framed.validate().is_ok());
        assert_eq!(framed.sanitized().fullscreen_art_style, "framed");
        let invalid = AppSettings {
            fullscreen_art_style: "spin".into(),
            ..AppSettings::default()
        };
        assert!(invalid.validate().is_err());
        assert_eq!(invalid.sanitized().fullscreen_art_style, "blended");

        // Animated covers default on, round-trip, and sanitize cleanly.
        assert!(defaults.animated_covers);
        let no_motion = AppSettings {
            animated_covers: false,
            ..AppSettings::default()
        };
        assert!(no_motion.validate().is_ok());
        assert!(!no_motion.sanitized().animated_covers);
        let motion_json = serde_json::to_string(&no_motion).unwrap();
        let motion_reloaded: AppSettings = serde_json::from_str(&motion_json).unwrap();
        assert!(!motion_reloaded.animated_covers);
        assert!(legacy.animated_covers);

        assert_eq!(legacy.blur_custom_px, 14);
        assert_eq!(legacy.background_brightness, 100);
        let custom_blur = AppSettings {
            blur_intensity: "custom".into(),
            blur_custom_px: 48,
            background_brightness: 65,
            ..AppSettings::default()
        };
        assert!(custom_blur.validate().is_ok());
        assert_eq!(custom_blur.sanitized().blur_intensity, "custom");
        assert_eq!(custom_blur.sanitized().blur_custom_px, 48);
        assert_eq!(custom_blur.sanitized().background_brightness, 65);

        let bad_blur = AppSettings {
            blur_custom_px: 120,
            background_brightness: 10,
            ..AppSettings::default()
        };
        assert!(bad_blur.validate().is_err());
        assert_eq!(bad_blur.sanitized().blur_custom_px, 80);
        assert_eq!(bad_blur.sanitized().background_brightness, 20);
    }

    #[test]
    fn media_cache_persists_artwork_collections_and_audio_safely() {
        let dir = temp_dir("media-cache");
        let cache = MediaCache::new(&dir);

        // Artwork resolution & blob roundtrip
        let url = "https://lh3.googleusercontent.com/cover1=w544-h544-l90-rj";
        cache.put_artwork_resolution("vid1".into(), url.into(), "itunes".into(), Some(1200));
        let res = cache.get_artwork_resolution("vid1").expect("cached res");
        assert_eq!(res.url, url);
        cache.put_artwork_blob(url, b"\xff\xd8\xff\xe0jpeg", "image/jpeg").unwrap();
        let (blob, ct) = cache.get_artwork_blob(url).expect("cached blob");
        assert_eq!(blob, b"\xff\xd8\xff\xe0jpeg");
        assert_eq!(ct, "image/jpeg");
        assert!(cache.put_artwork_blob("https://evil.example/a.jpg", b"123", "image/jpeg").is_err());

        // Collection JSON fresh & stale read
        cache.put_json("home", "guest", &vec!["song_a", "song_b"]).unwrap();
        let (items, stale): (Vec<String>, bool) = cache.get_json("home", "guest", 60).unwrap();
        assert_eq!(items, vec!["song_a", "song_b"]);
        assert!(!stale);

        // Audio cache path safety + register + reload across instances
        assert!(cache.audio_target_path("../bad", "m4a").is_err());
        assert!(cache.audio_target_path("ok_id", "exe").is_err());
        let track = sample_track("cache_t1", "Cached Song", "Cached Artist");
        let target = cache.audio_target_path(&track.id, "m4a").unwrap();
        fs::write(&target, b"audio-bytes").unwrap();
        cache.register_cached_audio(track.clone(), format!("{}.m4a", track.id), 11).unwrap();
        let (found_path, found_track) = cache.audio_path_for(&track.id).expect("cached audio");
        assert_eq!(found_path, target);
        assert_eq!(found_track.unwrap().title, "Cached Song");
        cache.flush().unwrap();

        let reloaded = MediaCache::new(&dir);
        assert!(reloaded.get_artwork_resolution("vid1").is_some());
        assert!(reloaded.audio_path_for(&track.id).is_some());
        let stats = reloaded.stats();
        assert_eq!(stats.audio_count, 1);
        assert_eq!(stats.audio_bytes, 11);
        assert_eq!(stats.artwork_count, 1);
        assert_eq!(stats.metadata_count, 1);

        reloaded.clear_all().unwrap();
        assert_eq!(reloaded.stats().audio_count, 0);
        assert_eq!(reloaded.stats().artwork_count, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
