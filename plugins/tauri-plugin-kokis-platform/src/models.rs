use serde::{Deserialize, Serialize};

pub const VALID_HAPTIC_STYLES: [&str; 7] = [
    "selection",
    "light",
    "medium",
    "heavy",
    "success",
    "warning",
    "error",
];

pub const VALID_GLASS_STYLES: [&str; 3] = ["regular", "clear", "off"];

pub const VALID_AUTOMOTIVE_KINDS: [&str; 3] = ["track", "playlist", "album"];

pub const MAX_AUTOMOTIVE_SECTIONS: usize = 8;
pub const MAX_AUTOMOTIVE_ITEMS_PER_SECTION: usize = 50;
pub const MAX_AUTOMOTIVE_ID_LEN: usize = 64;
pub const MAX_AUTOMOTIVE_TEXT_CHARS: usize = 256;

pub const MAX_SHARE_URL_BYTES: usize = 1024;
pub const MAX_SHARE_TEXT_BYTES: usize = 256;
pub const MAX_ARTWORK_URL_BYTES: usize = 2048;
pub const MAX_GLASS_BOTTOM_INSET_PX: f64 = 400.0;

pub const MIN_DYNAMIC_TYPE_SCALE: f32 = 0.75;
pub const MAX_DYNAMIC_TYPE_SCALE: f32 = 2.0;

pub const ALLOWED_SHARE_HOSTS: [&str; 3] = [
    "music.youtube.com",
    "www.youtube.com",
    "youtu.be",
];

