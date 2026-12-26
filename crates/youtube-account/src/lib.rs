//! System-browser OAuth and an experimental authenticated Music service adapter.
//! Live service compatibility is unverified. Tokens and leases never enter the UI.
mod artwork;
mod lyrics;
mod motion;
mod music;
mod session;
pub use artwork::{
    fetch_artwork_image_bytes, fetch_artwork_thumbnail_bytes, ArtworkResult,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
pub use lyrics::{is_valid_lyrics_result, parse_lrc};
pub use motion::MotionArtwork;
pub use music::{
    AlbumDetail, ArtistDetail, AudioQuality, BrowseItem, FeedSection, HomeFeed, LibrarySection,
    LyricLine, LyricsResult, MusicStream, MusicTrack, SearchFilter,
};
use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
const MAX_BODY: u64 = 16 * 1024 * 1024;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const STORE_SERVICE: &str = "com.thxrul.kyuutube.google-desktop";
const ACCOUNT_VERIFY_TTL: Duration = Duration::from_secs(300);

#[derive(Deserialize, Serialize, Zeroize, ZeroizeOnDrop)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: String,
}
impl ClientConfig {
    fn validate(&self) -> Result<(), String> {
        if !self.client_id.ends_with(".apps.googleusercontent.com")
            || self.client_id.len() > 256
            || self.client_id.chars().any(char::is_whitespace)
            || self.client_secret.len() > 256
            || self.client_secret.is_empty()
        {
            return Err(
                "Enter the client ID and secret for your Google Desktop app OAuth client".into(),
            );
        }
        Ok(())
    }
}

pub trait SecretStore: Send + Sync {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<String>>, String>;
    fn write(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub struct OsStore;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl OsStore {
    fn entry(name: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(STORE_SERVICE, name)
            .map_err(|_| "OS credential store unavailable".into())
    }
}
#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl SecretStore for OsStore {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<String>>, String> {
        match Self::entry(name)?.get_password() {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Unlock your OS credential store to connect your account".into()),
        }
    }
    fn write(&self, name: &str, value: &str) -> Result<(), String> {
        Self::entry(name)?.set_password(value).map_err(|_| {
            "Could not securely save credentials; no plaintext fallback is used".into()
        })
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Could not remove credentials from the OS store".into()),
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub struct MobilePlaceholderStore;
#[cfg(any(target_os = "android", target_os = "ios"))]
impl SecretStore for MobilePlaceholderStore {
    fn read(&self, _name: &str) -> Result<Option<Zeroizing<String>>, String> {
        Err("Native mobile credential store is not configured yet (Phase 3 plugin)".into())
    }
    fn write(&self, _name: &str, _value: &str) -> Result<(), String> {
        Err("Native mobile credential store is not configured yet (Phase 3 plugin)".into())
    }
    fn delete(&self, _name: &str) -> Result<(), String> {
        Err("Native mobile credential store is not configured yet (Phase 3 plugin)".into())
    }
}

#[derive(Deserialize, Zeroize, ZeroizeOnDrop)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    token_type: String,
    expires_in: u64,
    scope: Option<String>,
}
struct AccessToken {
    value: Zeroizing<String>,
    expires: Instant,
}
#[derive(Serialize)]
pub struct AccountStatus {
    pub available: bool,
    pub has_session: bool,
}
#[derive(Serialize, Deserialize)]
pub struct Channel {
    pub id: String,
    pub title: String,
}
#[derive(Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub subtitle: String,
}
#[derive(Serialize, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
    pub next_page: Option<String>,
}

pub(crate) struct SessionResponse {
    pub(crate) body: Value,
    pub(crate) set_cookies: Vec<Zeroizing<String>>,
}
impl std::fmt::Debug for SessionResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionResponse")
            .field("set_cookies_count", &self.set_cookies.len())
            .finish_non_exhaustive()
    }
}

// All production network destinations are fixed Google endpoints. Browser OAuth
// state/verifiers and HTTP response bodies are never included in error messages.
trait Transport: Send + Sync {
    fn form(&self, endpoint: &str, fields: &[(&str, &str)]) -> Result<Value, String>;
    fn get(&self, resource: &str, token: &str, query: &[(&str, &str)]) -> Result<Value, String>;
    fn music(&self, endpoint: &str, token: &str, body: &Value) -> Result<Value, String>;
    fn music_session(
        &self,
        _endpoint: &str,
        _cookie: &str,
        _authorization: &str,
        _body: &Value,
    ) -> Result<SessionResponse, String> {
        Err("Session transport unavailable".into())
    }
    fn music_anonymous(&self, _endpoint: &str, _body: &Value) -> Result<Value, String> {
        Err("Anonymous transport unavailable".into())
    }
    fn music_visitor_id(&self, _body: &Value) -> Result<Value, String> {
        Err("Visitor ID unavailable".into())
    }
}
struct GoogleHttp(Client);
fn extract_set_cookies(response: &Response) -> Vec<Zeroizing<String>> {
    response
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .map(|value| Zeroizing::new(value.to_owned()))
        .collect()
}
fn response_json(response: Response) -> Result<Value, String> {
    let status = response.status();
    let mut bytes = Zeroizing::new(Vec::new());
    response
        .take(MAX_BODY + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Google response could not be read")?;
    if bytes.len() as u64 > MAX_BODY {
        return Err("Google response exceeded the size limit".into());
    }
    if !status.is_success() {
        let error = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        return Err(if error["error"] == "invalid_grant" {
            "Authorization expired or was revoked; sign in again"
        } else if status.as_u16() == 401 {
            "YouTube rejected authorization; sign in again"
        } else if status.as_u16() == 403 {
            "YouTube access denied; enable YouTube Data API v3 and check consent permissions and quota"
        } else { "Google request failed; try again later" }.into());
    }
    // Revocation returns an empty body on success.
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid Google response".into())
}
impl GoogleHttp {
    fn new() -> Result<Self, String> {
        Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map(Self)
            .map_err(|_| "Could not create a secure Google connection".into())
    }
}
impl Transport for GoogleHttp {
    fn form(&self, endpoint: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
        let url = match endpoint {
            "token" => "https://oauth2.googleapis.com/token",
            "revoke" => "https://oauth2.googleapis.com/revoke",
            _ => return Err("Unsupported Google endpoint".into()),
        };
        response_json(
            self.0
                .post(url)
                .form(fields)
                .send()
                .map_err(|_| "Could not reach Google; check your connection")?,
        )
    }
    fn get(&self, resource: &str, token: &str, query: &[(&str, &str)]) -> Result<Value, String> {
        if !matches!(
            resource,
            "channels" | "playlists" | "playlistItems" | "search"
        ) {
            return Err("Unsupported YouTube endpoint".into());
        }
        response_json(
            self.0
                .get(format!("https://www.googleapis.com/youtube/v3/{resource}"))
                .bearer_auth(token)
                .query(query)
                .send()
                .map_err(|_| "Could not reach YouTube; check your connection")?,
        )
    }
    fn music(&self, endpoint: &str, token: &str, body: &Value) -> Result<Value, String> {
        if !matches!(
            endpoint,
            "account/account_menu"
                | "search"
                | "player"
                | "browse"
                | "next"
                | "like/like"
                | "like/removelike"
        ) {
            return Err("Unsupported Music endpoint".into());
        }
        response_json(
            self.0
                .post(format!("https://music.youtube.com/youtubei/v1/{endpoint}"))
                .bearer_auth(token)
                .header("Origin", "https://music.youtube.com")
                .header("User-Agent", "kYuutube/0.0.1")
                .json(body)
                .send()
                .map_err(|_| "Could not reach YouTube Music; check your connection")?,
        )
    }
    fn music_session(
        &self,
        endpoint: &str,
        cookie: &str,
        authorization: &str,
        body: &Value,
    ) -> Result<SessionResponse, String> {
        if !matches!(
            endpoint,
            "account/account_menu"
                | "search"
                | "player"
                | "browse"
                | "next"
                | "like/like"
                | "like/removelike"
        ) {
            return Err("Unsupported Music endpoint".into());
        }
        let client_name = body["context"]["client"]["clientName"]
            .as_str()
            .unwrap_or("WEB_REMIX");
        let client_version = body["context"]["client"]["clientVersion"]
            .as_str()
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(music::web_remix_client_version);
        let (base_url, origin, yt_client_id, ua) = match client_name {
            "VISIONOS" => (
                "https://www.youtube.com/youtubei/v1",
                "https://www.youtube.com",
                "101",
                music::VISIONOS_UA,
            ),
            "TVHTML5" => (
                "https://www.youtube.com/youtubei/v1",
                "https://www.youtube.com",
                "7",
                music::TVHTML5_UA,
            ),
            "TVHTML5_SIMPLY_EMBEDDED_PLAYER" => (
                "https://www.youtube.com/youtubei/v1",
                "https://www.youtube.com",
                "85",
                music::TVHTML5_UA,
            ),
            "ANDROID_MUSIC" => (
                "https://music.youtube.com/youtubei/v1",
                "https://music.youtube.com",
                "21",
                music::ANDROID_MUSIC_UA,
            ),
            "IOS_MUSIC" => (
                "https://music.youtube.com/youtubei/v1",
                "https://music.youtube.com",
                "26",
                music::IOS_MUSIC_UA,
            ),
            "ANDROID_VR" => (
                "https://www.youtube.com/youtubei/v1",
                "https://www.youtube.com",
                "28",
                music::ANDROID_VR_UA,
            ),
            "IOS" => (
                "https://www.youtube.com/youtubei/v1",
                "https://www.youtube.com",
                "5",
                music::IOS_UA,
            ),
            _ => (
                "https://music.youtube.com/youtubei/v1",
                "https://music.youtube.com",
                "67",
                music::CHROME_UA,
            ),
        };
        let referer = format!("{origin}/");
        let send_once = || {
            let mut req = self
                .0
                .post(format!("{base_url}/{endpoint}"))
                .header("Cookie", cookie)
                .header("Authorization", authorization)
                .header("Origin", origin)
                .header("X-Origin", origin)
                .header("Referer", &referer)
                .header("X-Goog-AuthUser", "0")
                .header("X-Youtube-Client-Name", yt_client_id)
                .header("X-Youtube-Client-Version", &client_version)
                .header("User-Agent", ua);
            if endpoint == "player" {
                req = req.header("X-Goog-Api-Format-Version", "2");
            }
            if let Some(vd) = body["context"]["client"]["visitorData"]
                .as_str()
                .filter(|v| !v.is_empty() && v.len() <= 1024 && v.bytes().all(|b| b.is_ascii_graphic()))
            {
                req = req.header("X-Goog-Visitor-Id", vd);
            }
            req.json(body).send()
        };
        let response = match send_once() {
            Ok(resp) if endpoint == "account/account_menu" && resp.status().is_server_error() => {
                thread::sleep(Duration::from_millis(200));
                send_once().map_err(|_| "Could not reach YouTube Music; check your connection")?
            }
            Ok(resp) => resp,
            Err(_) if endpoint == "account/account_menu" => {
                thread::sleep(Duration::from_millis(200));
                send_once().map_err(|_| "Could not reach YouTube Music; check your connection")?
            }
            Err(_) => return Err("Could not reach YouTube Music; check your connection".into()),
        };
        let set_cookies = extract_set_cookies(&response);
        let body = response_json(response)?;
        Ok(SessionResponse { body, set_cookies })
    }
    fn music_anonymous(&self, endpoint: &str, body: &Value) -> Result<Value, String> {
        if !matches!(endpoint, "search" | "player" | "browse" | "next") {
            return Err("Unsupported Music endpoint".into());
        }
        let client_name = body["context"]["client"]["clientName"]
            .as_str()
            .unwrap_or("WEB_REMIX");
        let client_version = body["context"]["client"]["clientVersion"]
            .as_str()
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(music::web_remix_client_version);

        let (base_url, yt_client_id, ua) = match client_name {
            "VISIONOS" => (
                "https://www.youtube.com/youtubei/v1",
                "101",
                music::VISIONOS_UA,
            ),
            "TVHTML5" => (
                "https://www.youtube.com/youtubei/v1",
                "7",
                music::TVHTML5_UA,
            ),
            "TVHTML5_SIMPLY_EMBEDDED_PLAYER" => (
                "https://www.youtube.com/youtubei/v1",
                "85",
                music::TVHTML5_UA,
            ),
            "ANDROID_MUSIC" => (
                "https://music.youtube.com/youtubei/v1",
                "21",
                music::ANDROID_MUSIC_UA,
            ),
            "IOS_MUSIC" => (
                "https://music.youtube.com/youtubei/v1",
                "26",
                music::IOS_MUSIC_UA,
            ),
            "IOS" => ("https://www.youtube.com/youtubei/v1", "5", music::IOS_UA),
            "ANDROID_VR" => (
                "https://www.youtube.com/youtubei/v1",
                "28",
                music::ANDROID_VR_UA,
            ),
            _ => (
                "https://music.youtube.com/youtubei/v1",
                "67",
                music::CHROME_UA,
            ),
        };
        let mut req = self
            .0
            .post(format!("{base_url}/{endpoint}"))
            .header("User-Agent", ua)
            .header("X-Youtube-Client-Name", yt_client_id)
            .header("X-Youtube-Client-Version", &client_version);
        if endpoint == "player" {
            req = req.header("X-Goog-Api-Format-Version", "2");
        }
        if let Some(vd) = body["context"]["client"]["visitorData"]
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 1024 && v.bytes().all(|b| b.is_ascii_graphic()))
        {
            req = req.header("X-Goog-Visitor-Id", vd);
        }
        if client_name == "WEB_REMIX" {
            req = req
                .header("Origin", "https://music.youtube.com")
                .header("Referer", "https://music.youtube.com/");
        }
        response_json(
            req.json(body)
                .send()
                .map_err(|_| "Could not reach YouTube Music; check your connection")?,
        )
    }
    fn music_visitor_id(&self, body: &Value) -> Result<Value, String> {
        response_json(
            self.0
                .post("https://www.youtube.com/youtubei/v1/visitor_id")
                .header("User-Agent", music::VISIONOS_UA)
                .header("X-Goog-Api-Format-Version", "2")
                .header("X-Youtube-Client-Name", "101")
                .header("X-Youtube-Client-Version", "1.02")
                .json(body)
                .send()
                .map_err(|_| "Could not reach YouTube; check your connection")?,
        )
    }
}

