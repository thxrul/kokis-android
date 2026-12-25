//! Local appearance, audio FX, quota settings, and credential-free JSON backup/restore.
use crate::{
    downloads::{DEFAULT_QUOTA_MB, MAX_QUOTA_MB, MIN_QUOTA_MB},
    history::{validate_history_entry, HistoryEntry, HistoryManager, MAX_HISTORY_ENTRIES},
    playlists::{validate_playlist, LocalPlaylist, PlaylistManager, MAX_PLAYLISTS},
    storage::{atomic_write_json, now_unix_secs, read_json_optional, MAX_THUMBNAIL_URL_LEN},
};
use kyuutube_audio_spike::AudioFxConfig;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const VALID_THEMES: [&str; 3] = ["dark", "light", "black"];
pub const VALID_CONTRASTS: [&str; 3] = ["standard", "medium", "high"];
pub const VALID_PALETTES: [&str; 5] = ["violet", "ocean", "forest", "amber", "rose"];
pub const VALID_BLUR_INTENSITIES: [&str; 5] = ["off", "subtle", "balanced", "deep", "custom"];
pub const MIN_BLUR_CUSTOM_PX: u8 = 0;
pub const MAX_BLUR_CUSTOM_PX: u8 = 80;
pub const DEFAULT_BLUR_CUSTOM_PX: u8 = 14;
pub const MIN_BACKGROUND_BRIGHTNESS: u8 = 20;
pub const MAX_BACKGROUND_BRIGHTNESS: u8 = 150;
pub const DEFAULT_BACKGROUND_BRIGHTNESS: u8 = 100;
pub const VALID_BACKGROUND_STYLES: [&str; 3] = ["ambient", "album-art", "minimal"];
pub const VALID_GLASS_TRANSLUCENCIES: [&str; 3] = ["subtle", "balanced", "solid"];
pub const VALID_SIDEBAR_MODES: [&str; 2] = ["auto-hide", "pinned"];
pub const VALID_SIDEBAR_POSITIONS: [&str; 2] = ["left", "right"];
pub const VALID_SIDEBAR_STYLES: [&str; 2] = ["unified", "pills"];
pub const VALID_PINNED_KINDS: [&str; 4] = ["playlist", "album", "local_playlist", "likes"];
pub const MAX_PINNED_QUICK_ACCESS: usize = 16;
const MAX_PINNED_ID_LEN: usize = 128;
const MAX_PINNED_TITLE_LEN: usize = 200;
const MAX_PINNED_COVER_URLS: usize = 4;
const ALLOWED_PINNED_ARTWORK_HOSTS: [&str; 9] = [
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
pub const VALID_UI_DENSITIES: [&str; 3] = ["compact", "comfortable", "spacious"];
pub const VALID_CORNER_ROUNDNESS: [&str; 3] = ["sharp", "balanced", "expressive"];
pub const VALID_PLAYER_BAR_STYLES: [&str; 2] = ["docked", "floating"];
pub const VALID_FONT_SCALES: [u16; 4] = [90, 100, 110, 115];
pub const VALID_STARTUP_VIEWS: [&str; 3] = ["home", "library", "downloads"];
pub const VALID_LYRICS_FONT_SIZES: [&str; 4] = ["small", "medium", "large", "xlarge"];
pub const VALID_LYRICS_ALIGNS: [&str; 2] = ["left", "center"];
pub const VALID_MOTION_MODES: [&str; 2] = ["system", "reduced"];
pub const VALID_SCRUBBER_STYLES: [&str; 3] = ["squiggly", "gentle", "straight"];
pub const VALID_FULLSCREEN_ART_STYLES: [&str; 2] = ["blended", "framed"];
pub const BACKUP_SCHEMA_VERSION: u32 = 1;
pub const MAX_BACKUP_JSON_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PinnedCollection {
    pub id: String,
    pub title: String,
    pub kind: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub cover_urls: Vec<String>,
}

fn validate_pinned_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > MAX_PINNED_ID_LEN
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Invalid pinned collection ID".into());
    }
    Ok(())
}

