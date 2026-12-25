//! Cookies from the app's own temporary login window only. They never cross IPC
//! into JavaScript or touch plaintext files. Windows credential limits require
//! bounded chunks; a final pointer commits a new generation atomically.
use super::Account;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;
#[derive(Serialize, Deserialize)]
struct Generation {
    id: String,
    count: usize,
}
const MAX_COOKIE_LEN: usize = 16_384;

pub(super) fn authorization(cookie: &str) -> Result<Zeroizing<String>, String> {
    authorization_for_origin(cookie, "https://music.youtube.com")
}
pub(super) fn authorization_for_origin(
    cookie: &str,
    origin: &str,
) -> Result<Zeroizing<String>, String> {
    if !matches!(origin, "https://music.youtube.com" | "https://www.youtube.com") {
        return Err("Unsupported session origin".into());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Invalid clock")?
        .as_secs();
    sign_for_origin(cookie, now, origin)
}
fn sapisid_hash(timestamp: u64, value: &str, origin: &str) -> String {
    let input = Zeroizing::new(format!("{timestamp} {value} {origin}"));
    let digest = Sha1::digest(input.as_bytes());
    format!("{timestamp}_{digest:x}")
}
fn sign(cookie: &str, timestamp: u64) -> Result<Zeroizing<String>, String> {
    sign_for_origin(cookie, timestamp, "https://music.youtube.com")
}
fn sign_for_origin(cookie: &str, timestamp: u64, origin: &str) -> Result<Zeroizing<String>, String> {
    if !cookie.is_ascii()
        || cookie.len() > MAX_COOKIE_LEN
        || cookie.bytes().any(|b| b.is_ascii_control())
    {
        return Err("Invalid session cookies".into());
    }
    let values: Vec<_> = cookie
        .split(';')
        .filter_map(|part| part.trim().split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .filter(|(name, value)| {
            !value.is_empty()
                && matches!(*name, "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID")
        })
        .collect();
    let find = |target: &str| {
        values
            .iter()
            .find(|(name, _)| *name == target)
            .map(|(_, value)| *value)
    };
    let sapisid = find("SAPISID");
    let secure_1p = find("__Secure-1PAPISID");
    let secure_3p = find("__Secure-3PAPISID");
    let primary = sapisid
        .or(secure_3p)
        .or(secure_1p)
        .ok_or("Finish signing in to YouTube Music first")?;
    let mut header = Zeroizing::new(format!(
        "SAPISIDHASH {}",
        sapisid_hash(timestamp, primary, origin)
    ));
    if sapisid.is_some() || (secure_1p.is_some() && secure_3p.is_some()) {
        if let Some(value) = secure_1p {
            header.push_str(&format!(
                " SAPISID1PHASH {}",
                sapisid_hash(timestamp, value, origin)
            ));
        }
        if let Some(value) = secure_3p {
            header.push_str(&format!(
                " SAPISID3PHASH {}",
                sapisid_hash(timestamp, value, origin)
            ));
        }
    }
    Ok(header)
}
fn is_session_cookie_name(name: &str) -> bool {
    matches!(
        name,
        "SID"
            | "HSID"
            | "SSID"
            | "APISID"
            | "SAPISID"
            | "SIDCC"
            | "LSID"
            | "OSID"
            | "__Secure-OSID"
            | "__Secure-1PSID"
            | "__Secure-3PSID"
            | "__Secure-1PAPISID"
            | "__Secure-3PAPISID"
            | "__Secure-1PSIDCC"
            | "__Secure-3PSIDCC"
            | "__Secure-1PSIDTS"
            | "__Secure-3PSIDTS"
            | "__Secure-1PSIDRTS"
            | "__Secure-3PSIDRTS"
            | "__Secure-YNID"
            | "__Secure-ROLLOUT_TOKEN"
            | "__Secure-YEC"
            | "LOGIN_INFO"
            | "VISITOR_INFO1_LIVE"
            | "VISITOR_PRIVACY_METADATA"
            | "PREF"
            | "YSC"
            | "SOCS"
            | "CONSENT"
            | "AEC"
            | "NID"
    )
}
fn parse_set_cookie_pair(header: &str) -> Option<(&str, &str)> {
    if !header.is_ascii() || header.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    let mut parts = header.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    let value = value.trim();
    if name.is_empty()
        || value.is_empty()
        || value.eq_ignore_ascii_case("deleted")
        || !is_session_cookie_name(name)
    {
        return None;
    }
    for attr in parts {
        let attr = attr.trim();
        if let Some((k, v)) = attr.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("max-age") && v.parse::<i64>().is_ok_and(|secs| secs <= 0) {
                return None;
            }
            if k.eq_ignore_ascii_case("expires") && (v.contains("1970") || v.contains("1990")) {
                return None;
            }
        }
    }
    Some((name, value))
}
pub(super) fn merge_set_cookies(
    current: &str,
    set_cookies: &[Zeroizing<String>],
) -> Option<Zeroizing<String>> {
    if set_cookies.is_empty() {
        return None;
    }
    let mut updates: Vec<(&str, &str)> = Vec::new();
    for raw in set_cookies {
        if let Some((name, value)) = parse_set_cookie_pair(raw) {
            if let Some(existing) = updates.iter_mut().find(|(n, _)| *n == name) {
                existing.1 = value;
            } else {
                updates.push((name, value));
            }
        }
    }
    if updates.is_empty() {
        return None;
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for part in current.split(';') {
        if let Some((name, value)) = part.trim().split_once('=') {
            let name = name.trim();
            let value = value.trim();
            if name.is_empty() {
                continue;
            }
            if let Some(existing) = pairs.iter_mut().find(|(n, _)| n == name) {
                existing.1 = value.to_owned();
            } else {
                pairs.push((name.to_owned(), value.to_owned()));
            }
        }
    }
    let mut changed = false;
    for &(name, value) in &updates {
        if let Some(existing) = pairs.iter_mut().find(|(n, _)| n == name) {
            if existing.1 != value {
                existing.1 = value.to_owned();
                changed = true;
            }
        }
    }
    let serialized_len = |items: &[(String, String)]| -> usize {
        items
            .iter()
            .enumerate()
            .map(|(idx, (k, v))| (if idx > 0 { 2 } else { 0 }) + k.len() + 1 + v.len())
            .sum()
    };
    let mut current_len = serialized_len(&pairs);
    for &(name, value) in &updates {
        if pairs.iter().any(|(n, _)| n == name) {
            continue;
        }
        let addition = (if pairs.is_empty() { 0 } else { 2 }) + name.len() + 1 + value.len();
        if current_len + addition <= MAX_COOKIE_LEN {
            pairs.push((name.to_owned(), value.to_owned()));
            current_len += addition;
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    let mut merged = Zeroizing::new(String::with_capacity(current_len));
    for (idx, (name, value)) in pairs.iter().enumerate() {
        if idx > 0 {
            merged.push_str("; ");
        }
        merged.push_str(name);
        merged.push('=');
        merged.push_str(value);
    }
    if merged.len() > MAX_COOKIE_LEN || sign(&merged, 0).is_err() {
        return None;
    }
    Some(merged)
}
impl Account {
    fn session_generation(&self) -> Result<Option<Generation>, String> {
        self.store
            .read("music-session")?
            .map(|v| {
                serde_json::from_str::<Generation>(&v)
                    .map_err(|_| "Saved session is invalid".into())
            })
            .transpose()
    }
    fn session_cookie_unlocked(&self) -> Result<Option<Zeroizing<String>>, String> {
        let Some(meta) = self.session_generation()? else {
            return Ok(None);
        };
        if meta.count == 0
            || meta.count > 16
            || meta.id.len() != 43
            || !meta
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("Saved session is invalid".into());
        }
        let mut value = Zeroizing::new(String::new());
        for i in 0..meta.count {
            let chunk = self
                .store
                .read(&format!("music-{}-{i}", meta.id))?
                .ok_or("Saved session is incomplete")?;
            if chunk.len() > 1024 {
                return Err("Saved session is invalid".into());
            }
            value.push_str(&chunk);
        }
        sign(&value, 0)?;
        Ok(Some(value))
    }
    pub(super) fn session_cookie(&self) -> Result<Option<Zeroizing<String>>, String> {
        let _io = self
            .session_io
            .lock()
            .map_err(|_| "Session storage unavailable".to_string())?;
        self.session_cookie_unlocked()
    }
    pub fn save_music_session(&self, cookie: String) -> Result<(), String> {
        let cookie = Zeroizing::new(cookie);
        let _guard = self
            .operation
            .try_lock()
            .map_err(|_| "An account operation is already running")?;
        let authorization = authorization(&cookie)?;
        let response = self.http.music_session(
            "account/account_menu",
            &cookie,
            &authorization,
            &serde_json::json!({"context":super::music::context()}),
        )?;
        if !super::music::has_account_header(&response.body, 0) {
            return Err("YouTube Music did not verify this account".into());
        }
        let effective = merge_set_cookies(&cookie, &response.set_cookies).unwrap_or(cookie);
        self.persist_session_cookie(&effective)?;
        self.invalidate_caches();
        Ok(())
    }
    fn persist_session_cookie_unlocked(&self, cookie: &str) -> Result<(), String> {
        sign(cookie, 0)?;
        let previous = self.session_generation()?;
        let id = super::random_secret()?.to_string();
        let count = cookie.len().div_ceil(1024);
        let stored = (|| {
            for (i, chunk) in cookie.as_bytes().chunks(1024).enumerate() {
                self.store.write(
                    &format!("music-{id}-{i}"),
                    std::str::from_utf8(chunk).map_err(|_| "Invalid session")?,
                )?;
            }
            let pointer = serde_json::to_string(&Generation {
                id: id.clone(),
                count,
            })
            .map_err(|_| "Invalid session")?;
            self.store.write("music-session", &pointer)?;
            if self.store.read("music-session")?.as_deref().map(|s| s.as_str())
                != Some(pointer.as_str())
            {
                return Err("OS credential store could not verify the saved session".into());
            }
            Ok(())
        })();
        if stored.is_err() {
            for i in 0..count {
                let _ = self.store.delete(&format!("music-{id}-{i}"));
            }
            return stored;
        }
        if let Some(old) = previous {
            if old.id != id {
                for i in 0..old.count.min(16) {
                    let _ = self.store.delete(&format!("music-{}-{i}", old.id));
                }
            }
        }
        Ok(())
    }
    pub(super) fn persist_session_cookie(&self, cookie: &str) -> Result<(), String> {
        let _io = self
            .session_io
            .lock()
            .map_err(|_| "Session storage unavailable".to_string())?;
        self.persist_session_cookie_unlocked(cookie)
    }
    /// Atomically reads the latest stored session cookie, merges any rotated `Set-Cookie`
    /// headers, and writes the new generation under `session_io` so concurrent read requests
    /// never race or corrupt credential chunks.
    pub(super) fn merge_and_persist_set_cookies(&self, set_cookies: &[Zeroizing<String>]) {
        if set_cookies.is_empty() {
            return;
        }
        let Ok(_io) = self.session_io.lock() else {
            return;
        };
        let Ok(Some(current)) = self.session_cookie_unlocked() else {
            return;
        };
        if let Some(updated) = merge_set_cookies(&current, set_cookies) {
            let _ = self.persist_session_cookie_unlocked(&updated);
        }
    }
    pub(super) fn forget_session(&self) -> Result<(), String> {
        let _io = self
            .session_io
            .lock()
            .map_err(|_| "Session storage unavailable".to_string())?;
        if let Some(old) = self.session_generation()? {
            for i in 0..old.count.min(16) {
                self.store.delete(&format!("music-{}-{i}", old.id))?;
            }
        }
        self.invalidate_caches();
        self.store.delete("music-session")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_signing_is_origin_bound_and_rejects_header_injection() {
        let value = sign("SAPISID=fixture", 123).unwrap();
        let digest = Sha1::digest(b"123 fixture https://music.youtube.com");
        assert_eq!(value.as_str(), format!("SAPISIDHASH 123_{digest:x}"));
        let secure_3p = sign("__Secure-3PAPISID=three_p", 123).unwrap();
        let digest_3p = Sha1::digest(b"123 three_p https://music.youtube.com");
        assert_eq!(secure_3p.as_str(), format!("SAPISIDHASH 123_{digest_3p:x}"));
        let secure_1p = sign("__Secure-1PAPISID=one_p", 123).unwrap();
        let digest_1p = Sha1::digest(b"123 one_p https://music.youtube.com");
        assert_eq!(secure_1p.as_str(), format!("SAPISIDHASH 123_{digest_1p:x}"));
        // Multi-hash: SAPISIDHASH + SAPISID1PHASH + SAPISID3PHASH when present alongside SAPISID
        let multi = sign(
            "__Secure-1PAPISID=one_p; __Secure-3PAPISID=three_p; SAPISID=fixture",
            123,
        )
        .unwrap();
        assert_eq!(
            multi.as_str(),
            format!(
                "SAPISIDHASH 123_{digest:x} SAPISID1PHASH 123_{digest_1p:x} SAPISID3PHASH 123_{digest_3p:x}"
            )
        );
        let with_1p = sign("SAPISID=fixture; __Secure-1PAPISID=one_p", 123).unwrap();
        assert_eq!(
            with_1p.as_str(),
            format!("SAPISIDHASH 123_{digest:x} SAPISID1PHASH 123_{digest_1p:x}")
        );
        let with_3p = sign("SAPISID=fixture; __Secure-3PAPISID=three_p", 123).unwrap();
        assert_eq!(
            with_3p.as_str(),
            format!("SAPISIDHASH 123_{digest:x} SAPISID3PHASH 123_{digest_3p:x}")
        );
        assert!(sign("SAPISID=foo\r\nInjected=x", 123).is_err());
        assert!(sign("unrelated=x", 123).is_err());
    }
    #[test]
    fn set_cookie_merge_updates_known_session_cookies_and_ignores_expired_or_unknown() {
        let current = "SAPISID=fixture; SIDCC=old_sidcc; __Secure-1PSIDTS=old_1pts; PREF=tz=UTC";
        let headers = vec![
            Zeroizing::new(
                "SIDCC=new_sidcc; Path=/; Domain=.youtube.com; Secure; HttpOnly".into(),
            ),
            Zeroizing::new(
                "__Secure-1PSIDTS=new_1pts; Path=/; Domain=.youtube.com; Secure".into(),
            ),
            Zeroizing::new(
                "__Secure-3PSIDCC=fresh_3pcc; Path=/; Domain=.youtube.com; Secure".into(),
            ),
            // Unknown tracking cookie is ignored
            Zeroizing::new("RANDOM_TRACKER=junk; Path=/".into()),
            // Expired / deleted cookies never wipe out active session cookies
            Zeroizing::new("SAPISID=deleted; Max-Age=0; Path=/".into()),
            Zeroizing::new(
                "PREF=gone; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Path=/".into(),
            ),
            // Control chars are rejected
            Zeroizing::new("__Secure-3PSIDTS=bad\r\nval; Path=/".into()),
        ];
        let merged = merge_set_cookies(current, &headers).unwrap();
        assert_eq!(
            merged.as_str(),
            "SAPISID=fixture; SIDCC=new_sidcc; __Secure-1PSIDTS=new_1pts; PREF=tz=UTC; __Secure-3PSIDCC=fresh_3pcc"
        );
        // Re-merging identical values reports no change
        assert!(merge_set_cookies(&merged, &headers).is_none());
    }
    #[test]
    fn set_cookie_merge_respects_16kb_cap() {
        let padding = "x".repeat(MAX_COOKIE_LEN - 40);
        let current = format!("SAPISID=fixture; SIDCC=a; PREF={padding}");
        let headers = vec![
            Zeroizing::new("SIDCC=b; Path=/".into()),
            Zeroizing::new(format!("__Secure-3PSIDTS={}; Path=/", "y".repeat(200))),
        ];
        let merged = merge_set_cookies(&current, &headers).unwrap();
        assert!(merged.len() <= MAX_COOKIE_LEN);
        assert!(merged.contains("SIDCC=b"));
        assert!(!merged.contains("__Secure-3PSIDTS="));
    }
    #[test]
    fn authorization_for_origin_validates_origin_and_binds_hash() {
        let auth_music =
            authorization_for_origin("SAPISID=fixture", "https://music.youtube.com").unwrap();
        let auth_www =
            authorization_for_origin("SAPISID=fixture", "https://www.youtube.com").unwrap();
        assert!(auth_music.starts_with("SAPISIDHASH "));
        assert!(auth_www.starts_with("SAPISIDHASH "));
        assert_ne!(auth_music.as_str(), auth_www.as_str());
        assert!(authorization_for_origin("SAPISID=fixture", "https://evil.example").is_err());
    }
    #[test]
    fn set_cookie_merge_preserves_rotated_rts_and_ynid_cookies() {
        let current = "SAPISID=fixture; __Secure-1PSIDRTS=old_1rts; __Secure-3PSIDRTS=old_3rts";
        let headers = vec![
            Zeroizing::new(
                "__Secure-1PSIDRTS=new_1rts; Path=/; Domain=.youtube.com; Secure; HttpOnly".into(),
            ),
            Zeroizing::new(
                "__Secure-3PSIDRTS=new_3rts; Path=/; Domain=.youtube.com; Secure; HttpOnly".into(),
            ),
            Zeroizing::new(
                "__Secure-YNID=fresh_ynid; Path=/; Domain=.youtube.com; Secure; HttpOnly".into(),
            ),
        ];
        let merged = merge_set_cookies(current, &headers).unwrap();
        assert_eq!(
            merged.as_str(),
            "SAPISID=fixture; __Secure-1PSIDRTS=new_1rts; __Secure-3PSIDRTS=new_3rts; __Secure-YNID=fresh_ynid"
        );
        assert!(merge_set_cookies(&merged, &headers).is_none());
    }
}