struct Attempt {
    listener: TcpListener,
    redirect: String,
    state: Zeroizing<String>,
    verifier: Zeroizing<String>,
    authorize: Url,
}
fn random_secret() -> Result<Zeroizing<String>, String> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut()).map_err(|_| "Secure randomness unavailable")?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_ref())))
}
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}
impl Attempt {
    fn new(config: &ClientConfig) -> Result<Self, String> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| "Could not open the local sign-in callback")?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "Local sign-in callback unavailable")?;
        let redirect = format!(
            "http://127.0.0.1:{}/oauth/callback",
            listener
                .local_addr()
                .map_err(|_| "Local callback unavailable")?
                .port()
        );
        let state = random_secret()?;
        let verifier = random_secret()?;
        let mut authorize = Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
            .map_err(|_| "Invalid Google authorization endpoint")?;
        authorize.query_pairs_mut().extend_pairs([
            ("client_id", config.client_id.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("state", &state),
            ("code_challenge", &challenge(&verifier)),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ]);
        Ok(Self {
            listener,
            redirect,
            state,
            verifier,
            authorize,
        })
    }
    fn wait(&self, cancelled: &AtomicBool, timeout: Duration) -> Result<Zeroizing<String>, String> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline && !cancelled.load(Ordering::SeqCst) {
            match self.listener.accept() {
                Ok((mut stream, peer)) => {
                    if !peer.ip().is_loopback() {
                        continue;
                    }
                    stream
                        .set_read_timeout(Some(Duration::from_millis(500)))
                        .ok();
                    stream
                        .set_write_timeout(Some(Duration::from_millis(500)))
                        .ok();
                    let request = read_callback(&mut stream);
                    let result = request.and_then(|request| {
                        validate_callback(&request, &self.redirect, &self.state)
                    });
                    let text = if result.is_ok() {
                        "Finishing sign-in. You can return to kYuutube."
                    } else {
                        "Sign-in was not completed. Return to kYuutube to try again."
                    };
                    let status = if result.is_ok() {
                        "200 OK"
                    } else {
                        "400 Bad Request"
                    };
                    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len());
                    match result {
                        Ok(code) => return Ok(code),
                        Err(error) if error == "Google sign-in was declined" => return Err(error),
                        Err(_) => continue, // Stray callbacks cannot terminate the legitimate attempt.
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50))
                }
                Err(_) => return Err("Local sign-in listener failed".into()),
            }
        }
        Err(if cancelled.load(Ordering::SeqCst) {
            "Sign-in cancelled"
        } else {
            "Sign-in timed out; please try again"
        }
        .into())
    }
}
fn read_callback(stream: &mut TcpStream) -> Result<Zeroizing<String>, String> {
    let mut bytes = Zeroizing::new(Vec::new());
    let mut block = [0; 1024];
    let deadline = Instant::now() + Duration::from_secs(1);
    while bytes.len() < 8192 {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("Callback read timed out")?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|_| "Callback read unavailable")?;
        let count = stream
            .read(&mut block)
            .map_err(|_| "Invalid callback request")?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&block[..count]);
        if bytes.len() > 8192 {
            return Err("Callback request too large".into());
        }
        if bytes.windows(4).any(|part| part == b"\r\n\r\n") {
            return String::from_utf8(bytes.to_vec())
                .map(Zeroizing::new)
                .map_err(|_| "Invalid callback encoding".into());
        }
    }
    Err("Callback headers incomplete or too large".into())
}
fn validate_callback(
    request: &str,
    redirect: &str,
    state: &str,
) -> Result<Zeroizing<String>, String> {
    let invalid = || "Invalid sign-in callback".to_string();
    let mut lines = request.split("\r\n");
    let parts: Vec<_> = lines.next().unwrap_or_default().split(' ').collect();
    if parts.len() != 3
        || parts[0] != "GET"
        || parts[2] != "HTTP/1.1"
        || !parts[1].starts_with('/')
        || parts[1].starts_with("//")
    {
        return Err(invalid());
    }
    let base = Url::parse(redirect).map_err(|_| invalid())?;
    let callback = base.join(parts[1]).map_err(|_| invalid())?;
    let hosts: Vec<_> = lines
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .collect();
    let expected_host = format!("127.0.0.1:{}", base.port().ok_or_else(invalid)?);
    if hosts.len() != 1
        || hosts[0].1.trim() != expected_host
        || callback.path() != base.path()
        || callback.origin() != base.origin()
        || callback.fragment().is_some()
    {
        return Err(invalid());
    }
    let fields: Vec<_> = callback.query_pairs().collect();
    let states: Vec<_> = fields.iter().filter(|(key, _)| key == "state").collect();
    if states.len() != 1 || !constant_time_equal(&states[0].1, state) {
        return Err(invalid());
    }
    if fields.iter().any(|(key, _)| key == "error") {
        return Err("Google sign-in was declined".into());
    }
    let codes: Vec<_> = fields.iter().filter(|(key, _)| key == "code").collect();
    if codes.len() != 1 || codes[0].1.is_empty() || codes[0].1.len() > 4096 {
        return Err(invalid());
    }
    Ok(Zeroizing::new(codes[0].1.to_string()))
}
fn constant_time_equal(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn open_browser(url: &str) -> Result<(), String> {
    webbrowser::open(url).map_err(|_| "Could not open the system browser".into())
}
#[cfg(any(target_os = "android", target_os = "ios"))]
fn open_browser(_url: &str) -> Result<(), String> {
    Err("System browser OAuth is not available on mobile; use in-app login".into())
}

const VISITOR_DATA_TTL: Duration = Duration::from_secs(25 * 60);

pub struct Account {
    app_client: Option<ClientConfig>,
    store: Box<dyn SecretStore>,
    http: Box<dyn Transport>,
    operation: Mutex<()>,
    session_io: Mutex<()>,
    access: Mutex<Option<AccessToken>>,
    verified_until: Mutex<Option<Instant>>,
    visitor_data: Mutex<Option<(String, Instant)>>,
    response_cache: Mutex<music::ResponseCache>,
    cancelled: AtomicBool,
}
impl Account {
    pub fn new(app_client: Option<ClientConfig>) -> Result<Self, String> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let store: Box<dyn SecretStore> = Box::new(OsStore);
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let store: Box<dyn SecretStore> = Box::new(MobilePlaceholderStore);
        Self::with_store(app_client, store)
    }
    pub fn with_store(
        app_client: Option<ClientConfig>,
        store: Box<dyn SecretStore>,
    ) -> Result<Self, String> {
        if let Some(config) = &app_client {
            config.validate()?;
        }
        Ok(Self::with(app_client, store, Box::new(GoogleHttp::new()?)))
    }
    fn with(
        app_client: Option<ClientConfig>,
        store: Box<dyn SecretStore>,
        http: Box<dyn Transport>,
    ) -> Self {
        Self {
            app_client,
            store,
            http,
            operation: Mutex::new(()),
            session_io: Mutex::new(()),
            access: Mutex::new(None),
            verified_until: Mutex::new(None),
            visitor_data: Mutex::new(None),
            response_cache: Mutex::new(music::ResponseCache::default()),
            cancelled: AtomicBool::new(false),
        }
    }
    pub fn prewarm_visitor_data(&self) {
        let _ = self.fetch_visitor_data(false);
    }

    pub(crate) fn fetch_visitor_data(&self, force_refresh: bool) -> Option<String> {
        if !force_refresh {
            if let Ok(guard) = self.visitor_data.lock() {
                if let Some((vd, expires)) = guard.as_ref() {
                    if *expires > Instant::now() {
                        return Some(vd.clone());
                    }
                }
            }
        }
        let body = serde_json::json!({
            "context": music::player_context_visionos(None),
        });
        let value = self.http.music_visitor_id(&body).ok()?;
        let vd = value["responseContext"]["visitorData"]
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 1024 && v.bytes().all(|b| b.is_ascii_graphic()))?
            .to_owned();
        if let Ok(mut guard) = self.visitor_data.lock() {
            *guard = Some((vd.clone(), Instant::now() + VISITOR_DATA_TTL));
        }
        Some(vd)
    }
    pub(crate) fn is_account_verified(&self) -> bool {
        self.verified_until
            .lock()
            .ok()
            .and_then(|guard| *guard)
            .is_some_and(|until| until > Instant::now())
    }
    pub(crate) fn mark_account_verified(&self) {
        if let Ok(mut guard) = self.verified_until.lock() {
            *guard = Some(Instant::now() + ACCOUNT_VERIFY_TTL);
        }
    }
    pub(crate) fn invalidate_verified_account(&self) {
        if let Ok(mut guard) = self.verified_until.lock() {
            *guard = None;
        }
    }
    pub(crate) fn invalidate_caches(&self) {
        self.invalidate_verified_account();
        if let Ok(mut guard) = self.visitor_data.lock() {
            *guard = None;
        }
        if let Ok(mut cache) = self.response_cache.lock() {
            cache.clear();
        }
    }
    pub fn status(&self) -> Result<AccountStatus, String> {
        if self.session_cookie()?.is_some() {
            return Ok(AccountStatus {
                available: true,
                has_session: true,
            });
        }
        // A publisher registration is supplied by the build, never by the user.
        // Old alpha credentials cannot silently enable an unprovisioned build.
        let Some(config) = &self.app_client else {
            return Ok(AccountStatus {
                available: false,
                has_session: false,
            });
        };
        let matches = self.saved_client_matches(config)?;
        Ok(AccountStatus {
            available: true,
            has_session: matches && self.store.read("refresh")?.is_some(),
        })
    }
    fn saved_client_matches(&self, config: &ClientConfig) -> Result<bool, String> {
        let Some(value) = self.store.read("client")? else {
            return Ok(false);
        };
        Ok(serde_json::from_str::<ClientConfig>(&value)
            .is_ok_and(|saved| saved.client_id == config.client_id))
    }
    fn publisher_client(&self) -> Result<&ClientConfig, String> {
        let config = self
            .app_client
            .as_ref()
            .ok_or("Sign-in is not available in this build")?;
        config.validate()?;
        Ok(config)
    }
    fn prepare_client(&self) -> Result<(), String> {
        let config = self.publisher_client()?;
        // A cancelled retry must preserve the current grant. A changed publisher
        // registration must never reuse another client's refresh credential.
        if !self.saved_client_matches(config)? {
            self.store.delete("refresh")?;
            *self
                .access
                .lock()
                .map_err(|_| "Account state unavailable")? = None;
            self.invalidate_caches();
        }
        let value = Zeroizing::new(
            serde_json::to_string(config).map_err(|_| "Invalid client configuration")?,
        );
        self.store.write("client", &value)?;
        if self.store.read("client")?.as_deref().map(|v| v.as_str()) != Some(value.as_str()) {
            return Err("OS credential store could not verify the saved client".into());
        }
        Ok(())
    }
    fn config(&self) -> Result<&ClientConfig, String> {
        let config = self.publisher_client()?;
        if !self.saved_client_matches(config)? {
            return Err("Sign in with Google first".into());
        }
        Ok(config)
    }
    pub fn sign_in(&self) -> Result<(), String> {
        let _operation = self
            .operation
            .try_lock()
            .map_err(|_| "An account operation is already running")?;
        self.cancelled.store(false, Ordering::SeqCst);
        self.prepare_client()?;
        let config = self.config()?;
        if cfg!(any(target_os = "android", target_os = "ios")) {
            return Err("System browser OAuth is not available on mobile; use in-app login".into());
        }
        let attempt = Attempt::new(config)?;
        open_browser(attempt.authorize.as_str())?;
        let code = attempt.wait(&self.cancelled, Duration::from_secs(300))?;
        let response = self.http.form(
            "token",
            &[
                ("client_id", &config.client_id),
                ("client_secret", &config.client_secret),
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &attempt.redirect),
                ("code_verifier", &attempt.verifier),
            ],
        )?;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("Sign-in cancelled".into());
        }
        self.finish_sign_in(response)
    }
    pub fn restore_session(&self) -> Result<(), String> {
        let _operation = self
            .operation
            .try_lock()
            .map_err(|_| "An account operation is already running")?;
        let has_cookie_session = self.session_cookie()?.is_some();
        // Saved credentials are not proof of a valid session. On restart, verify
        // the session with YouTube Music without ever deleting or overwriting stored
        // session cookies on transient network errors.
        match self.verify_music_account_fresh() {
            Ok(()) => Ok(()),
            Err(error) if has_cookie_session && !music::is_auth_rejection(&error) => {
                Err("Could not reach YouTube Music; check your connection".into())
            }
            Err(error) => Err(error),
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
    fn decode_token(value: Value, require_refresh: bool) -> Result<TokenResponse, String> {
        let response: TokenResponse =
            serde_json::from_value(value).map_err(|_| "Invalid Google token response")?;
        if !response.token_type.eq_ignore_ascii_case("bearer")
            || response.access_token.is_empty()
            || response.access_token.len() > 16384
            || response.expires_in <= 60
            || response.expires_in > 86400
            || response
                .scope
                .as_ref()
                .is_some_and(|scope| !scope.split_whitespace().any(|scope| scope == SCOPE))
        {
            return Err("Google did not grant the required YouTube read permission".into());
        }
        let refresh = response
            .refresh_token
            .as_ref()
            .filter(|value| !value.is_empty());
        if refresh.is_some_and(|value| value.len() > 2048) {
            return Err("Google refresh credential exceeded secure storage limit".into());
        }
        if require_refresh && refresh.is_none() {
            return Err("Google did not provide offline authorization; sign in again".into());
        }
        Ok(response)
    }
    fn save_token(&self, response: &TokenResponse) -> Result<(), String> {
        if let Some(refresh) = response
            .refresh_token
            .as_ref()
            .filter(|value| !value.is_empty())
        {
            self.store.write("refresh", refresh)?;
        }
        *self
            .access
            .lock()
            .map_err(|_| "Account state unavailable")? = Some(AccessToken {
            value: Zeroizing::new(response.access_token.clone()),
            expires: Instant::now() + Duration::from_secs(response.expires_in - 60),
        });
        Ok(())
    }
    fn accept_token(&self, value: Value, require_refresh: bool) -> Result<(), String> {
        self.save_token(&Self::decode_token(value, require_refresh)?)
    }
    fn finish_sign_in(&self, value: Value) -> Result<(), String> {
        let response = Self::decode_token(value, true)?;
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("Sign-in cancelled".into());
        }
        // Verify this new grant explicitly. Never let an older saved refresh
        // credential turn a failed new Music login into apparent success.
        let verified = self.verify_music_with_token(&response.access_token);
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("Sign-in cancelled".into());
        }
        verified?;
        self.save_token(&response)?;
        self.invalidate_caches();
        Ok(())
    }
    fn token(&self) -> Result<Zeroizing<String>, String> {
        if let Some(token) = self
            .access
            .lock()
            .map_err(|_| "Account state unavailable")?
            .as_ref()
            .filter(|token| token.expires > Instant::now())
        {
            return Ok(token.value.clone());
        }
        let config = self.config()?;
        let refresh = self
            .store
            .read("refresh")?
            .ok_or("Sign in with Google first")?;
        let result = self.http.form(
            "token",
            &[
                ("client_id", &config.client_id),
                ("client_secret", &config.client_secret),
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
            ],
        );
        match result {
            Ok(response) => self.accept_token(response, false)?,
            Err(error) => {
                if error.contains("revoked") {
                    self.store.delete("refresh")?;
                    *self
                        .access
                        .lock()
                        .map_err(|_| "Account state unavailable")? = None;
                    self.invalidate_caches();
                }
                return Err(error);
            }
        }
        self.access
            .lock()
            .map_err(|_| "Account state unavailable")?
            .as_ref()
            .map(|token| token.value.clone())
            .ok_or("No access credential available".into())
    }
    fn get_authorized(&self, resource: &str, query: &[(&str, &str)]) -> Result<Value, String> {
        let result = self.http.get(resource, &self.token()?, query);
        if result
            .as_ref()
            .is_err_and(|error| error.starts_with("YouTube rejected authorization"))
        {
            self.invalidate_verified_account();
            *self
                .access
                .lock()
                .map_err(|_| "Account state unavailable")? = None;
            // A single refresh retry handles server-side expiry without a retry loop.
            self.http.get(resource, &self.token()?, query)
        } else {
            result
        }
    }
    fn channel_inner(&self) -> Result<Channel, String> {
        let value = self.get_authorized("channels", &[("part", "snippet"), ("mine", "true")])?;
        let item = value["items"]
            .as_array()
            .and_then(|items| items.first())
            .ok_or("Google connected, but no YouTube channel was returned")?;
        Ok(Channel {
            id: text(item, "id")?,
            title: text(&item["snippet"], "title")?,
        })
    }
    pub fn channel(&self) -> Result<Channel, String> {
        self.channel_inner()
    }
    pub fn playlists(&self, next: Option<String>) -> Result<Page, String> {
        let next = next.unwrap_or_default();
        if next.len() > 1024 {
            return Err("Invalid page cursor".into());
        }
        let value = self.get_authorized(
            "playlists",
            &[
                ("part", "snippet"),
                ("mine", "true"),
                ("maxResults", "25"),
                ("pageToken", &next),
            ],
        )?;
        parse_page(value)
    }
    pub fn disconnect(&self) -> Result<(), String> {
        self.cancel();
        let _operation = self
            .operation
            .try_lock()
            .map_err(|_| "Wait for the cancelled operation to finish, then disconnect")?;
        self.forget_session()?;
        let refresh = self.store.read("refresh")?;
        let remote = refresh
            .as_ref()
            .map(|token| self.http.form("revoke", &[("token", token)]))
            .transpose();
        self.store.delete("refresh")?;
        *self
            .access
            .lock()
            .map_err(|_| "Account state unavailable")? = None;
        self.invalidate_caches();
        self.store.delete("client")?;
        if remote.is_err() {
            return Err("Local credentials removed. Google revocation failed; remove kYuutube access in your Google Account permissions".into());
        }
        Ok(())
    }
}
fn text(value: &Value, key: &str) -> Result<String, String> {
    let text = value[key]
        .as_str()
        .ok_or("YouTube returned incomplete metadata")?;
    if text.len() > 8192 {
        return Err("YouTube metadata exceeded the size limit".into());
    }
    Ok(text.to_owned())
}
fn parse_page(value: Value) -> Result<Page, String> {
    let items = value["items"]
        .as_array()
        .ok_or("YouTube returned an invalid playlist page")?;
    if items.len() > 25 {
        return Err("YouTube playlist page exceeded the item limit".into());
    }
    let items = items
        .iter()
        .map(|item| {
            Ok(Item {
                id: text(item, "id")?,
                title: text(&item["snippet"], "title")?,
                subtitle: text(&item["snippet"], "channelTitle")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let next_page = value["nextPageToken"].as_str().map(str::to_owned);
    if next_page.as_ref().is_some_and(|next| next.len() > 1024) {
        return Err("Invalid YouTube page cursor".into());
    }
    Ok(Page { items, next_page })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        collections::{HashMap, VecDeque},
        sync::Arc,
    };

    #[derive(Default)]
    struct MemoryStore(Mutex<HashMap<String, String>>);
    impl SecretStore for Arc<MemoryStore> {
        fn read(&self, name: &str) -> Result<Option<Zeroizing<String>>, String> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(name)
                .cloned()
                .map(Zeroizing::new))
        }
        fn write(&self, name: &str, value: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(name.into(), value.into());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), String> {
            self.0.lock().unwrap().remove(name);
            Ok(())
        }
    }
    #[derive(Default)]
    struct FakeHttp {
        forms: Mutex<VecDeque<Result<Value, String>>>,
        gets: Mutex<VecDeque<Result<Value, String>>>,
        visitor_ids: Mutex<VecDeque<Result<Value, String>>>,
        session_set_cookies: Mutex<VecDeque<Vec<String>>>,
        session_cookies_sent: Mutex<Vec<String>>,
        session_auths_sent: Mutex<Vec<String>>,
        calls: Mutex<Vec<String>>,
        bodies: Mutex<Vec<Value>>,
    }
    impl Transport for Arc<FakeHttp> {
        fn form(&self, endpoint: &str, _: &[(&str, &str)]) -> Result<Value, String> {
            self.calls.lock().unwrap().push(endpoint.into());
            self.forms
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected POST")
        }
        fn get(&self, resource: &str, _: &str, _: &[(&str, &str)]) -> Result<Value, String> {
            self.calls.lock().unwrap().push(resource.into());
            self.gets
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected GET")
        }
        fn music(&self, endpoint: &str, _: &str, body: &Value) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("music:{endpoint}"));
            self.bodies.lock().unwrap().push(body.clone());
            self.gets
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected Music POST")
        }
        fn music_session(
            &self,
            endpoint: &str,
            cookie: &str,
            authorization: &str,
            body: &Value,
        ) -> Result<SessionResponse, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("session:{endpoint}"));
            self.session_cookies_sent
                .lock()
                .unwrap()
                .push(cookie.to_owned());
            self.session_auths_sent
                .lock()
                .unwrap()
                .push(authorization.to_owned());
            self.bodies.lock().unwrap().push(body.clone());
            let set_cookies = self
                .session_set_cookies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_default()
                .into_iter()
                .map(Zeroizing::new)
                .collect();
            let body = self
                .gets
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected session request")?;
            Ok(SessionResponse { body, set_cookies })
        }
        fn music_anonymous(&self, endpoint: &str, body: &Value) -> Result<Value, String> {
            self.calls.lock().unwrap().push(format!("guest:{endpoint}"));
            self.bodies.lock().unwrap().push(body.clone());
            self.gets
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected anonymous request")
        }
        fn music_visitor_id(&self, _body: &Value) -> Result<Value, String> {
            self.calls.lock().unwrap().push("guest:visitor_id".into());
            self.visitor_ids
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err("Visitor ID unavailable".into()))
        }
    }
    fn config() -> ClientConfig {
        ClientConfig {
            client_id: "test.apps.googleusercontent.com".into(),
            client_secret: "test-secret".into(),
        }
    }
    fn fixture() -> (Account, Arc<MemoryStore>, Arc<FakeHttp>) {
        let store = Arc::new(MemoryStore::default());
        let http = Arc::new(FakeHttp::default());
        let account = Account::with(
            Some(config()),
            Box::new(store.clone()),
            Box::new(http.clone()),
        );
        account.prepare_client().unwrap();
        (account, store, http)
    }
    fn token(refresh: bool) -> Value {
        let mut token = json!({"access_token":"fake-access", "token_type":"Bearer", "expires_in":3600, "scope": SCOPE});
        if refresh {
            token["refresh_token"] = "fake-refresh".into();
        }
        token
    }
    fn request(path: &str) -> String {
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:54321\r\n\r\n")
    }
    #[test]
    fn pkce_matches_rfc7636_and_attempt_is_bound_to_loopback() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let a = Attempt::new(&config()).unwrap();
        let b = Attempt::new(&config()).unwrap();
        assert_ne!(*a.state, *b.state);
        assert_ne!(*a.verifier, *b.verifier);
        assert!(a.listener.local_addr().unwrap().ip().is_loopback());
        let fields: HashMap<_, _> = a.authorize.query_pairs().collect();
        assert_eq!(fields["code_challenge_method"], "S256");
        assert_eq!(fields["redirect_uri"], a.redirect);
        assert_eq!(fields["scope"], SCOPE);
    }
    #[test]
    fn callback_rejects_wrong_state_host_path_and_duplicate_parameters() {
        let redirect = "http://127.0.0.1:54321/oauth/callback";
        assert_eq!(
            *validate_callback(
                &request("/oauth/callback?state=correct&code=good"),
                redirect,
                "correct"
            )
            .unwrap(),
            "good"
        );
        for path in [
            "/oauth/callback?state=wrong&code=good",
            "/wrong?state=correct&code=good",
            "/oauth/callback?state=correct&state=correct&code=good",
            "/oauth/callback?state=correct&code=a&code=b",
            "//evil.invalid/oauth/callback?state=correct&code=good",
            "/oauth/callback?state=correct&code=",
        ] {
            assert!(
                validate_callback(&request(path), redirect, "correct").is_err(),
                "{path}"
            );
        }
        let hostile = request("/oauth/callback?state=correct&code=good")
            .replace("Host: 127.0.0.1:54321", "Host: evil.invalid");
        assert!(validate_callback(&hostile, redirect, "correct").is_err());
        assert_eq!(
            validate_callback(
                &request("/oauth/callback?state=correct&error=access_denied"),
                redirect,
                "correct"
            )
            .unwrap_err(),
            "Google sign-in was declined"
        );
    }
    #[test]
    fn real_loopback_receives_callback_and_cancel_and_timeout_are_bounded() {
        let attempt = Attempt::new(&config()).unwrap();
        let addr = attempt.listener.local_addr().unwrap();
        let state = attempt.state.to_string();
        let sender = thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            write!(stream, "GET /oauth/callback?state={state}&code=local-test HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with("HTTP/1.1 200"));
            assert!(!response.contains("local-test"));
        });
        assert_eq!(
            *attempt
                .wait(&AtomicBool::new(false), Duration::from_secs(2))
                .unwrap(),
            "local-test"
        );
        sender.join().unwrap();
        assert!(attempt
            .wait(&AtomicBool::new(true), Duration::from_secs(2))
            .unwrap_err()
            .contains("cancelled"));
        assert!(attempt
            .wait(&AtomicBool::new(false), Duration::from_millis(10))
            .unwrap_err()
            .contains("timed out"));
    }
    #[test]
    fn refresh_is_securely_persisted_but_access_token_is_only_in_memory() {
        let (account, store, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        assert_eq!(&**store.read("refresh").unwrap().unwrap(), "fake-refresh");
        assert!(!store
            .0
            .lock()
            .unwrap()
            .values()
            .any(|value| value.contains("fake-access")));
        assert_eq!(&*account.token().unwrap(), "fake-access");
        assert!(http.calls.lock().unwrap().is_empty());
        account.access.lock().unwrap().as_mut().unwrap().expires = Instant::now();
        http.forms.lock().unwrap().push_back(Ok(token(false)));
        assert_eq!(&*account.token().unwrap(), "fake-access");
        assert_eq!(&*http.calls.lock().unwrap(), &["token"]);
        assert!(account.status().unwrap().has_session);
    }
    #[test]
    fn revoked_refresh_clears_session_but_transient_network_error_preserves_it() {
        let (account, store, http) = fixture();
        store.write("refresh", "fake-refresh").unwrap();
        http.forms
            .lock()
            .unwrap()
            .push_back(Err("Could not reach Google".into()));
        assert!(account.token().is_err());
        assert!(store.read("refresh").unwrap().is_some());
        http.forms.lock().unwrap().push_back(Err(
            "Authorization expired or was revoked; sign in again".into(),
        ));
        assert!(account.token().is_err());
        assert!(store.read("refresh").unwrap().is_none());
    }
    #[test]
    fn invalid_token_or_missing_scope_is_not_persisted() {
        let (account, store, _) = fixture();
        for invalid in [
            json!({"access_token":"a","token_type":"Bearer","expires_in":3600,"scope":"email","refresh_token":"bad"}),
            json!({"access_token":"a","token_type":"Bearer","expires_in":0,"refresh_token":"bad"}),
            token(false),
        ] {
            assert!(account.accept_token(invalid, true).is_err());
            assert!(store.read("refresh").unwrap().is_none());
        }
    }
    #[test]
    fn changing_client_clears_old_grant_and_credentials_are_not_returned_to_ui() {
        let (account, store, _) = fixture();
        account.accept_token(token(true), true).unwrap();
        let changed = ClientConfig {
            client_id: "another.apps.googleusercontent.com".into(),
            client_secret: "another-secret".into(),
        };
        let account = Account::with(
            Some(changed),
            Box::new(store.clone()),
            Box::new(Arc::new(FakeHttp::default())),
        );
        assert!(!account.status().unwrap().has_session);
        account.prepare_client().unwrap();
        assert!(store.read("refresh").unwrap().is_none());
        assert!(account.access.lock().unwrap().is_none());
        let public = serde_json::to_string(&account.status().unwrap()).unwrap();
        assert!(!public.contains("test-secret") && !public.contains("fake-refresh"));
    }
    #[test]
    fn disconnect_removes_local_credentials_even_when_google_is_offline() {
        let (account, store, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        http.forms.lock().unwrap().push_back(Err("offline".into()));
        assert!(account
            .disconnect()
            .unwrap_err()
            .contains("Local credentials removed"));
        assert!(store.0.lock().unwrap().is_empty());
        assert!(account.status().unwrap().available);
        assert!(!account.status().unwrap().has_session);
        assert!(account.access.lock().unwrap().is_none());
    }
    #[test]
    fn empty_and_paginated_playlists_are_bounded() {
        assert!(parse_page(json!({"items":[]})).unwrap().items.is_empty());
        let page = parse_page(json!({"items":[{"id":"one","snippet":{"title":"Playlist","channelTitle":"Owner"}}],"nextPageToken":"cursor"})).unwrap();
        assert_eq!(page.next_page.as_deref(), Some("cursor"));
        assert_eq!(page.items[0].id, "one");
        assert!(parse_page(json!({"items":vec![json!({});26]})).is_err());
        assert!(parse_page(json!({"items":[{}]})).is_err());
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        http.gets.lock().unwrap().push_back(Ok(json!({"items":[]})));
        assert!(account.playlists(None).unwrap().items.is_empty());
        assert!(account.playlists(Some("x".repeat(1025))).is_err());
    }
    #[test]
    fn unauthorized_api_request_refreshes_once_and_retries() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        http.gets
            .lock()
            .unwrap()
            .push_back(Err("YouTube rejected authorization; sign in again".into()));
        http.forms.lock().unwrap().push_back(Ok(token(false)));
        http.gets.lock().unwrap().push_back(Ok(
            json!({"items":[{"id":"channel", "snippet":{"title":"Test channel"}}]}),
        ));
        assert_eq!(account.channel().unwrap().title, "Test channel");
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["channels", "token", "channels"]
        );
    }
    #[test]
    fn unavailable_store_fails_closed_before_any_network_or_browser_login() {
        struct LockedStore;
        impl SecretStore for LockedStore {
            fn read(&self, _: &str) -> Result<Option<Zeroizing<String>>, String> {
                Err("locked".into())
            }
            fn write(&self, _: &str, _: &str) -> Result<(), String> {
                Err("locked".into())
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                Err("locked".into())
            }
        }
        let http = Arc::new(FakeHttp::default());
        let account = Account::with(
            Some(config()),
            Box::new(LockedStore),
            Box::new(http.clone()),
        );
        assert!(account.prepare_client().is_err());
        assert!(account.sign_in().is_err());
        assert!(http.calls.lock().unwrap().is_empty());
    }
    #[test]
    fn http_errors_are_redacted_and_response_size_is_bounded() {
        fn response(status: &str, body: String) -> Response {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let status = status.to_string();
            thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let _ = read_callback(&mut stream);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
            Client::builder()
                .no_proxy()
                .build()
                .unwrap()
                .get(format!("http://{address}/test"))
                .send()
                .unwrap()
        }
        let error = response_json(response(
            "400 Bad Request",
            json!({"error":"invalid_grant", "error_description":"SECRET_MUST_NOT_LEAK"})
                .to_string(),
        ))
        .unwrap_err();
        assert!(error.contains("revoked") && !error.contains("SECRET_MUST_NOT_LEAK"));
        // Real YouTube Music browse payloads commonly exceed 1 MiB (1.5-4 MiB) and must succeed.
        let large_ok = format!(r#"{{"padding":"{}"}}"#, "x".repeat(2 * 1024 * 1024));
        assert!(response_json(response("200 OK", large_ok)).is_ok());
        assert!(
            response_json(response("200 OK", "a".repeat(MAX_BODY as usize + 1)))
                .unwrap_err()
                .contains("size limit")
        );
        assert_eq!(
            response_json(response("200 OK", String::new())).unwrap(),
            Value::Null
        );
    }
    #[test]
    fn missing_publisher_registration_never_uses_old_user_configuration() {
        let (_, store, http) = fixture();
        store.write("refresh", "old-alpha-grant").unwrap();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));
        let status = account.status().unwrap();
        assert!(!status.available && !status.has_session);
        assert!(account.sign_in().unwrap_err().contains("this build"));
        assert!(account.token().is_err());
        assert!(http.calls.lock().unwrap().is_empty());
    }
    #[test]
    fn repeated_sign_in_setup_preserves_a_grant_for_the_same_publisher() {
        let (account, store, _) = fixture();
        account.accept_token(token(true), true).unwrap();
        account.prepare_client().unwrap();
        assert_eq!(&**store.read("refresh").unwrap().unwrap(), "fake-refresh");
        assert!(account.status().unwrap().has_session);
        assert!(account.access.lock().unwrap().is_some());
    }
    #[test]
    fn restoring_a_saved_session_verifies_google_before_reusing_it() {
        let (account, store, http) = fixture();
        store.write("refresh", "saved-grant").unwrap();
        http.forms.lock().unwrap().push_back(Ok(token(false)));
        for _ in 0..2 {
            http.gets
                .lock()
                .unwrap()
                .push_back(Ok(music::tests::account_response()));
        }
        account.restore_session().unwrap();
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["token", "music:account/account_menu"]
        );
        account.restore_session().unwrap();
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "token",
                "music:account/account_menu",
                "music:account/account_menu"
            ]
        );
    }
    #[test]
    fn another_publishers_grant_is_never_refreshed() {
        let (_, store, http) = fixture();
        store.write("refresh", "other-grant").unwrap();
        let changed = ClientConfig {
            client_id: "other.apps.googleusercontent.com".into(),
            client_secret: "other-secret".into(),
        };
        let account = Account::with(Some(changed), Box::new(store), Box::new(http.clone()));
        assert!(!account.status().unwrap().has_session);
        assert!(account.restore_session().is_err());
        assert!(http.calls.lock().unwrap().is_empty());
    }
    #[test]
    fn google_authorization_alone_does_not_verify_music_login() {
        let (account, store, http) = fixture();
        store.write("refresh", "saved-grant").unwrap();
        http.forms.lock().unwrap().push_back(Ok(token(false)));
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(serde_json::json!({"actions":[]})));
        assert!(account.restore_session().is_err());
    }
    #[test]
    fn music_search_and_resolution_refuse_anonymous_account_responses() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        for _ in 0..2 {
            http.gets
                .lock()
                .unwrap()
                .push_back(Ok(serde_json::json!({"actions":[]})));
        }
        assert!(account.search_music("song".into()).is_err());
        assert!(account.resolve_music_stream("abcdefghijk".into()).is_err());
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["music:account/account_menu", "music:account/account_menu"]
        );
    }
    #[test]
    fn music_api_retries_authorization_once_with_a_refreshed_token() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        http.gets
            .lock()
            .unwrap()
            .push_back(Err("YouTube rejected authorization; sign in again".into()));
        http.forms.lock().unwrap().push_back(Ok(token(false)));
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(serde_json::json!({"contents":[]})));
        assert!(account.search_music("song".into()).unwrap().is_empty());
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "music:account/account_menu",
                "token",
                "music:account/account_menu",
                "music:search"
            ]
        );
    }
    #[test]
    fn invalid_music_input_never_reaches_the_network() {
        let (account, _, http) = fixture();
        assert!(account.search_music(" ".into()).is_err());
        assert!(account.search_music("x".repeat(201)).is_err());
        assert!(account
            .resolve_music_stream("https://example.invalid".into())
            .is_err());
        assert!(http.calls.lock().unwrap().is_empty());
    }
    #[test]
    fn failed_music_verification_does_not_replace_a_previous_grant() {
        let (account, store, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        let mut next = token(true);
        next["refresh_token"] = "unverified-refresh".into();
        next["access_token"] = "unverified-access".into();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(serde_json::json!({"actions":[]})));
        assert!(account.finish_sign_in(next).is_err());
        assert_eq!(&**store.read("refresh").unwrap().unwrap(), "fake-refresh");
        assert_eq!(&*account.token().unwrap(), "fake-access");
    }
    #[test]
    fn cancelled_login_does_not_persist_new_credentials() {
        let (account, store, http) = fixture();
        account.cancel();
        assert!(account.finish_sign_in(token(true)).is_err());
        assert!(store.read("refresh").unwrap().is_none());
        assert!(http.calls.lock().unwrap().is_empty());
    }
    #[test]
    fn a_new_grant_is_saved_only_after_music_account_verification() {
        let (account, store, http) = fixture();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account.finish_sign_in(token(true)).unwrap();
        assert_eq!(&**store.read("refresh").unwrap().unwrap(), "fake-refresh");
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["music:account/account_menu"]
        );
    }
    #[test]
    fn native_session_is_verified_and_chunked_in_secure_store() {
        let (account, store, http) = fixture();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        let cookie = format!("SAPISID=fixture; other={}", "x".repeat(5000));
        account.save_music_session(cookie.clone()).unwrap();
        assert_eq!(account.session_cookie().unwrap().unwrap().as_str(), cookie);
        assert!(store.0.lock().unwrap().values().all(|v| v.len() <= 1024));
        assert!(account.status().unwrap().has_session);
        account.forget_session().unwrap();
        assert!(account.session_cookie().unwrap().is_none());
    }
    #[test]
    fn session_search_uses_native_cookie_auth_without_oauth_registration() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));
        for response in [
            music::tests::account_response(),
            music::tests::account_response(),
            serde_json::json!({"contents":[]}),
        ] {
            http.gets.lock().unwrap().push_back(Ok(response));
        }
        account
            .save_music_session("SAPISID=fixture".into())
            .unwrap();
        assert!(account.search_music("song".into()).unwrap().is_empty());
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "session:account/account_menu",
                "session:account/account_menu",
                "session:search"
            ]
        );
    }
    #[test]
    fn rejected_login_does_not_replace_an_existing_session() {
        let (account, _, http) = fixture();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account.save_music_session("SAPISID=first".into()).unwrap();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(serde_json::json!({"actions":[]})));
        assert!(account
            .save_music_session("SAPISID=rejected".into())
            .is_err());
        assert_eq!(
            account.session_cookie().unwrap().unwrap().as_str(),
            "SAPISID=first"
        );
    }
    #[test]
    fn invalid_publisher_configuration_is_rejected() {
        let invalid = ClientConfig {
            client_id: "invalid".into(),
            client_secret: "invalid".into(),
        };
        assert!(Account::new(Some(invalid)).is_err());
    }
    #[test]
    fn busy_account_rejects_overlapping_auth_lifecycle_but_allows_concurrent_reads() {
        let (account, _, http) = fixture();
        let _guard = account.operation.lock().unwrap();
        // Mutating auth lifecycle operations reject overlap
        assert!(account.sign_in().is_err());
        assert!(account.save_music_session("SAPISID=fixture".into()).is_err());
        assert!(account.restore_session().is_err());
        assert!(account.disconnect().is_err());

        // Read-only Music API methods NEVER fail with "An account operation is already running"
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        assert!(account.browse_home().is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        assert!(account.browse_explore().is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({
            "header": {"musicDetailHeaderRenderer": {"title": {"runs": [{"text": "Album"}]}}},
            "contents": []
        })));
        assert!(account.browse_album("MPREb_test".into()).is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({
            "header": {"musicVisualHeaderRenderer": {"title": {"runs": [{"text": "Artist"}]}}},
            "contents": []
        })));
        assert!(account.browse_artist("UCtest1234".into()).is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        assert!(account.get_related("abcdefghijk".into()).is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        assert!(account.search_music("synth".into()).is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        assert!(account
            .search_music_filtered("synth".into(), SearchFilter::Albums)
            .is_ok());
        http.gets.lock().unwrap().push_back(Ok(json!({"tabs": []})));
        let lyrics_err = account.get_lyrics("abcdefghijk".into()).unwrap_err();
        assert!(!lyrics_err.contains("already running"));
        let lib_err = account.get_library("likes").unwrap_err();
        assert!(!lib_err.contains("already running"));
    }
    #[test]
    fn google_http_rejects_unlisted_music_endpoints() {
        let client = GoogleHttp::new().unwrap();
        for bad in ["../secret", "guide", "feedback", "https://evil.example"] {
            assert_eq!(
                client.music(bad, "tok", &json!({})).unwrap_err(),
                "Unsupported Music endpoint"
            );
            assert_eq!(
                client
                    .music_session(bad, "SAPISID=x", "SAPISIDHASH 1_a", &json!({}))
                    .unwrap_err(),
                "Unsupported Music endpoint"
            );
            assert_eq!(
                client.music_anonymous(bad, &json!({})).unwrap_err(),
                "Unsupported Music endpoint"
            );
        }
        assert_eq!(
            client
                .music_anonymous("account/account_menu", &json!({}))
                .unwrap_err(),
            "Unsupported Music endpoint"
        );
    }
    #[test]
    fn filtered_search_sends_filter_params_and_validates_inputs() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();
        assert!(account
            .search_music_filtered("   ".into(), SearchFilter::Albums)
            .is_err());
        assert!(http.calls.lock().unwrap().is_empty());

        // First authenticated call verifies account once; subsequent calls reuse the TTL cache
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        for (filter, expected_param, response) in [
            (
                SearchFilter::Songs,
                "EgWKAQIIAWoMEA4QChADEAQQCRAF",
                json!({"contents":[{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"song1234567"},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Song Title"}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Song Artist"}]}}}]}}]}),
            ),
            (
                SearchFilter::Albums,
                "EgWKAQIYAWoMEA4QChADEAQQCRAF",
                json!({"contents":[{"musicResponsiveListItemRenderer":{"navigationEndpoint":{"browseEndpoint":{"browseId":"MPREb_album01"}},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Album Title"}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Album Artist"}]}}}]}}]}),
            ),
            (
                SearchFilter::Artists,
                "EgWKAQIgAWoMEA4QChADEAQQCRAF",
                json!({"contents":[{"musicResponsiveListItemRenderer":{"navigationEndpoint":{"browseEndpoint":{"browseId":"UCartist00001"}},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Artist Name"}]}}}]}}]}),
            ),
            (
                SearchFilter::Playlists,
                "EgWKAQIoAWoMEA4QChADEAQQCRAF",
                json!({"contents":[{"musicResponsiveListItemRenderer":{"navigationEndpoint":{"browseEndpoint":{"browseId":"VLPLplaylist01"}},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Chill Mix"}]}}}]}}]}),
            ),
            (
                SearchFilter::Videos,
                "EgWKAQIQAWoMEA4QChADEAQQCRAF",
                json!({"contents":[{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"vid12345678"},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Live Video"}]}}}]}}]}),
            ),
        ] {
            http.gets.lock().unwrap().push_back(Ok(response));
            let items = account
                .search_music_filtered("synthwave".into(), filter)
                .unwrap();
            assert_eq!(items.len(), 1);
            let last_body = http.bodies.lock().unwrap().last().unwrap().clone();
            assert_eq!(last_body["params"], expected_param);
            assert_eq!(last_body["query"], "synthwave");
        }
    }
    #[test]
    fn browse_home_explore_album_and_artist_work_and_validate_ids() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();

        // Invalid browse IDs never touch the network
        assert!(account.browse_album("../bad".into()).is_err());
        assert!(account.browse_artist("https://evil.example".into()).is_err());
        assert!(http.calls.lock().unwrap().is_empty());

        // Home
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.gets.lock().unwrap().push_back(Ok(json!({
            "contents": [{
                "musicCarouselShelfRenderer": {
                    "header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Quick picks"}]}}},
                    "contents": [{
                        "musicTwoRowItemRenderer": {
                            "title": {"runs": [{"text": "Nightcall"}]},
                            "subtitle": {"runs": [{"text": "Kavinsky"}]},
                            "navigationEndpoint": {"watchEndpoint": {"videoId": "abcdefghijk"}},
                            "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                                {"url": "https://lh3.googleusercontent.com/nightcall", "width": 544}
                            ]}}}
                        }
                    }]
                }
            }]
        })));
        let home = account.browse_home().unwrap();
        assert_eq!(home.sections.len(), 1);
        assert_eq!(home.sections[0].title, "Quick picks");
        assert_eq!(
            http.bodies.lock().unwrap().last().unwrap()["browseId"],
            "FEmusic_home"
        );

        // Explore (reuses verified account TTL cache)
        http.gets.lock().unwrap().push_back(Ok(json!({
            "contents": [{
                "musicGridRenderer": {
                    "header": {"gridHeaderRenderer": {"title": {"runs": [{"text": "Moods & genres"}]}}},
                    "items": [{
                        "musicNavigationButtonRenderer": {
                            "buttonText": {"runs": [{"text": "Focus"}]},
                            "clickCommand": {"browseEndpoint": {"browseId": "FEmusic_moods_and_genres_category"}}
                        }
                    }]
                }
            }]
        })));
        let explore = account.browse_explore().unwrap();
        assert_eq!(explore.sections[0].title, "Moods & genres");
        assert_eq!(explore.sections[0].items[0].title, "Focus");
        assert_eq!(
            http.bodies.lock().unwrap().last().unwrap()["browseId"],
            "FEmusic_explore"
        );

        // Album
        http.gets.lock().unwrap().push_back(Ok(json!({
            "header": {
                "musicDetailHeaderRenderer": {
                    "title": {"runs": [{"text": "OutRun"}]},
                    "subtitle": {"runs": [{"text": "Album"}, {"text": " • "}, {"text": "Kavinsky"}, {"text": " • "}, {"text": "2013"}]}
                }
            },
            "contents": [{
                "musicResponsiveListItemRenderer": {
                    "playlistItemData": {"videoId": "abcdefghijk"},
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Prelude"}]}}}
                    ]
                }
            }]
        })));
        let album = account.browse_album("MPREb_outrun".into()).unwrap();
        assert_eq!(album.title, "OutRun");
        assert_eq!(album.year.as_deref(), Some("2013"));
        assert_eq!(album.tracks.len(), 1);

        // Playlist browse normalizes bare PL.../LM IDs to VL... for InnerTube browse
        http.gets.lock().unwrap().push_back(Ok(json!({
            "header": {
                "musicResponsiveHeaderRenderer": {
                    "title": {"runs": [{"text": "Road Trip"}]}
                }
            },
            "contents": [{
                "musicPlaylistShelfRenderer": {
                    "contents": [{
                        "musicResponsiveListItemRenderer": {
                            "playlistItemData": {"videoId": "road0000001"},
                            "flexColumns": [
                                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Drive"}]}}}
                            ]
                        }
                    }]
                }
            }]
        })));
        let playlist = account.browse_album("PLroadtrip123".into()).unwrap();
        assert_eq!(playlist.id, "PLroadtrip123");
        assert_eq!(playlist.title, "Road Trip");
        assert_eq!(playlist.tracks.len(), 1);
        assert_eq!(
            http.bodies.lock().unwrap().last().unwrap()["browseId"],
            "VLPLroadtrip123"
        );

        // Artist
        http.gets.lock().unwrap().push_back(Ok(json!({
            "header": {
                "musicVisualHeaderRenderer": {
                    "title": {"runs": [{"text": "Kavinsky"}]},
                    "description": {"runs": [{"text": "French synthwave producer."}]}
                }
            },
            "contents": []
        })));
        let artist = account.browse_artist("UCkavinsky001".into()).unwrap();
        assert_eq!(artist.name, "Kavinsky");
        assert_eq!(artist.description, "French synthwave producer.");
    }
    #[test]
    fn related_and_lyrics_use_next_and_browse_endpoints_securely() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();

        assert!(account.get_related("invalid".into()).is_err());
        assert!(account.get_lyrics("invalid".into()).is_err());
        assert!(http.calls.lock().unwrap().is_empty());

        // Related excludes the seed videoId and parses playlistPanelVideoRenderer
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.gets.lock().unwrap().push_back(Ok(json!({
            "contents": {
                "playlistPanelRenderer": {
                    "contents": [
                        {"playlistPanelVideoRenderer": {"videoId": "seed1234567", "title": {"runs": [{"text": "Seed Track"}]}, "shortBylineText": {"runs": [{"text": "Seed Artist"}]}}},
                        {"playlistPanelVideoRenderer": {"videoId": "rel12345678", "title": {"runs": [{"text": "Related Track"}]}, "shortBylineText": {"runs": [{"text": "Next Artist"}]}, "lengthText": {"runs": [{"text": "3:42"}]}, "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/rel12345678/hqdefault.jpg", "width": 480}]}}}
                    ]
                }
            }
        })));
        let related = account.get_related("seed1234567".into()).unwrap();
        assert_eq!(related.len(), 1);
        assert_eq!(related[0].id, "rel12345678");
        assert_eq!(related[0].artist, "Next Artist");
        assert_eq!(related[0].duration_text.as_deref(), Some("3:42"));

        // Lyrics two-step: next -> browse (reuses verified account TTL cache)
        http.gets.lock().unwrap().push_back(Ok(json!({
            "tabs": [
                {"tabRenderer": {"title": "Lyrics", "endpoint": {"browseEndpoint": {"browseId": "MPLYt_12345"}}}}
            ]
        })));
        http.gets.lock().unwrap().push_back(Ok(json!({
            "contents": {
                "timedLyricsModel": {
                    "sourceMessage": "Source: Musixmatch",
                    "timedLyricsData": [
                        {"lyricLine": "Hello world", "cueRange": {"startTimeMilliseconds": "500"}}
                    ]
                }
            }
        })));
        let lyrics = account.get_lyrics("seed1234567".into()).unwrap();
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines[0].start_ms, Some(500));
        assert_eq!(lyrics.source, "Musixmatch");

        // Missing/unselectable lyrics tab fails without calling browse
        http.calls.lock().unwrap().clear();
        http.gets.lock().unwrap().push_back(Ok(json!({
            "tabs": [
                {"tabRenderer": {"title": "Lyrics", "unselectable": true, "endpoint": {"browseEndpoint": {"browseId": "MPLYt_blocked"}}}}
            ]
        })));
        assert!(account.get_lyrics("nolyrics123".into()).is_err());
        assert_eq!(&*http.calls.lock().unwrap(), &["music:next"]);
    }
    #[test]
    fn library_supports_all_four_sections_and_rejects_unknown_sections() {
        let (account, _, http) = fixture();
        account.accept_token(token(true), true).unwrap();

        assert!(account.get_library("unknown").is_err());
        assert!(account.get_library("../etc").is_err());
        assert!(http.calls.lock().unwrap().is_empty());

        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        for (section, expected_browse_id) in [
            ("likes", "FEmusic_liked_videos"),
            ("playlists", "FEmusic_liked_playlists"),
            ("uploads", "FEmusic_library_privately_owned_tracks"),
            ("podcasts", "FEmusic_library_non_music_audio_list"),
        ] {
            http.gets.lock().unwrap().push_back(Ok(json!({
                "contents": [
                    {"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": "lib00000001"}, "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Saved Track"}]}}}]}},
                    {"musicTwoRowItemRenderer": {"title": {"runs": [{"text": "Saved Collection"}]}, "subtitle": {"runs": [{"text": "Owner"}]}, "navigationEndpoint": {"browseEndpoint": {"browseId": "VLPLsaved0001"}}}}
                ]
            })));
            let result = account.get_library(section).unwrap();
            assert_eq!(result.section, section);
            assert_eq!(result.tracks.len(), 1);
            assert_eq!(result.collections.len(), 1);
            if section == "podcasts" {
                assert_eq!(result.collections[0].kind, "podcast");
            }
            assert_eq!(
                http.bodies.lock().unwrap().last().unwrap()["browseId"],
                expected_browse_id
            );
        }
    }
    #[test]
    fn resolve_music_stream_with_quality_uses_session_and_respects_quality() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account
            .save_music_session("SAPISID=fixture".into())
            .unwrap();

        let expiry = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;
        let player_resp = json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"videoId": "abcdefghijk", "title": "Fixture", "author": "Artist"},
            "streamingData": {
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=opus", "bitrate": 64000, "url": format!("https://r1.googlevideo.com/videoplayback?itag=249&expire={expiry}")},
                    {"mimeType": "audio/webm; codecs=opus", "bitrate": 160000, "url": format!("https://r1.googlevideo.com/videoplayback?itag=251&expire={expiry}")}
                ]
            }
        });
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.visitor_ids.lock().unwrap().push_back(Ok(json!({
            "responseContext": {"visitorData": "session-vd-01"}
        })));
        http.gets.lock().unwrap().push_back(Ok(player_resp));
        let stream = account
            .resolve_music_stream_with_quality("abcdefghijk".into(), AudioQuality::Low)
            .unwrap();
        assert_eq!(stream.track.title, "Fixture");
        assert_eq!(stream.media.user_agent(), Some(music::VISIONOS_UA));
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "session:account/account_menu",
                "session:account/account_menu",
                "guest:visitor_id",
                "guest:player"
            ]
        );
        let bodies = http.bodies.lock().unwrap();
        let last_body = bodies.last().unwrap();
        assert_eq!(last_body["context"]["client"]["clientName"], "VISIONOS");
        assert_eq!(last_body["context"]["client"]["visitorData"], "session-vd-01");
        assert_eq!(last_body["cpn"].as_str().map(str::len), Some(16));
    }
    #[test]
    fn guest_mode_supports_search_browse_related_lyrics_and_stream_without_sign_in() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));
        assert!(!account.status().unwrap().has_session);

        // Library still requires sign-in in guest mode
        let lib_err = account.get_library("likes").unwrap_err();
        assert!(lib_err.contains("Sign in"));
        assert!(http.calls.lock().unwrap().is_empty());

        // Search (songs + filtered)
        http.gets.lock().unwrap().push_back(Ok(json!({
            "contents": [{
                "musicResponsiveListItemRenderer": {
                    "playlistItemData": {"videoId": "guest123456"},
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Guest Song"}]}}},
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Guest Artist"}]}}}
                    ]
                }
            }]
        })));
        let tracks = account.search_music("lofi".into()).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, "guest123456");

        // Browse home & explore
        http.gets.lock().unwrap().push_back(Ok(json!({
            "contents": [{
                "musicCarouselShelfRenderer": {
                    "header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Trending"}]}}},
                    "contents": [{
                        "musicTwoRowItemRenderer": {
                            "title": {"runs": [{"text": "Guest Pick"}]},
                            "subtitle": {"runs": [{"text": "Artist"}]},
                            "navigationEndpoint": {"watchEndpoint": {"videoId": "guest123456"}}
                        }
                    }]
                }
            }]
        })));
        let home = account.browse_home().unwrap();
        assert_eq!(home.sections.len(), 1);

        // Stream resolution uses VISIONOS (with visitorData) first, then ANDROID_VR, then TVHTML5,
        // then TVHTML5_SIMPLY_EMBEDDED_PLAYER, then IOS.
        let expiry = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;
        http.visitor_ids.lock().unwrap().push_back(Ok(json!({
            "responseContext": {"visitorData": "fixture-visitor-data-123"}
        })));
        for _ in 0..4 {
            http.gets.lock().unwrap().push_back(Ok(json!({
                "playabilityStatus": {"status": "UNPLAYABLE"}
            })));
        }
        http.gets.lock().unwrap().push_back(Ok(json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"videoId": "guest123456", "title": "Guest Song", "author": "Guest Artist"},
            "streamingData": {
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=opus", "bitrate": 128000, "url": format!("https://r1.googlevideo.com/videoplayback?itag=251&expire={expiry}")}
                ]
            }
        })));
        let stream = account
            .resolve_music_stream_with_quality("guest123456".into(), AudioQuality::High)
            .unwrap();
        assert_eq!(stream.track.title, "Guest Song");
        assert_eq!(stream.media.user_agent(), Some(music::IOS_UA));

        // Verify calls used anonymous guest transport and VISIONOS -> ANDROID_VR -> TVHTML5 -> TVHTML5_SIMPLY_EMBEDDED_PLAYER -> IOS
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "guest:search",
                "guest:browse",
                "guest:visitor_id",
                "guest:player",
                "guest:visitor_id",
                "guest:player",
                "guest:player",
                "guest:player",
                "guest:player"
            ]
        );
        let bodies = http.bodies.lock().unwrap();
        assert_eq!(bodies[2]["context"]["client"]["clientName"], "VISIONOS");
        assert_eq!(
            bodies[2]["context"]["client"]["visitorData"],
            "fixture-visitor-data-123"
        );
        assert_eq!(bodies[3]["context"]["client"]["clientName"], "ANDROID_VR");
        assert_eq!(
            bodies[3]["context"]["client"]["visitorData"],
            "fixture-visitor-data-123"
        );
        assert_eq!(bodies[4]["context"]["client"]["clientName"], "TVHTML5");
        assert_eq!(
            bodies[5]["context"]["client"]["clientName"],
            "TVHTML5_SIMPLY_EMBEDDED_PLAYER"
        );
        assert_eq!(bodies[6]["context"]["client"]["clientName"], "IOS");
    }
    #[test]
    fn signed_in_prefers_direct_clients_rotates_on_attempt_and_never_bypasses_drm() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));
        let expiry = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 3600;

        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account
            .save_music_session("SAPISID=fixture".into())
            .unwrap();
        http.calls.lock().unwrap().clear();

        // 1) Signed-in attempt 0 starts with direct VISIONOS (NOT un-descrambled WEB_REMIX!).
        //    When stale visitorData gets LOGIN_REQUIRED, it refreshes visitor_id once and succeeds.
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.visitor_ids.lock().unwrap().push_back(Ok(json!({
            "responseContext": {"visitorData": "stale-vd"}
        })));
        http.visitor_ids.lock().unwrap().push_back(Ok(json!({
            "responseContext": {"visitorData": "fresh-vd"}
        })));
        http.gets.lock().unwrap().push_back(Ok(json!({
            "playabilityStatus": {"status": "LOGIN_REQUIRED"}
        })));
        http.gets.lock().unwrap().push_back(Ok(json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"videoId": "auth1234567", "title": "Art Track", "author": "Artist"},
            "streamingData": {
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=opus", "bitrate": 128000, "url": format!("https://r1.googlevideo.com/videoplayback?itag=251&expire={expiry}")}
                ]
            }
        })));
        let vis_stream = account
            .resolve_music_stream_with_quality("auth1234567".into(), AudioQuality::High)
            .unwrap();
        assert_eq!(vis_stream.track.title, "Art Track");
        assert_eq!(vis_stream.media.user_agent(), Some(music::VISIONOS_UA));
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "session:account/account_menu",
                "guest:visitor_id",
                "guest:player",
                "guest:visitor_id",
                "guest:player"
            ]
        );
        {
            let bodies = http.bodies.lock().unwrap();
            let n = bodies.len();
            assert_eq!(bodies[n - 2]["context"]["client"]["clientName"], "VISIONOS");
            assert_eq!(bodies[n - 2]["context"]["client"]["visitorData"], "stale-vd");
            assert_eq!(bodies[n - 1]["context"]["client"]["visitorData"], "fresh-vd");
        }

        // 2) Client rotation: attempt 2 rotates directly to authenticated TVHTML5 (skipping
        //    attempt 0/1 VISIONOS clients) with www.youtube.com SAPISIDHASH origin!
        http.calls.lock().unwrap().clear();
        http.visitor_ids.lock().unwrap().push_back(Ok(json!({
            "responseContext": {"visitorData": "rotated-vd"}
        })));
        http.gets.lock().unwrap().push_back(Ok(json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"videoId": "auth2345678", "title": "Art Track 2", "author": "Artist"},
            "streamingData": {
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=opus", "bitrate": 128000, "url": format!("https://r1.googlevideo.com/videoplayback?itag=251&expire={expiry}")}
                ]
            }
        })));
        let tv_stream = account
            .resolve_music_stream_attempt("auth2345678".into(), AudioQuality::High, 2)
            .unwrap();
        assert_eq!(tv_stream.track.title, "Art Track 2");
        assert_eq!(tv_stream.media.user_agent(), Some(music::TVHTML5_UA));
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["guest:visitor_id", "session:player"]
        );
        {
            let bodies = http.bodies.lock().unwrap();
            assert_eq!(
                bodies.last().unwrap()["context"]["client"]["clientName"],
                "TVHTML5"
            );
            let auths = http.session_auths_sent.lock().unwrap();
            assert_ne!(auths[auths.len() - 2], auths[auths.len() - 1]);
        }

        // 3) DRM licenseInfos must NEVER be bypassed
        http.calls.lock().unwrap().clear();
        http.gets.lock().unwrap().push_back(Ok(json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"videoId": "drm12345678", "title": "DRM Track", "author": "Artist"},
            "streamingData": {
                "licenseInfos": [{}],
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=opus", "bitrate": 128000, "url": format!("https://r1.googlevideo.com/videoplayback?itag=251&expire={expiry}")}
                ]
            }
        })));
        let err = account
            .resolve_music_stream_with_quality("drm12345678".into(), AudioQuality::High)
            .err()
            .expect("Expected DRM rejection");
        assert!(err.contains("protected player"));
        assert_eq!(&*http.calls.lock().unwrap(), &["guest:player"]);
    }
    #[test]
    fn set_cookie_rotation_merges_and_persists_atomically_across_requests() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store.clone()), Box::new(http.clone()));
        let initial_cookie =
            "SAPISID=fixture; __Secure-1PAPISID=one_p; __Secure-3PAPISID=three_p; SIDCC=v1; __Secure-1PSIDTS=ts1";

        // Initial sign-in rotates SIDCC via Set-Cookie
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.session_set_cookies.lock().unwrap().push_back(vec![
            "SIDCC=v2; Path=/; Domain=.youtube.com; Secure; HttpOnly".into(),
        ]);
        account
            .save_music_session(initial_cookie.into())
            .unwrap();

        let after_save = account.session_cookie().unwrap().unwrap();
        assert!(after_save.contains("SIDCC=v2"));
        assert!(after_save.contains("__Secure-1PSIDTS=ts1"));

        // Verify multi-hash Authorization header was sent
        let auths = http.session_auths_sent.lock().unwrap();
        assert!(auths[0].contains("SAPISIDHASH "));
        assert!(auths[0].contains("SAPISID1PHASH "));
        assert!(auths[0].contains("SAPISID3PHASH "));
        drop(auths);

        // Next request rotates __Secure-1PSIDTS and adds __Secure-3PSIDCC
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.session_set_cookies.lock().unwrap().push_back(vec![
            "__Secure-1PSIDTS=ts2; Path=/; Secure".into(),
            "__Secure-3PSIDCC=cc3; Path=/; Secure".into(),
        ]);
        account.restore_session().unwrap();

        // Confirm the rotated cookie was sent and then updated atomically (old chunks cleaned up)
        let sent = http.session_cookies_sent.lock().unwrap();
        assert!(sent[1].contains("SIDCC=v2"));
        let after_restore = account.session_cookie().unwrap().unwrap();
        assert!(after_restore.contains("SIDCC=v2"));
        assert!(after_restore.contains("__Secure-1PSIDTS=ts2"));
        assert!(after_restore.contains("__Secure-3PSIDCC=cc3"));

        // Only the current generation's chunk + music-session pointer + client entry should remain
        let music_keys: Vec<_> = store
            .0
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with("music-"))
            .cloned()
            .collect();
        assert_eq!(music_keys.len(), 2); // music-session + 1 chunk
    }
    #[test]
    fn session_restores_across_fresh_account_instance_after_restart_and_transient_errors() {
        let (_, store, http1) = fixture();
        let first_account = Account::with(None, Box::new(store.clone()), Box::new(http1.clone()));
        http1
            .gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http1.session_set_cookies.lock().unwrap().push_back(vec![
            "__Secure-1PSIDCC=rotated_1; Path=/; Secure".into(),
        ]);
        first_account
            .save_music_session(
                "SAPISID=fixture; __Secure-1PAPISID=one_p; __Secure-3PAPISID=three_p; __Secure-1PSIDCC=init".into(),
            )
            .unwrap();

        // Simulate app restart/reinstall: brand-new Account instance against the same SecretStore
        let http2 = Arc::new(FakeHttp::default());
        let restarted = Account::with(None, Box::new(store.clone()), Box::new(http2.clone()));
        let status = restarted.status().unwrap();
        assert!(status.available && status.has_session);

        // Transient network error during restore must NOT delete or overwrite saved credentials
        http2
            .gets
            .lock()
            .unwrap()
            .push_back(Err("Could not reach YouTube Music; check your connection".into()));
        assert!(restarted.restore_session().is_err());
        assert!(restarted.status().unwrap().has_session);
        assert!(restarted
            .session_cookie()
            .unwrap()
            .unwrap()
            .contains("__Secure-1PSIDCC=rotated_1"));

        // Once network recovers, restore_session succeeds with the persisted rotated cookies
        http2
            .gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        restarted.restore_session().unwrap();
        let sent = http2.session_cookies_sent.lock().unwrap();
        assert!(sent[1].contains("__Secure-1PSIDCC=rotated_1"));
    }
    #[test]
    fn extract_set_cookies_captures_multiple_headers_from_http_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let _ = read_callback(&mut stream);
            let body = r#"{"ok":true}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nSet-Cookie: SIDCC=new1; Path=/; Secure\r\nSet-Cookie: __Secure-1PSIDTS=new2; Path=/; Secure\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        });
        let resp = Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{address}/test"))
            .send()
            .unwrap();
        let cookies = extract_set_cookies(&resp);
        assert_eq!(cookies.len(), 2);
        assert!(cookies[0].starts_with("SIDCC=new1"));
        assert!(cookies[1].starts_with("__Secure-1PSIDTS=new2"));
        assert_eq!(response_json(resp).unwrap(), json!({"ok": true}));
    }
    #[test]
    fn account_verification_ttl_cache_skips_duplicates_and_invalidates_on_signout_and_401() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));

        // Initial sign-in verifies via save_music_session and invalidates cache
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account
            .save_music_session("SAPISID=fixture".into())
            .unwrap();
        assert!(!account.is_account_verified());

        // First search verifies account once, second search skips account_menu
        http.calls.lock().unwrap().clear();
        for resp in [
            Ok(music::tests::account_response()),
            Ok(json!({"contents": []})),
            Ok(json!({"contents": []})),
        ] {
            http.gets.lock().unwrap().push_back(resp);
        }
        assert!(account.search_music("alpha".into()).unwrap().is_empty());
        assert!(account.is_account_verified());
        assert!(account.search_music("beta".into()).unwrap().is_empty());
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &[
                "session:account/account_menu",
                "session:search",
                "session:search"
            ]
        );

        // restore_session() always forces a fresh verification even when cached
        http.calls.lock().unwrap().clear();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account.restore_session().unwrap();
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["session:account/account_menu"]
        );
        assert!(account.is_account_verified());

        // A 401 auth rejection immediately invalidates the verified cache
        http.calls.lock().unwrap().clear();
        http.gets
            .lock()
            .unwrap()
            .push_back(Err("YouTube rejected authorization; sign in again".into()));
        assert!(account.search_music("gamma".into()).is_err());
        assert!(!account.is_account_verified());

        // Next call must re-verify account_menu
        http.calls.lock().unwrap().clear();
        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        assert!(account.search_music("delta".into()).unwrap().is_empty());
        assert_eq!(
            &*http.calls.lock().unwrap(),
            &["session:account/account_menu", "session:search"]
        );
        assert!(account.is_account_verified());

        // disconnect() immediately invalidates verified cache
        account.disconnect().unwrap();
        assert!(!account.is_account_verified());
    }
    #[test]
    fn browse_library_and_lyrics_ttl_cache_hits_and_invalidates_on_signout() {
        let (_, store, http) = fixture();
        let account = Account::with(None, Box::new(store), Box::new(http.clone()));

        http.gets
            .lock()
            .unwrap()
            .push_back(Ok(music::tests::account_response()));
        account
            .save_music_session("SAPISID=fixture".into())
            .unwrap();
        http.calls.lock().unwrap().clear();

        // Populate home, explore, album, artist, library, and lyrics once
        for resp in [
            music::tests::account_response(),
            // home
            json!({"contents": [{"musicCarouselShelfRenderer": {"header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Quick picks"}]}}}, "contents": []}}]}),
            // explore
            json!({"contents": [{"musicCarouselShelfRenderer": {"header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Charts"}]}}}, "contents": []}}]}),
            // album
            json!({"header": {"musicDetailHeaderRenderer": {"title": {"runs": [{"text": "Cached Album"}]}}}, "contents": []}),
            // artist
            json!({"header": {"musicVisualHeaderRenderer": {"title": {"runs": [{"text": "Cached Artist"}]}}}, "contents": []}),
            // library
            json!({"contents": []}),
            // lyrics next + browse
            json!({"tabs": [{"tabRenderer": {"title": "Lyrics", "endpoint": {"browseEndpoint": {"browseId": "MPLYt_cache1"}}}}]}),
            json!({"contents": {"musicDescriptionShelfRenderer": {"description": {"runs": [{"text": "Cached line"}]}, "footer": {"runs": [{"text": "Source: LyricFind"}]}}}}),
        ] {
            http.gets.lock().unwrap().push_back(Ok(resp));
        }

        let home1 = account.browse_home().unwrap();
        let explore1 = account.browse_explore().unwrap();
        let album1 = account.browse_album("PLcache0001".into()).unwrap();
        let artist1 = account.browse_artist("UCcache00001".into()).unwrap();
        let lib1 = account.get_library("likes").unwrap();
        let lyrics1 = account.get_lyrics("cachevid001".into()).unwrap();
        let calls_after_first = http.calls.lock().unwrap().len();
        assert_eq!(calls_after_first, 8); // 1 account_menu + 7 endpoint calls

        // Repeat calls hit the in-memory TTL cache with ZERO additional network requests
        assert_eq!(account.browse_home().unwrap(), home1);
        assert_eq!(account.browse_explore().unwrap(), explore1);
        let album2 = account.browse_album("VLPLcache0001".into()).unwrap();
        assert_eq!(album2.title, album1.title);
        assert_eq!(album2.id, "VLPLcache0001");
        assert_eq!(account.browse_artist("UCcache00001".into()).unwrap(), artist1);
        assert_eq!(account.get_library("likes").unwrap(), lib1);
        assert_eq!(account.get_lyrics("cachevid001".into()).unwrap(), lyrics1);
        assert_eq!(http.calls.lock().unwrap().len(), calls_after_first);
        assert_eq!(account.response_cache.lock().unwrap().len(), 6);

        // Enforce 24-entry cache capacity bound
        for i in 0..30 {
            http.gets.lock().unwrap().push_back(Ok(json!({
                "header": {"musicVisualHeaderRenderer": {"title": {"runs": [{"text": format!("Artist {i}")}]}}},
                "contents": []
            })));
            let _ = account
                .browse_artist(format!("UCbound{i:05}"))
                .unwrap();
        }
        assert!(account.response_cache.lock().unwrap().len() <= 24);

        // disconnect() clears the response cache completely
        account.disconnect().unwrap();
        assert_eq!(account.response_cache.lock().unwrap().len(), 0);

        // Re-fetching browse_home after sign-out hits guest network fresh
        http.calls.lock().unwrap().clear();
        http.gets.lock().unwrap().push_back(Ok(json!({"contents": []})));
        let guest_home = account.browse_home().unwrap();
        assert!(guest_home.sections.is_empty());
        assert_eq!(&*http.calls.lock().unwrap(), &["guest:browse"]);
    }

    #[test]
    fn rate_music_track_validates_id_and_requires_auth() {
        let store = Arc::new(MemoryStore::default());
        let http = Arc::new(FakeHttp::default());
        let account = Account::with(None, Box::new(store), Box::new(http));

        assert_eq!(
            account.rate_music_track("bad-id".into(), true).unwrap_err(),
            "Invalid track identifier"
        );
        assert_eq!(
            account.rate_music_track("abcdefghijk".into(), true).unwrap_err(),
            "Sign in to YouTube Music to like tracks"
        );
        assert_eq!(
            account.rate_music_track("abcdefghijk".into(), false).unwrap_err(),
            "Sign in to YouTube Music to like tracks"
        );
    }

    #[test]
    fn with_store_accepts_custom_store_and_validates_client_config() {
        let store = Arc::new(MemoryStore::default());
        let guest_account = Account::with_store(None, Box::new(store.clone())).unwrap();
        let guest_status = guest_account.status().unwrap();
        assert!(!guest_status.available && !guest_status.has_session);

        let configured_account =
            Account::with_store(Some(config()), Box::new(store.clone())).unwrap();
        let configured_status = configured_account.status().unwrap();
        assert!(configured_status.available && !configured_status.has_session);

        let invalid = ClientConfig {
            client_id: "invalid".into(),
            client_secret: "invalid".into(),
        };
        assert!(Account::with_store(Some(invalid), Box::new(store)).is_err());
    }
}