fn validate_pinned_thumbnail_url(raw: &str) -> Result<(), String> {
    if raw.is_empty()
        || raw.len() > MAX_THUMBNAIL_URL_LEN
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '#' || c == '\\')
    {
        return Err("Invalid pinned collection thumbnail URL".into());
    }
    let Some(rest) = raw.strip_prefix("https://") else {
        return Err("Pinned collection thumbnail URL must use HTTPS".into());
    };
    let Some(slash_idx) = rest.find('/') else {
        return Err("Invalid pinned collection thumbnail URL".into());
    };
    let authority = &rest[..slash_idx];
    if authority.contains('@')
        || authority.contains(':')
        || authority.contains('?')
        || !ALLOWED_PINNED_ARTWORK_HOSTS
            .iter()
            .any(|allowed| authority.eq_ignore_ascii_case(allowed))
    {
        return Err("Pinned collection thumbnail URL host is not allowed".into());
    }
    Ok(())
}

impl PinnedCollection {
    pub fn validate(&self) -> Result<(), String> {
        validate_pinned_id(&self.id)?;
        let title_trimmed = self.title.trim();
        if title_trimmed.is_empty()
            || self.title.chars().count() > MAX_PINNED_TITLE_LEN
            || self.title.chars().any(char::is_control)
        {
            return Err(format!(
                "Pinned collection title must be 1..={MAX_PINNED_TITLE_LEN} characters without control characters"
            ));
        }
        if !VALID_PINNED_KINDS.contains(&self.kind.as_str()) {
            return Err(
                "Unsupported pinned collection kind; expected playlist, album, local_playlist, or likes"
                    .into(),
            );
        }
        if let Some(url) = self.thumbnail_url.as_deref() {
            validate_pinned_thumbnail_url(url)?;
        }
        if self.cover_urls.len() > MAX_PINNED_COVER_URLS {
            return Err(format!(
                "Pinned collection cannot exceed {MAX_PINNED_COVER_URLS} cover URLs"
            ));
        }
        for url in &self.cover_urls {
            validate_pinned_thumbnail_url(url)?;
        }
        Ok(())
    }