pub const ALLOWED_ARTWORK_HOSTS: [&str; 9] = [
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

fn default_dynamic_type_scale() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HapticRequest {
    pub style: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SystemAppearanceResponse {
    #[serde(default)]
    pub material_you_seed_hex: Option<String>,
    #[serde(default)]
    pub material_you_primary_hex: Option<String>,
    #[serde(default)]
    pub material_you_secondary_hex: Option<String>,
    #[serde(default)]
    pub material_you_tertiary_hex: Option<String>,
    #[serde(default = "default_dynamic_type_scale")]
    pub dynamic_type_scale: f32,
    #[serde(default)]
    pub reduced_transparency: bool,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub native_glass_available: bool,
    #[serde(default)]
    pub dark_mode: bool,
}

impl SystemAppearanceResponse {
    pub fn desktop_default() -> Self {
        Self {
            material_you_seed_hex: None,
            material_you_primary_hex: None,
            material_you_secondary_hex: None,
            material_you_tertiary_hex: None,
            dynamic_type_scale: 1.0,
            reduced_transparency: false,
            reduced_motion: false,
            native_glass_available: false,
            dark_mode: true,
        }
    }

    /// Sanitizes untrusted native appearance payloads by stripping malformed hex strings
    /// and clamping `dynamic_type_scale` to `[0.75, 2.0]` (defaulting non-finite values to `1.0`).
    pub fn sanitized(self) -> Self {
        let sanitize_hex = |opt: Option<String>| -> Option<String> {
            opt.filter(|raw| validate_hex_color(raw))
                .map(|raw| raw.to_ascii_lowercase())
        };
        Self {
            material_you_seed_hex: sanitize_hex(self.material_you_seed_hex),
            material_you_primary_hex: sanitize_hex(self.material_you_primary_hex),
            material_you_secondary_hex: sanitize_hex(self.material_you_secondary_hex),
            material_you_tertiary_hex: sanitize_hex(self.material_you_tertiary_hex),
            dynamic_type_scale: clamp_dynamic_type_scale(self.dynamic_type_scale),
            reduced_transparency: self.reduced_transparency,
            reduced_motion: self.reduced_motion,
            native_glass_available: self.native_glass_available,
            dark_mode: self.dark_mode,
        }
    }
}

impl Default for SystemAppearanceResponse {
    fn default() -> Self {
        Self::desktop_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemBarStyleRequest {
    pub dark_icons: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LiquidGlassRequest {
    pub enabled: bool,
    pub style: String,
    pub bottom_inset_px: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LiquidGlassResponse {
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub native_glass_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CanGoBackRequest {
    pub can_go_back: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShareTrackRequest {
    pub title: String,
    pub artist: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShareTrackResponse {
    #[serde(default)]
    pub shared: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutomotiveItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: String,
    #[serde(default)]
    pub artwork_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutomotiveSection {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub items: Vec<AutomotiveItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncAutomotiveLibraryRequest {
    #[serde(default)]
    pub sections: Vec<AutomotiveSection>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackRequestedEvent {
    #[serde(default)]
    pub triggered: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutomotivePlayEvent {
    pub id: String,
    pub kind: String,
}

impl AutomotivePlayEvent {
    pub fn is_valid(&self) -> bool {
        is_valid_automotive_id(&self.id) && VALID_AUTOMOTIVE_KINDS.contains(&self.kind.as_str())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmptyRequest {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AckResponse {
    #[serde(default = "default_true")]
    pub ok: bool,
}

impl Default for AckResponse {
    fn default() -> Self {
        Self { ok: true }
    }
}

/// Clamps a Dynamic Type / font scale factor to `[0.75, 2.0]`, falling back to `1.0` for NaN/infinity.
pub fn clamp_dynamic_type_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(MIN_DYNAMIC_TYPE_SCALE, MAX_DYNAMIC_TYPE_SCALE)
    } else {
        1.0
    }
}

/// Validates a haptic feedback style against [`VALID_HAPTIC_STYLES`].
pub fn validate_haptic_style(style: &str) -> Result<(), String> {
    if VALID_HAPTIC_STYLES.contains(&style) {
        Ok(())
    } else {
        Err("Invalid haptic style".into())
    }
}

/// Validates a Liquid Glass configuration request (`style` in [`VALID_GLASS_STYLES`] and
/// finite `bottom_inset_px` within `0.0..=400.0`).
pub fn validate_glass_request(req: &LiquidGlassRequest) -> Result<(), String> {
    if !VALID_GLASS_STYLES.contains(&req.style.as_str()) {
        return Err("Invalid Liquid Glass style".into());
    }
    if !req.bottom_inset_px.is_finite()
        || !(0.0..=MAX_GLASS_BOTTOM_INSET_PX).contains(&req.bottom_inset_px)
    {
        return Err(format!(
            "Liquid Glass bottom inset must be finite and within 0.0..={MAX_GLASS_BOTTOM_INSET_PX}"
        ));
    }
    Ok(())
}

fn contains_forbidden_url_chars(raw: &str) -> bool {
    raw.chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
}

fn has_authority_at_sign(raw: &str) -> bool {
    let Some((_, after_scheme)) = raw.split_once("://") else {
        return false;
    };
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    after_scheme[..authority_end].contains('@')
}

fn has_slash_path_after_authority(raw: &str) -> bool {
    let Some((_, after_scheme)) = raw.split_once("://") else {
        return false;
    };
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    after_scheme.as_bytes().get(authority_end) == Some(&b'/')
}

/// Validates a share URL: strictly HTTPS on default port 443, no userinfo, no control/whitespace
/// chars, `<= 1024` bytes, and host strictly in `music.youtube.com`, `www.youtube.com`, or `youtu.be`.
/// Strictly rejects `googlevideo.com`, `http://`, and arbitrary hosts.
pub fn validate_share_url(raw: &str) -> Result<(), String> {
    if raw.is_empty() || raw.len() > MAX_SHARE_URL_BYTES {
        return Err(format!(
            "Share URL length must be between 1 and {MAX_SHARE_URL_BYTES} bytes"
        ));
    }
    if contains_forbidden_url_chars(raw) {
        return Err("Share URL must not contain control, whitespace, or backslash characters".into());
    }
    if has_authority_at_sign(raw) {
        return Err("Share URL must not contain credentials".into());
    }
    let parsed = url::Url::parse(raw).map_err(|_| "Invalid share URL".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Share URL must use https".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Share URL must not contain credentials".into());
    }
    if parsed.port().is_some() {
        return Err("Share URL must use the default HTTPS port".into());
    }
    let Some(host) = parsed.host_str() else {
        return Err("Share URL is missing a host".into());
    };
    if !ALLOWED_SHARE_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return Err("Share URL host is not allowlisted".into());
    }
    Ok(())
}

/// Validates a native share request: bounded non-empty title (`<= 256` bytes), bounded artist
/// (`<= 256` bytes), no control characters, and a valid YouTube share URL.
pub fn validate_share_request(req: &ShareTrackRequest) -> Result<(), String> {
    if req.title.is_empty() || req.title.trim().is_empty() || req.title.len() > MAX_SHARE_TEXT_BYTES
    {
        return Err(format!(
            "Share title must be non-empty and at most {MAX_SHARE_TEXT_BYTES} bytes"
        ));
    }
    if req.title.chars().any(char::is_control) {
        return Err("Share title must not contain control characters".into());
    }
    if req.artist.len() > MAX_SHARE_TEXT_BYTES {
        return Err(format!(
            "Share artist must be at most {MAX_SHARE_TEXT_BYTES} bytes"
        ));
    }
    if req.artist.chars().any(char::is_control) {
        return Err("Share artist must not contain control characters".into());
    }
    validate_share_url(&req.url)
}

/// Validates that `raw` is a well-formed HTTPS artwork URL on the exact 9-host allowlist
/// matching CSP and native audio/automotive validation.
pub fn is_allowed_artwork_url(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > MAX_ARTWORK_URL_BYTES {
        return false;
    }
    if contains_forbidden_url_chars(raw) || has_authority_at_sign(raw) {
        return false;
    }
    if !has_slash_path_after_authority(raw) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if parsed.port().is_some() || parsed.fragment().is_some() {
        return false;
    }
    if !parsed.path().starts_with('/') {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    ALLOWED_ARTWORK_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

/// Validates a strict `#RRGGBB` 6-digit hexadecimal color string.
pub fn validate_hex_color(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

/// Validates an Android Auto / CarPlay section or item ID (`1..=64` ASCII `[A-Za-z0-9_-]`).
pub fn is_valid_automotive_id(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= MAX_AUTOMOTIVE_ID_LEN
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn sanitize_bounded_text(value: &str, max_chars: usize) -> String {
    let stripped: String = value.chars().filter(|c| !c.is_control()).collect();
    stripped.trim().chars().take(max_chars).collect()
}

/// Sanitizes automotive browse sections before syncing to Android Auto / CarPlay:
/// - bounds to [`MAX_AUTOMOTIVE_SECTIONS`] (8) valid sections and
///   [`MAX_AUTOMOTIVE_ITEMS_PER_SECTION`] (50) valid items per section
/// - drops sections/items with invalid IDs, invalid item kinds, or empty sanitized titles
/// - strips control characters and caps title/subtitle length
/// - strips non-allowlisted artwork URLs
pub fn sanitize_automotive_sections(sections: Vec<AutomotiveSection>) -> Vec<AutomotiveSection> {
    let mut sanitized_sections = Vec::with_capacity(sections.len().min(MAX_AUTOMOTIVE_SECTIONS));

    for section in sections {
        if sanitized_sections.len() >= MAX_AUTOMOTIVE_SECTIONS {
            break;
        }
        if !is_valid_automotive_id(&section.id) {
            continue;
        }
        let clean_title = sanitize_bounded_text(&section.title, MAX_AUTOMOTIVE_TEXT_CHARS);
        if clean_title.is_empty() {
            continue;
        }

        let mut clean_items =
            Vec::with_capacity(section.items.len().min(MAX_AUTOMOTIVE_ITEMS_PER_SECTION));
        for item in section.items {
            if clean_items.len() >= MAX_AUTOMOTIVE_ITEMS_PER_SECTION {
                break;
            }
            if !is_valid_automotive_id(&item.id)
                || !VALID_AUTOMOTIVE_KINDS.contains(&item.kind.as_str())
            {
                continue;
            }
            let item_title = sanitize_bounded_text(&item.title, MAX_AUTOMOTIVE_TEXT_CHARS);
            if item_title.is_empty() {
                continue;
            }
            let item_subtitle = sanitize_bounded_text(&item.subtitle, MAX_AUTOMOTIVE_TEXT_CHARS);
            let artwork_url = item
                .artwork_url
                .filter(|url| is_allowed_artwork_url(url));

            clean_items.push(AutomotiveItem {
                id: item.id,
                title: item_title,
                subtitle: item_subtitle,
                kind: item.kind,
                artwork_url,
            });
        }

        sanitized_sections.push(AutomotiveSection {
            id: section.id,
            title: clean_title,
            items: clean_items,
        });
    }

    sanitized_sections
}
