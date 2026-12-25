# Metrolist desktop parity investigation

Reference: [Metrolist at b1dd1d0](https://github.com/metrolistgroup/metrolist/tree/b1dd1d06722171f122ed73d7f57c127784bd959d), reviewed 2026-10-21. This inventory covers its README and the account, playback, library, discovery, podcast, recognition, settings, and social source areas. The reference is an Android application; its APK and Jetpack Compose/Media3 implementation cannot be compiled into a Windows, macOS, or Linux application.

## User scope

The user requests native YouTube login and Metrolist's functions on desktop. Their subsequent clarification explicitly adds **offline downloads**, superseding the original brief's no-download requirement, and excludes **Last.fm and Discord**. The earlier no-ad-skipping/no-Premium-bypass requirements, OS-keystore rule, and 200 MB / 10% CPU target have not been waived. Third-party services remain outside the original Google/YouTube-only network scope unless separately agreed; this affects lyrics translation, recognition, and listen-together.

## Authentication finding

Metrolist's `LoginScreen.kt` opens Google sign-in in Android WebView, reads `CookieManager` for the YouTube Music origin, and extracts visitor/session information from the signed-in page. Its InnerTube implementation then uses that browser session. This is not Google's desktop OAuth flow.

The requested desktop flow uses the system browser, PKCE S256, a random state, a short-lived loopback callback, and Windows Credential Manager / macOS Keychain / Linux Secret Service. The current account flow uses a publisher-owned **Desktop app** OAuth client embedded by the release build. End users see one sign-in button and complete consent in their system browser; they do not register a Google Cloud project. It can attempt read-only YouTube Data API channel and playlist access. It **does not create or import a YouTube Music browser session** and must not be described as Metrolist-compatible login. No Google password or browser-cookie import is requested.

The existing cloud proxy still returns CONNECT 403 for `music.youtube.com`. A successful account-consent test needs the user's Windows browser and client configuration. A successful Data API test will still not validate InnerTube, stream resolution, entitlements, downloads, or playback. Do not add a fake connected state or treat compilation and mocked-token tests as live account validation.

## Feature inventory and implementation status (updated 2026-12-19)

| Metrolist function | Desktop status / next requirement |
| --- | --- |
| Google / YouTube Music login, channel switching | Temporary login-only window (`session_login.rs`) + OS keystore chunked session & publisher OAuth fallback implemented and unit-tested; live Google consent/Music verification still required; channel switching unavailable |
| Personalized home / quick picks / recommendations | **Implemented & unit-tested** (`browse_home`, `FEmusic_home`, Home UI view); live Music account testing still required |
| Search songs, albums, artists, videos, playlists | **Implemented & unit-tested** (`search_music` + `SearchFilter` chips for Songs, Albums, Artists, Playlists, Videos); live access unverified |
| Album / artist detail pages | **Implemented & unit-tested** (`browse_album`, `browse_artist`, Detail sub-view with Play All / Queue All); subscriptions mutation not yet implemented |
| Charts, moods, genres, new releases, related music | **Implemented & unit-tested** (`browse_explore` via `FEmusic_explore` and `get_related` via `next`); live Music testing still required |
| YouTube Music library, likes, saved playlists | **Implemented & unit-tested** (`get_library` for `likes`, `playlists`, `uploads`, `podcasts`); bidirectional remote mutations/sync not yet implemented |
| Remote playlists: create, rename, delete, import, reorder | Not implemented; local playlist CRUD is implemented below |
| Local playlists and queue, reorder, shuffle/repeat, session resume | **Implemented & unit-tested** in `kyuutube-core` (`QueueManager`, `PlaylistManager`, atomic JSON persistence, deterministic shuffle, repeat off/one/all, session resume) and wired into UI |
| Network music/video and background playback | **Implemented & unit-tested** (`resolve_music_stream_with_quality` + native `libmpv` player + offline cache check first); live YouTube Music playback & cipher/yt-dlp extraction remain unverified/unported |
| Play/pause, seek, volume, mute | **Implemented & wired** (including `set_mute`, EOF auto-advance, and keyboard shortcuts); physical audio output requires `libmpv` runtime |
| Offline downloads, cache, quota/storage management | **Implemented & unit-tested** (`RemoteMedia::download_to_file` bounded streaming + SHA-256 + `DownloadManager` quota enforcement, orphan cleanup, offline-first `play_music`, Downloads UI); live authenticated track downloads require live account verification |
| Gapless, normalization, silence skipping | **Implemented & unit-tested** (`AudioFxConfig` + `build_mpv_af_chain` using `dynaudnorm`, `silenceremove`, `gapless-audio`); crossfade not yet implemented; live audible DSP requires `libmpv` runtime |
| Equalizer, tempo, pitch, audio quality | **Implemented & unit-tested** (10-band EQ with 6 presets + custom, tempo 0.5x–2.0x, pitch 0.5x–2.0x, Low/Normal/High quality selector, live `Player::apply_fx`) |
| Sleep timer / alarm | **Implemented & unit-tested** (`SleepTimer` with 15/30/45/60m presets, live countdown badge, background expiry watcher pausing playback); desktop alarm not implemented |
| Synced lyrics, translation, romanization | **Native YouTube Music lyrics implemented & unit-tested** (`get_lyrics` via `next` -> `browse`, synced line highlight + plain fallback + source attribution); third-party translation/romanization excluded to preserve Music-only origin policy |
| Podcasts: browse, episodes | **Library listing implemented & unit-tested** (`get_library("podcasts")`); episode progress sync/subscriptions not yet implemented |
| Uploaded music: listing | **Implemented & unit-tested** (`get_library("uploads")`); upload/deletion mutations not implemented |
| History, listening stats | **Implemented & unit-tested** (`HistoryManager` 500-entry ring buffer, total plays, total listening time, top tracks, top artists, clear history; zero telemetry) |
| Recognition and recognition history | Not implemented; reference relies on third-party recognition services |
| Listen together / rooms / shared queues | Not implemented; reference requires a separate backend beyond Google/YouTube |
| Casting | Not implemented; optional Android Cast support is not portable |
| Backup / restore / local settings | **Implemented & unit-tested** (`AppSettings`, credential-free `BackupBundle` JSON export/import rejecting unknown/credential fields); auto-updater not implemented |
| Themes: light/dark/black, palettes, contrast | **Implemented & verified** (3 themes × 3 contrast levels × 5 palettes = 720/720 WCAG contrast pairs verified in `tests/md3-contrast.test.mjs`); album-art dynamic color extraction pending |
| Material 3 adaptive navigation, now-playing view | **Implemented & tested** (7-destination rail/bottom bar, persistent Now-Playing bar, expandable Lyrics/Related sheet, keyboard shortcuts) |
| Android home widget, Quick Settings tile, Android Auto | Android-specific; desktop equivalents (tray, OS media keys / SMTC / MPRIS) remain future work |
| Last.fm and Discord | Excluded by the user |

## Delivery gates

1. Build and test the secure account diagnostic, including invalid callbacks, expiry, cancellation, revoked credentials, bounded API responses, and unavailable keystore behavior.
2. Validate system-browser consent on Windows with the user's own Desktop client; do not send secrets or tokens in chat.
3. Prove an authenticated YouTube Music metadata/playback path that preserves ads and entitlements. Decide whether the browser-session approach is compatible with the system-browser-only login requirement before porting it.
4. Resolve the failed Tauri/Linux memory budget with measured physical-platform evidence or a separately accepted architecture/budget change. The last local playback measurement was 271.74 MiB PSS / 468.77 MiB summed RSS; it remains a failure.
5. Implement the remaining feature groups against those verified interfaces, then run the required full test passes, soak, platform/throttle checks, and design audit before claiming parity.

The code added in this iteration is original Rust and JavaScript; no Metrolist implementation, artwork, or branding was copied. Metrolist's GPL-3.0 license must be addressed if future implementation copies or adapts its source. This document is a feature analysis, not a claim of an approved or finished port.


The user subsequently made **working native Music playback before publishing**
an explicit condition. New release packaging now refuses unverified playback
artifacts. The experimental service adapter uses a single fixed Music client,
requires an authenticated account-menu response, and does not fall back to cookie
imports, alternate clients, cipher transforms, attestation providers, or ignored
advertisements. This is implementation progress, not a live playback pass.