    pub fn sanitized(&self) -> Option<Self> {
        validate_pinned_id(&self.id).ok()?;
        if !VALID_PINNED_KINDS.contains(&self.kind.as_str()) {
            return None;
        }
        let title: String = self
            .title
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_PINNED_TITLE_LEN)
            .collect();
        let title = title.trim().to_owned();
        if title.is_empty() {
            return None;
        }
        let thumbnail_url = self
            .thumbnail_url
            .as_deref()
            .filter(|url| validate_pinned_thumbnail_url(url).is_ok())
            .map(str::to_owned);
        let mut seen_covers = HashSet::new();
        let mut cover_urls =
            Vec::with_capacity(self.cover_urls.len().min(MAX_PINNED_COVER_URLS));
        for url in &self.cover_urls {
            if cover_urls.len() >= MAX_PINNED_COVER_URLS {
                break;
            }
            if validate_pinned_thumbnail_url(url).is_ok() && seen_covers.insert(url.as_str()) {
                cover_urls.push(url.clone());
            }
        }
        Some(Self {
            id: self.id.clone(),
            title,
            kind: self.kind.clone(),
            thumbnail_url,
            cover_urls,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppSettings {
    pub theme: String,
    pub contrast: String,
    pub palette: String,
    pub audio_fx: AudioFxConfig,
    pub download_quota_mb: u64,
    pub resume_queue: bool,
    pub accent_hue: Option<u16>,
    pub blur_intensity: String,
    pub blur_custom_px: u8,
    pub background_brightness: u8,
    pub background_style: String,
    pub glass_translucency: String,
    pub sidebar_mode: String,
    pub sidebar_position: String,
    pub sidebar_style: String,
    pub quick_access_enabled: bool,
    pub pinned_quick_access: Vec<PinnedCollection>,
    pub ui_density: String,
    pub corner_roundness: String,
    pub player_bar_style: String,
    pub font_scale: u16,
    pub startup_view: String,
    pub lyrics_font_size: String,
    pub lyrics_align: String,
    pub lyrics_blur_inactive: bool,
    pub lyrics_show_backdrop: bool,
    pub lyrics_glow: f32,
    pub motion_mode: String,
    pub default_volume: u8,
    pub autoplay_related: bool,
    pub scrubber_style: String,
    pub dynamic_colors: bool,
    pub fullscreen_art_style: String,
    pub animated_covers: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            contrast: "standard".into(),
            palette: "violet".into(),
            audio_fx: AudioFxConfig::default(),
            download_quota_mb: DEFAULT_QUOTA_MB,
            resume_queue: true,
            accent_hue: None,
            blur_intensity: "balanced".into(),
            blur_custom_px: DEFAULT_BLUR_CUSTOM_PX,
            background_brightness: DEFAULT_BACKGROUND_BRIGHTNESS,
            background_style: "ambient".into(),
            glass_translucency: "balanced".into(),
            sidebar_mode: "auto-hide".into(),
            sidebar_position: "left".into(),
            sidebar_style: "unified".into(),
            quick_access_enabled: false,
            pinned_quick_access: Vec::new(),
            ui_density: "comfortable".into(),
            corner_roundness: "balanced".into(),
            player_bar_style: "docked".into(),
            font_scale: 100,
            startup_view: "home".into(),
            lyrics_font_size: "medium".into(),
            lyrics_align: "left".into(),
            lyrics_blur_inactive: true,
            lyrics_show_backdrop: true,
            lyrics_glow: 1.0,
            motion_mode: "system".into(),
            default_volume: 70,
            autoplay_related: true,
            scrubber_style: "squiggly".into(),
            dynamic_colors: false,
            fullscreen_art_style: "blended".into(),
            animated_covers: true,
        }
    }
}

fn sanitize_choice(value: &str, valid: &[&str], fallback: &str) -> String {
    if valid.contains(&value) {
        value.to_owned()
    } else {
        fallback.to_owned()
    }
}

impl AppSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !VALID_THEMES.contains(&self.theme.as_str()) {
            return Err("Unsupported theme; expected dark, light, or black".into());
        }
        if !VALID_CONTRASTS.contains(&self.contrast.as_str()) {
            return Err("Unsupported contrast; expected standard, medium, or high".into());
        }
        if !VALID_PALETTES.contains(&self.palette.as_str()) {
            return Err("Unsupported palette; expected violet, ocean, forest, amber, or rose".into());
        }
        if !(MIN_QUOTA_MB..=MAX_QUOTA_MB).contains(&self.download_quota_mb) {
            return Err(format!(
                "Download quota must be between {MIN_QUOTA_MB} MB and {MAX_QUOTA_MB} MB"
            ));
        }
        if self.accent_hue.is_some_and(|h| h > 359) {
            return Err("Accent hue must be between 0 and 359".into());
        }
        if !VALID_BLUR_INTENSITIES.contains(&self.blur_intensity.as_str()) {
            return Err("Unsupported blur intensity; expected off, subtle, balanced, deep, or custom".into());
        }
        if !(MIN_BLUR_CUSTOM_PX..=MAX_BLUR_CUSTOM_PX).contains(&self.blur_custom_px) {
            return Err(format!(
                "Custom blur must be between {MIN_BLUR_CUSTOM_PX} and {MAX_BLUR_CUSTOM_PX} px"
            ));
        }
        if !(MIN_BACKGROUND_BRIGHTNESS..=MAX_BACKGROUND_BRIGHTNESS)
            .contains(&self.background_brightness)
        {
            return Err(format!(
                "Background brightness must be between {MIN_BACKGROUND_BRIGHTNESS}% and {MAX_BACKGROUND_BRIGHTNESS}%"
            ));
        }
        if !VALID_BACKGROUND_STYLES.contains(&self.background_style.as_str()) {
            return Err("Unsupported background style; expected ambient, album-art, or minimal".into());
        }
        if !VALID_GLASS_TRANSLUCENCIES.contains(&self.glass_translucency.as_str()) {
            return Err("Unsupported glass translucency; expected subtle, balanced, or solid".into());
        }
        if !VALID_SIDEBAR_MODES.contains(&self.sidebar_mode.as_str()) {
            return Err("Unsupported sidebar mode; expected auto-hide or pinned".into());
        }
        if !VALID_SIDEBAR_POSITIONS.contains(&self.sidebar_position.as_str()) {
            return Err("Unsupported sidebar position; expected left or right".into());
        }
        if !VALID_SIDEBAR_STYLES.contains(&self.sidebar_style.as_str()) {
            return Err("Unsupported sidebar style; expected unified or pills".into());
        }
        if self.pinned_quick_access.len() > MAX_PINNED_QUICK_ACCESS {
            return Err(format!(
                "Quick access cannot exceed {MAX_PINNED_QUICK_ACCESS} pinned collections"
            ));
        }
        for pin in &self.pinned_quick_access {
            pin.validate()?;
        }
        if !VALID_UI_DENSITIES.contains(&self.ui_density.as_str()) {
            return Err("Unsupported UI density; expected compact, comfortable, or spacious".into());
        }
        if !VALID_CORNER_ROUNDNESS.contains(&self.corner_roundness.as_str()) {
            return Err("Unsupported corner roundness; expected sharp, balanced, or expressive".into());
        }
        if !VALID_PLAYER_BAR_STYLES.contains(&self.player_bar_style.as_str()) {
            return Err("Unsupported player bar style; expected docked or floating".into());
        }
        if !VALID_FONT_SCALES.contains(&self.font_scale) {
            return Err("Unsupported font scale; expected 90, 100, 110, or 115".into());
        }
        if !VALID_STARTUP_VIEWS.contains(&self.startup_view.as_str()) {
            return Err("Unsupported startup view; expected home, library, or downloads".into());
        }
        if !VALID_LYRICS_FONT_SIZES.contains(&self.lyrics_font_size.as_str()) {
            return Err("Unsupported lyrics font size; expected small, medium, large, or xlarge".into());
        }
        if !VALID_LYRICS_ALIGNS.contains(&self.lyrics_align.as_str()) {
            return Err("Unsupported lyrics alignment; expected left or center".into());
        }
        if !self.lyrics_glow.is_finite() || !(0.0..=2.0).contains(&self.lyrics_glow) {
            return Err("Lyrics glow must be between 0 and 200 percent".into());
        }
        if !VALID_MOTION_MODES.contains(&self.motion_mode.as_str()) {
            return Err("Unsupported motion mode; expected system or reduced".into());
        }
        if self.default_volume > 100 {
            return Err("Default volume must be between 0 and 100".into());
        }
        if !VALID_SCRUBBER_STYLES.contains(&self.scrubber_style.as_str()) {
            return Err("Unsupported scrubber style; expected squiggly, gentle, or straight".into());
        }
        if !VALID_FULLSCREEN_ART_STYLES.contains(&self.fullscreen_art_style.as_str()) {
            return Err("Unsupported fullscreen art style; expected blended or framed".into());
        }
        self.audio_fx.validate()
    }

    pub fn sanitized(&self) -> Self {
        Self {
            theme: sanitize_choice(&self.theme, &VALID_THEMES, "dark"),
            contrast: sanitize_choice(&self.contrast, &VALID_CONTRASTS, "standard"),
            palette: sanitize_choice(&self.palette, &VALID_PALETTES, "violet"),
            audio_fx: self.audio_fx.sanitized(),
            download_quota_mb: self.download_quota_mb.clamp(MIN_QUOTA_MB, MAX_QUOTA_MB),
            resume_queue: self.resume_queue,
            accent_hue: self.accent_hue.map(|h| h % 360),
            blur_intensity: sanitize_choice(&self.blur_intensity, &VALID_BLUR_INTENSITIES, "balanced"),
            blur_custom_px: self
                .blur_custom_px
                .clamp(MIN_BLUR_CUSTOM_PX, MAX_BLUR_CUSTOM_PX),
            background_brightness: self
                .background_brightness
                .clamp(MIN_BACKGROUND_BRIGHTNESS, MAX_BACKGROUND_BRIGHTNESS),
            background_style: sanitize_choice(&self.background_style, &VALID_BACKGROUND_STYLES, "ambient"),
            glass_translucency: sanitize_choice(&self.glass_translucency, &VALID_GLASS_TRANSLUCENCIES, "balanced"),
            sidebar_mode: sanitize_choice(&self.sidebar_mode, &VALID_SIDEBAR_MODES, "auto-hide"),
            sidebar_position: sanitize_choice(&self.sidebar_position, &VALID_SIDEBAR_POSITIONS, "left"),
            sidebar_style: sanitize_choice(&self.sidebar_style, &VALID_SIDEBAR_STYLES, "unified"),
            quick_access_enabled: self.quick_access_enabled,
            pinned_quick_access: {
                let mut seen = HashSet::new();
                let mut out = Vec::with_capacity(self.pinned_quick_access.len().min(MAX_PINNED_QUICK_ACCESS));
                for pin in &self.pinned_quick_access {
                    if out.len() >= MAX_PINNED_QUICK_ACCESS {
                        break;
                    }
                    if let Some(clean) = pin.sanitized() {
                        if seen.insert(clean.id.clone()) {
                            out.push(clean);
                        }
                    }
                }
                out
            },
            ui_density: sanitize_choice(&self.ui_density, &VALID_UI_DENSITIES, "comfortable"),
            corner_roundness: sanitize_choice(&self.corner_roundness, &VALID_CORNER_ROUNDNESS, "balanced"),
            player_bar_style: sanitize_choice(&self.player_bar_style, &VALID_PLAYER_BAR_STYLES, "docked"),
            font_scale: if VALID_FONT_SCALES.contains(&self.font_scale) {
                self.font_scale
            } else {
                100
            },
            startup_view: sanitize_choice(&self.startup_view, &VALID_STARTUP_VIEWS, "home"),
            lyrics_font_size: sanitize_choice(&self.lyrics_font_size, &VALID_LYRICS_FONT_SIZES, "medium"),
            lyrics_align: sanitize_choice(&self.lyrics_align, &VALID_LYRICS_ALIGNS, "left"),
            lyrics_blur_inactive: self.lyrics_blur_inactive,
            lyrics_show_backdrop: self.lyrics_show_backdrop,
            lyrics_glow: if self.lyrics_glow.is_finite() {
                self.lyrics_glow.clamp(0.0, 2.0)
            } else {
                1.0
            },
            motion_mode: sanitize_choice(&self.motion_mode, &VALID_MOTION_MODES, "system"),
            default_volume: self.default_volume.min(100),
            autoplay_related: self.autoplay_related,
            scrubber_style: sanitize_choice(&self.scrubber_style, &VALID_SCRUBBER_STYLES, "squiggly"),
            dynamic_colors: self.dynamic_colors,
            fullscreen_art_style: sanitize_choice(
                &self.fullscreen_art_style,
                &VALID_FULLSCREEN_ART_STYLES,
                "blended",
            ),
            animated_covers: self.animated_covers,
        }
    }
}

