//! Atomic JSON persistence, bounded reads, and shared input validation.
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, OnceLock, Weak,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const MAX_JSON_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_TRACK_ID_LEN: usize = 64;
pub const MAX_TEXT_FIELD_LEN: usize = 256;
pub const MAX_DURATION_TEXT_LEN: usize = 32;
pub const MAX_THUMBNAIL_URL_LEN: usize = 1024;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static ID_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn default_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("kYuutube")
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn generate_local_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{nanos:x}-{seq:x}")
}

pub fn validate_safe_id<'a>(id: &'a str, label: &str) -> Result<&'a str, String> {
    if id.is_empty() || id.len() > MAX_TRACK_ID_LEN {
        return Err(format!("Invalid {label} ID"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("Invalid {label} ID"));
    }
    Ok(id)
}

pub fn sanitize_bounded_text(value: &str, max_chars: usize) -> String {
    let trimmed = value.trim();
    if trimmed.is_ascii()
        && trimmed.len() <= max_chars
        && !trimmed.bytes().any(|b| b.is_ascii_control())
    {
        return trimmed.to_string();
    }
    trimmed
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect()
}

pub fn sanitize_bounded_text_in_place(value: &mut String, max_chars: usize) {
    let bytes = value.as_bytes();
    if value.is_ascii()
        && bytes.len() <= max_chars
        && !bytes.first().is_some_and(u8::is_ascii_whitespace)
        && !bytes.last().is_some_and(u8::is_ascii_whitespace)
        && !bytes.iter().any(|b| b.is_ascii_control())
    {
        return;
    }
    *value = sanitize_bounded_text(value, max_chars);
}

#[inline]
fn is_allowed_thumbnail_url(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix("https://") else {
        return false;
    };
    let Some(&first) = rest.as_bytes().first() else {
        return false;
    };
    match first {
        b'l' => rest.starts_with("lh3.googleusercontent.com/"),
        b'i' => {
            rest.starts_with("i.ytimg.com/")
                || rest.starts_with("is1-ssl.mzstatic.com/")
                || rest.starts_with("is2-ssl.mzstatic.com/")
                || rest.starts_with("is3-ssl.mzstatic.com/")
                || rest.starts_with("is4-ssl.mzstatic.com/")
                || rest.starts_with("is5-ssl.mzstatic.com/")
        }
        b'c' => rest.starts_with("cdn-images.dzcdn.net/"),
        b'e' => rest.starts_with("e-cdns-images.dzcdn.net/"),
        _ => false,
    }
}

pub fn sanitize_thumbnail_url(url: Option<&str>) -> Option<String> {
    let raw = url?.trim();
    if raw.is_empty() || raw.len() > MAX_THUMBNAIL_URL_LEN {
        return None;
    }
    if raw.is_ascii() {
        if raw.bytes().any(|b| b <= 0x20 || b == 0x7F || b == b'#') {
            return None;
        }
    } else if raw
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '#')
    {
        return None;
    }
    if is_allowed_thumbnail_url(raw) {
        Some(raw.to_string())
    } else {
        None
    }
}

pub fn sanitize_thumbnail_url_in_place(url: &mut Option<String>) {
    if let Some(s) = url.as_deref() {
        let bytes = s.as_bytes();
        if !bytes.is_empty()
            && bytes.len() <= MAX_THUMBNAIL_URL_LEN
            && s.is_ascii()
            && !bytes.iter().any(|&b| b <= 0x20 || b == 0x7F || b == b'#')
            && is_allowed_thumbnail_url(s)
        {
            return;
        }
    }
    *url = sanitize_thumbnail_url(url.as_deref());
}

pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("State path has no parent directory")?;
    fs::create_dir_all(parent).map_err(|_| "Could not create application data directory")?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("state.json");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

    let write_res = (|| -> Result<(), String> {
        let mut file =
            File::create(&tmp_path).map_err(|_| "Could not create temporary state file")?;
        file.write_all(bytes)
            .map_err(|_| "Could not write temporary state file")?;
        file.flush()
            .map_err(|_| "Could not flush temporary state file")?;
        file.sync_all()
            .map_err(|_| "Could not sync temporary state file")?;
        drop(file);
        replace_file_atomically(&tmp_path, path)
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|_| "Could not serialize state to JSON".to_string())?;
    atomic_write_bytes(path, &bytes)
}