pub struct SettingsManager {
    path: PathBuf,
    settings: Mutex<AppSettings>,
}

impl SettingsManager {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("settings.json");
        let loaded = read_json_optional::<AppSettings>(&path)
            .ok()
            .flatten()
            .map(|s| s.sanitized())
            .unwrap_or_default();
        Self {
            path,
            settings: Mutex::new(loaded),
        }
    }

    pub fn flush(&self) -> Result<(), String> {
        Ok(())
    }

    pub(crate) fn with_ref<R>(&self, f: impl FnOnce(&AppSettings) -> R) -> R {
        let guard = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    pub fn get(&self) -> AppSettings {
        self.settings
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn update(&self, settings: AppSettings) -> Result<AppSettings, String> {
        settings.validate()?;
        let clean = settings.sanitized();
        {
            let mut guard = self
                .settings
                .lock()
                .map_err(|_| "Settings state unavailable")?;
            *guard = clean.clone();
        }
        atomic_write_json(&self.path, &clean)?;
        Ok(clean)
    }

    pub fn get_audio_fx(&self) -> AudioFxConfig {
        self.get().audio_fx
    }

    pub fn set_audio_fx(&self, fx: AudioFxConfig) -> Result<AudioFxConfig, String> {
        fx.validate()?;
        let clean_fx = fx.sanitized();
        let snapshot = {
            let mut guard = self
                .settings
                .lock()
                .map_err(|_| "Settings state unavailable")?;
            guard.audio_fx = clean_fx.clone();
            guard.clone()
        };
        atomic_write_json(&self.path, &snapshot)?;
        Ok(clean_fx)
    }

    pub fn set_download_quota_mb(&self, quota_mb: u64) -> Result<AppSettings, String> {
        if !(MIN_QUOTA_MB..=MAX_QUOTA_MB).contains(&quota_mb) {
            return Err(format!(
                "Download quota must be between {MIN_QUOTA_MB} MB and {MAX_QUOTA_MB} MB"
            ));
        }
        let snapshot = {
            let mut guard = self
                .settings
                .lock()
                .map_err(|_| "Settings state unavailable")?;
            guard.download_quota_mb = quota_mb;
            guard.clone()
        };
        atomic_write_json(&self.path, &snapshot)?;
        Ok(snapshot)
    }
}

/// Strictly local user data backup bundle. Never includes credentials, cookies, tokens,
/// or signed media URLs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BackupBundle {
    pub version: u32,
    pub exported_at: u64,
    pub settings: AppSettings,
    pub playlists: Vec<LocalPlaylist>,
    pub history: Vec<HistoryEntry>,
}

pub fn export_backup_bundle(
    settings: &SettingsManager,
    playlists: &PlaylistManager,
    history: &HistoryManager,
) -> BackupBundle {
    BackupBundle {
        version: BACKUP_SCHEMA_VERSION,
        exported_at: now_unix_secs(),
        settings: settings.get(),
        playlists: playlists.list(),
        history: history.entries(),
    }
}

#[derive(Serialize)]
struct BackupBundleRef<'a> {
    version: u32,
    exported_at: u64,
    settings: &'a AppSettings,
    playlists: &'a [LocalPlaylist],
    history: &'a VecDeque<HistoryEntry>,
}

pub fn export_backup(
    settings: &SettingsManager,
    playlists: &PlaylistManager,
    history: &HistoryManager,
) -> Result<String, String> {
    let mut buf = Vec::with_capacity(32 * 1024);
    let exported_at = now_unix_secs();
    settings.with_ref(|settings_ref| {
        playlists.with_ref(|playlists_ref| {
            history.with_ref(|history_ref| {
                let bundle = BackupBundleRef {
                    version: BACKUP_SCHEMA_VERSION,
                    exported_at,
                    settings: settings_ref,
                    playlists: playlists_ref,
                    history: history_ref,
                };
                serde_json::to_writer(&mut buf, &bundle)
                    .map_err(|_| "Could not serialize backup bundle".to_string())
            })
        })
    })?;
    String::from_utf8(buf).map_err(|_| "Could not serialize backup bundle".to_string())
}