pub(crate) const DEFERRED_FLUSH_DEBOUNCE: Duration = Duration::from_millis(250);

pub(crate) trait DeferredFlushable: Send + Sync {
    fn flush_if_dirty(&self);
}

static DEFERRED_FLUSH_TX: OnceLock<mpsc::Sender<Weak<dyn DeferredFlushable>>> = OnceLock::new();

fn flush_tx() -> &'static mpsc::Sender<Weak<dyn DeferredFlushable>> {
    DEFERRED_FLUSH_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Weak<dyn DeferredFlushable>>();
        let _ = thread::Builder::new()
            .name("kyuutube-storage-flush".into())
            .spawn(move || {
                let mut pending: Vec<Weak<dyn DeferredFlushable>> = Vec::new();
                while let Ok(first) = rx.recv() {
                    pending.push(first);
                    let deadline = Instant::now() + DEFERRED_FLUSH_DEBOUNCE;
                    loop {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            break;
                        }
                        match rx.recv_timeout(remaining) {
                            Ok(next) => pending.push(next),
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    for weak in pending.drain(..) {
                        if let Some(store) = weak.upgrade() {
                            store.flush_if_dirty();
                        }
                    }
                }
            });
        tx
    })
}

pub(crate) fn ensure_deferred_flush_worker() {
    let _ = flush_tx();
}

pub(crate) fn schedule_deferred_flush(target: Weak<dyn DeferredFlushable>) {
    let _ = flush_tx().send(target);
}

fn replace_file_atomically(tmp_path: &Path, target_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        if target_path.exists() {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let name = target_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("state.json");
            let backup = target_path.with_file_name(format!(".{name}.bak.{seq}"));
            let _ = fs::remove_file(&backup);
            fs::rename(target_path, &backup)
                .map_err(|_| "Could not prepare atomic state replacement")?;
            if fs::rename(tmp_path, target_path).is_err() {
                let _ = fs::rename(&backup, target_path);
                return Err("Could not commit state file".into());
            }
            let _ = fs::remove_file(&backup);
            Ok(())
        } else {
            fs::rename(tmp_path, target_path).map_err(|_| "Could not commit state file".into())
        }
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp_path, target_path).map_err(|_| "Could not commit state file".into())
    }
}

pub fn read_json_optional<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Could not open state file".into()),
    };
    let meta = file
        .metadata()
        .map_err(|_| "Could not read state file metadata")?;
    if meta.len() > MAX_JSON_FILE_BYTES {
        return Err("State file exceeds safety size limit".into());
    }
    let mut raw = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_JSON_FILE_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|_| "Could not read state file")?;
    if raw.len() as u64 > MAX_JSON_FILE_BYTES {
        return Err("State file exceeds safety size limit".into());
    }
    let parsed = serde_json::from_slice(&raw).map_err(|_| "State file is corrupted")?;
    Ok(Some(parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_thumbnail_url_allows_exact_nine_https_hosts_only() {
        for good in [
            "https://lh3.googleusercontent.com/abc=w1200-h1200-l90-rj",
            "https://i.ytimg.com/vi/abcdefghijk/maxresdefault.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://is2-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://is3-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://is4-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://is5-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://cdn-images.dzcdn.net/images/cover/abc/1000x1000.jpg",
            "https://e-cdns-images.dzcdn.net/images/cover/abc/1000x1000.jpg",
        ] {
            assert_eq!(sanitize_thumbnail_url(Some(good)).as_deref(), Some(good));
        }

        for bad in [
            "http://is1-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://is6-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg",
            "https://evil.example/cover.jpg",
            "https://is1-ssl.mzstatic.com/image/thumb/a/1200x1200bb.jpg#frag",
            "https://is1-ssl.mzstatic.com/image/thumb/a/has space.jpg",
        ] {
            assert!(sanitize_thumbnail_url(Some(bad)).is_none(), "should reject {bad}");
        }
    }
}