pub fn import_backup(
    json: &str,
    settings: &SettingsManager,
    playlists: &PlaylistManager,
    history: &HistoryManager,
) -> Result<BackupBundle, String> {
    if json.len() > MAX_BACKUP_JSON_BYTES {
        return Err("Backup file exceeds maximum supported size".into());
    }
    let parsed: BackupBundle =
        serde_json::from_str(json).map_err(|_| "Invalid or unsupported backup JSON")?;
    if parsed.version != BACKUP_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported backup schema version {}",
            parsed.version
        ));
    }
    parsed.settings.validate()?;
    if parsed.playlists.len() > MAX_PLAYLISTS {
        return Err(format!("Backup cannot exceed {MAX_PLAYLISTS} playlists"));
    }
    let valid_playlists = parsed
        .playlists
        .iter()
        .map(validate_playlist)
        .collect::<Result<Vec<_>, _>>()?;
    if parsed.history.len() > MAX_HISTORY_ENTRIES {
        return Err(format!(
            "Backup cannot exceed {MAX_HISTORY_ENTRIES} history entries"
        ));
    }
    let valid_history = parsed
        .history
        .iter()
        .map(validate_history_entry)
        .collect::<Result<Vec<_>, _>>()?;

    let saved_settings = settings.update(parsed.settings)?;
    playlists.replace_all(valid_playlists.clone())?;
    history.replace_all(valid_history.clone())?;
    playlists.flush()?;
    history.flush()?;

    Ok(BackupBundle {
        version: BACKUP_SCHEMA_VERSION,
        exported_at: parsed.exported_at,
        settings: saved_settings,
        playlists: valid_playlists,
        history: valid_history,
    })
}
