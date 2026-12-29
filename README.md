# Kokis Mobile

![Kokis Mobile icon](web/kokis-icon.png "width=96")

A native cross-platform music player for **YouTube Music** built with Rust and
[Tauri](https://tauri.app) v2 — no browser tab, no embedded web player. Designed
with **dual platform-native design systems**:

- **Android** — **Material 3** (`data-design="material3"`) with tonal surfaces,
  Material You + artwork dynamic accents, M3 bottom navigation bar & adaptive
  tablet rail, `>= 48x48px` touch targets, API 33+ predictive back, Android Auto,
  **Media3 / ExoPlayer** background service + `DynamicsProcessing` 10-band EQ,
  and **Android Keystore** + isolated WebView login.
- **iOS** — **Liquid Glass** (`data-design="liquid-glass"`, `web/liquid-glass.css`,
  plus runtime `UIGlassEffect` / `UIVisualEffectView` underlay) with optical
  translucent glass layers, specular highlights, concentric radii, floating
  capsule tab bar & mini-player capsule, swipe gestures, haptics, optional
  CarPlay, **AVQueuePlayer** + `MTAudioProcessingTap` 10-band EQ, **iOS Keychain**
  + non-persistent `WKWebView` login, and full accessibility fallbacks.
- **Desktop (Windows / Linux / macOS)** — keeps the existing **Material 3**
  desktop experience with `libmpv` playback unchanged.

> **Status:** All 5 phases of Kokis Mobile are implemented — see the completed
> roadmap in [`docs/MOBILE_PORT_PLAN.md`](docs/MOBILE_PORT_PLAN.md), the
> physical hardware & store sign-off guide in
> [`docs/RELEASE_CHECKLIST.md`](docs/RELEASE_CHECKLIST.md), and desktop caveats
> in [To be fixed](#to-be-fixed).

---

## Table of contents

- [Mobile Port Roadmap](docs/MOBILE_PORT_PLAN.md)
- [Release Checklist (Android & iOS)](docs/RELEASE_CHECKLIST.md)
- [Getting started](#getting-started)
- [Features](#features)
- [How it works (the short version)](#how-it-works-the-short-version)
- [Privacy & security](#privacy--security)
- [To be fixed](#to-be-fixed)
- [Building from source](#building-from-source)
- [Building & CI (Android & iOS)](#building--ci-android--ios)
- [Project layout](#project-layout)
- [Testing](#testing)
- [Troubleshooting](#troubleshooting)
- [Disclaimer](#disclaimer)

---

## Getting started

### Option A — Install the Windows build (easiest)

1. Download `kYuutube-0.0.1-windows-x86_64-setup.exe` from the **Releases**
   page of this repository (or from the `releases/` folder if you built it
   yourself).
2. Run the installer and follow the prompts. It installs the app plus the
   audio engine it needs (`libmpv`).
3. Launch **Kokis Player** and either:
   - **Sign in with Google** to use your own library (your playlists, likes,
     uploads, podcasts), or
   - **Continue without signing in** to browse and listen as a guest.

### Option B — Run the portable build

The `builds/` folder contains the same files the installer installs:

| File | What it is |
|---|---|
| `kyuutube-desktop-spike.exe` | The app itself |
| `kyuutube-audio-spike.exe` | Small helper that powers audio playback |
| `libmpv-2.dll` | The native audio engine (mpv) |
| `WebView2Loader.dll` | Needed by the Windows webview |

Keep all four files in the same folder and double-click
`kyuutube-desktop-spike.exe`. No installation needed.

### What you'll need

- **Windows 10/11 (64-bit)** for the pre-built installer.
- An internet connection for streaming, search, and lyrics.
- No Google Cloud project, API key, or browser cookie export — sign-in happens
  in a built-in login window.

> **A note on availability:** YouTube Music has no official public API, so this
> app talks to the same backend the official apps use. YouTube can change that
> backend at any time, which may temporarily break playback or search until the
> app is updated.

---

## Features

### Listening

- **Instant playback** of YouTube Music tracks, albums, and playlists, with
  gapless transitions between songs.
- **Guest mode** — browse Home/Explore feeds, search everything (songs,
  albums, artists, playlists, videos), and play without an account. Your
  library sections (Likes, Uploads, Podcasts, your playlists) appear once you
  sign in.
- **Three quality tiers** (low / normal / high) — pick up to the data you want
  to spend.
- **Automatic recovery** — if a stream link expires mid-song, the app quietly
  fetches a fresh one from a different route instead of stopping.
- **Play everything while it downloads** — songs you stream are cached locally
  along the way, so replays are instant and offline-friendly.
- **Offline downloads** — save tracks to listen without a connection. Downloads
  are verified with a checksum before they're used, duplicates are prevented
  while one is already running, and a storage quota (64 MB – 16 GB, 512 MB by
  default) keeps them in check. Damaged downloads are detected and refused
  rather than played.

### Queue & playback controls

- A full **queue drawer** you can open from anywhere: reorder tracks, remove
  items, clear the queue, and see what's up next.
- **Repeat** (off / all / one) and **shuffle** with a predictable, resumable
  order. Your queue is restored where you left it when you reopen the app.
- **Autoplay related tracks** when the queue runs out (toggleable).
- **Sleep timer** — fall asleep to music; playback pauses automatically when
  it runs out.
- **Keyboard shortcuts** — see the table below.
- **Hold Shift while dragging a slider** to snap it to round numbers (by 10).

### Lyrics

- **Synced lyrics** that highlight line-by-line with the music, with several
  providers tried in parallel so lyrics appear quickly (~0.3–0.4 s warm).
  A **No lyrics available** message appears cleanly when nothing valid is
  found — junk, error pages, and wrong-song lyrics are filtered out rather
  than shown.
- A **fullscreen lyrics view** with focus mode: click the cover art to hide
  everything except the words, and a small control pill appears when you move
  to the bottom edge. Click the little cover to go back.
- Lyrics settings: font size, alignment, glow strength (0–200%), blur for
  inactive lines, and backdrop style.

### Your library

- **Home** — Quick picks, Explore & charts, and your playlists when signed in.
- **Album and artist pages** with play-all, shuffle-play, and add-to-queue.
- **Local playlists** (up to 100) that live only on your device — create,
  rename, delete, reorder, and add/remove tracks. Works in guest mode too.
- **Liked songs, your YouTube playlists, uploads, and podcasts** when signed
  in.
- **Quick access pins** — pin up to 16 favourite albums/playlists/liked-songs
  to a dock for one-click access.
- **History & stats** — your last 500 plays, top tracks, and top artists,
  stored only on this device. Clear it any time.

### Audio effects

- **10-band equalizer** (31 Hz – 16 kHz) with 6 presets plus a custom curve.
- **Tempo and pitch** controls (0.5×–2×).
- **Loudness normalization** so quiet and loud tracks sit at a comfortable
  level, and **skip-silence** for long quiet intros/outros.
- **Gapless playback** toggle.

### Downloads, backup & data

- **Portable backup** — export your settings, local playlists, and history to
  a single JSON file and import it on another machine. Backups never contain
  passwords, cookies, or account credentials.
- **Cache management** — see what's cached and clear it when you need space.

### Appearance

- A **Material 3** design with frosted-glass surfaces, a custom frameless
  titlebar, and artwork-driven ambient backgrounds.
- **3 themes** (dark, light, black) × **3 contrast levels** × **5 palettes**
  (violet, ocean, forest, amber, rose), plus a custom accent hue and an
  optional **dynamic accent colour** picked from the current artwork.
- Layout controls: sidebar side/position/style, density (compact /
  comfortable / spacious), corner roundness, player bar style (docked or
  floating), font scaling, startup page, and blur intensity — including a
  custom blur amount.
- **Animated cover art:** where the album has an official animated cover
  (sourced from Apple Music's catalogue), it plays muted and looping over the
  artwork. Toggle it off in Settings; it also pauses automatically when
  motion reduction is on, when lyrics focus is active, or when the window is
  hidden.
- Accessibility is built in: spring motion honours your system's
  reduced-motion setting, translucency falls back to solid surfaces for
  reduced-transparency/high-contrast preferences, and every palette/contrast
  combination is automatically checked for sufficient text contrast.

### Keyboard shortcuts

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `→` / `←` | Seek forward / back 5 seconds |
| `↑` / `↓` | Volume up / down |
| `M` | Mute / unmute |
| `N` / `P` | Next / previous track |
| `/` | Jump to search |
| `Esc` | Close menus, Settings, or the fullscreen view (closes the queue panel inside fullscreen first) |
| `Shift` + drag a slider | Snap to multiples of 10 |

---

## How it works (the short version)

For readers who want the shape of it without the deep end:

```
┌─────────────────────────────── Kokis Player ───────────────────────────────┐
│                                                                            │
│   Web UI (HTML/CSS/JS, no framework)                                       │
│        │  asks the Rust backend for things via Tauri commands              │
│        ▼                                                                   │
│   Rust backend (the "brain")                                               │
│     ├─ YouTube Music client ──► music.youtube.com (search, browse,         │
│     │                            lyrics, stream links, your library)      │
│     ├─ Audio engine (libmpv) ──► plays the actual sound, applies EQ/FX    │
│     ├─ Local library ──────────► queue, playlists, history, downloads,     │
│     │                            settings — plain JSON files on disk      │
│     └─ Artwork & lyrics ───────► cover images, animated covers, synced     │
│                                  lyrics from several providers            │
└────────────────────────────────────────────────────────────────────────────┘
```

- **Playback is native, not a web page.** The app never loads the YouTube
  Music website as its player. It asks YouTube Music's backend for a short-lived
  stream link and plays it with the **mpv** audio engine, which also handles
  the equalizer, tempo/pitch, normalization, and gapless playback.
- **Search & browsing** go through the same backend API the official
  YouTube Music apps use, so results (including your own playlists and likes
  when signed in) match what you'd see elsewhere.
- **Lyrics** are gathered from YouTube Music itself plus several public lyrics
  providers, raced in parallel, and validated before display — which is why
  you see a clean "no lyrics" message instead of garbage when a song has none.
- **Everything of yours stays on your device.** Queue, playlists, history,
  settings, and downloads are local files. There is no Kokis account, no
  server of ours in the middle, and no telemetry.

### The moving parts (for the curious)

| Piece | Path | What it does |
|---|---|---|
| Desktop shell | `src-tauri/` | Tauri v2 app: window, commands, login window, settings/history windows. |
| Web UI | `web/` | Zero-framework Material 3 frontend (`index.html`, `shell.js`, `music.js`, `ui-common.js`, `style.css`). No build step. |
| YouTube Music client | `crates/youtube-account/` | Talks to the YouTube Music backend: home/explore, search, albums, artists, your library, lyrics, stream resolution, artwork, animated covers. |
| Audio engine | `crates/audio-spike/` | `libmpv` playback, EQ/FX chain, chunked streaming with lease refresh, verified downloads. |
| Local core | `crates/kyuutube-core/` | Queue, local playlists, history/stats, downloads + quota, sleep timer, settings, backup/restore. |
| Installer | `tools/installer/`, `tools/build_installer.ps1` | Small native Windows installer that unpacks the portable build. |

---

## Privacy & security

- **Sign-in stays on your machine.** When you sign in, a temporary login-only
  window opens YouTube Music; the app reads only that window's session
  cookies, verifies your account, and stores the session in your operating
  system's credential store (Windows Credential Manager, macOS Keychain, or
  Linux Secret Service). Cookies and signed media links never reach the web
  UI, and remote windows cannot call app commands at all.
- **No telemetry, no ads, no tracking.** Listening history is a local file you
  can view or clear. There is no ad skipping and no way to bypass
  subscription restrictions — protected or restricted content is refused.
- **A locked-down web layer.** The interface runs under a strict
  Content-Security-Policy (only the app itself plus a short allowlist of
  image hosts; no plugins, no embedding), and all dynamic text is rendered
  safely (no HTML injection from track titles or lyrics).
- **Backups are credential-free.** Exported JSON contains settings,
  playlists, and history only — never passwords, cookies, or tokens.
- **Downloads are integrity-checked.** Files are SHA-256 verified before
  use; damaged files are rejected with an explanation instead of playing
  garbage.

---

## To be fixed

Being straight about where things stand:

- **HTTP 403 playback errors — fixed.** Mid-track playback cutoffs caused by
  refused stream links (HTTP 403) have been resolved: expiring stream links
  are now refreshed transparently during playback rather than cutting the
  song off.
- **Guest mode has no library.** Likes, uploads, podcasts, and your YouTube
  playlists need sign-in.
- **Animated covers aren't universal.** Only albums with an official animated
  cover get one, and the lookup needs an internet connection.
- **Lyrics availability varies.** Some tracks have no usable lyrics anywhere;
  the app shows "No lyrics available" rather than guessing.
- **Windows-first.** The pre-built installer is Windows x86_64. The source
  also builds for Linux and macOS, but those builds are less exercised.
- **Early version.** v0.0.1 has no auto-update and is not code-signed, so
  Windows SmartScreen may warn on first launch. Verify downloads against the
  included `SHA256SUMS.txt` checksums.

---

## Building from source

### Prerequisites

- [Rust](https://www.rust-lang.org/tools/install) (stable, MSVC toolchain on Windows)
- On Windows: the [WebView2 runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/)
  (usually already installed on Windows 10/11) and `libmpv-2.dll` placed next
  to the built executable (the release build in `builds/` includes one).
- Node.js (for running the JavaScript tests) and Python 3 (for a couple of
  packaging tests) — only needed for the test suite.

### Build & run

```powershell
# Build everything (workspace of 4 crates)
cargo build --release --locked --workspace

# Stage the portable build into builds\ and make the Windows installer
# into releases\ (kYuutube-0.0.1-windows-x86_64-setup.exe)
.\tools\build_installer.ps1
```

Then run `builds\kyuutube-desktop-spike.exe` (keep `libmpv-2.dll` and
`WebView2Loader.dll` in the same folder).

For day-to-day development, `cargo run --release` also works from the
workspace root. On Windows you can force software rendering if GPU
acceleration gives you trouble by setting `KYUUTUBE_SOFTWARE_RENDER=1`.

### Packaging notes

- `tools/build_installer.ps1` copies the four release files into `builds/`,
  writes `SHA256SUMS.txt`, compresses them, and appends the payload to a
  small native installer stub → `releases/kYuutube-<version>-windows-x86_64-setup.exe`.
- `tools/package_spike.py` / `tools/package_alpha.py` are older helpers used
  by CI to assemble preview bundles; the GitHub Actions workflows in
  `.github/workflows/` build for Windows, Linux, and macOS.

---

## Building & CI (Android & iOS)

All 5 phases of Kokis Mobile are wired for local builds and GitHub Actions CI/CD.
See [`docs/MOBILE_PORT_PLAN.md`](docs/MOBILE_PORT_PLAN.md) for the full
architecture and [`docs/RELEASE_CHECKLIST.md`](docs/RELEASE_CHECKLIST.md) for
physical-device smoke checks and store/sideload signing steps.

### Android (Linux / macOS / Windows)

```bash
# 1. Verify multi-ABI Rust compilation + Clippy (arm64-v8a, x86_64, armeabi-v7a)
bash tools/check_android_rust.sh

# 2. Initialize the Tauri Android project and apply icons, loopback-only network
#    security config, and API 33+ predictive back manifest patches idempotently
cargo tauri android init
python3 tools/configure_mobile_project.py --android

# 3. Build APK / Play Store AAB (add --debug for unsigned/debug local testing)
cargo tauri android build --apk --aab
```

### iOS (macOS with Xcode 16+)

```bash
# 1. Initialize the Tauri iOS project and apply opaque AppIcon.appiconset,
#    PrivacyInfo.xcprivacy, background audio, and ATS local-networking overlay
cargo tauri ios init
python3 tools/configure_mobile_project.py --ios
# Optional (requires Apple CarPlay Audio entitlement approval):
# python3 tools/configure_mobile_project.py --ios --enable-carplay

# 2. Build for iOS Simulator or archive a signed .ipa
cargo tauri ios build --target aarch64-apple-ios-sim
```

### GitHub Actions CI/CD Workflows

| Workflow | Runner | Purpose |
|---|---|---|
| [`.github/workflows/ci-verify.yml`](.github/workflows/ci-verify.yml) | `ubuntu-24.04` | Host Rust + `libmpv` tests, mobile-decoupled audio tests, strict Clippy, `tools/check_android_rust.sh` (3 ABIs), JS/Python tests, and `bench_frontend.mjs` + `bench_mobile.mjs` |
| [`.github/workflows/android-build.yml`](.github/workflows/android-build.yml) | `ubuntu-24.04` | `tauri android init` + `tools/configure_mobile_project.py --android`, debug APK on PRs, signed release APK + AAB on `v*` tags/`release` dispatch, `tools/package_mobile_release.py` + `SHA256SUMS.txt` |
| [`.github/workflows/ios-build.yml`](.github/workflows/ios-build.yml) | `macos-15` | Swift plugin checks, `tauri ios init` + `tools/configure_mobile_project.py --ios`, Simulator `.app` on PRs, signed TestFlight/App Store `.ipa` on `v*` tags/`archive` dispatch, `tools/package_mobile_release.py` + `SHA256SUMS.txt` |

---

## Project layout

```
.
├─ web/                    The interface (HTML/CSS/JS, no build step)
│  ├─ index.html           Pages: Home, Library, Downloads, Queue, fullscreen player
│  ├─ shell.js             App shell: navigation, queue UI, lyrics, gestures, predictive back
│  ├─ music.js             Search & browsing UI, player bar
│  ├─ ui-common.js         Shared helpers (thumbnails, WKWebView art proxy, icons, errors)
│  ├─ style.css            Material 3 theme system (Android & Desktop)
│  └─ liquid-glass.css     Strictly scoped iOS Liquid Glass design system
├─ src-tauri/              Tauri v2 app shell (desktop + mobile entrypoints, Android/iOS templates)
├─ plugins/
│  ├─ tauri-plugin-kokis-audio/    Android Media3/ExoPlayer + DynamicsProcessing; iOS AVQueuePlayer + MTAudioProcessingTap
│  ├─ tauri-plugin-kokis-auth/     Android Keystore & iOS Keychain SecretStore, isolated login sheets, MediaStore/Files export
│  └─ tauri-plugin-kokis-platform/ Material You, predictive back, native iOS Liquid Glass, haptics, share, Auto & CarPlay
├─ crates/
│  ├─ youtube-account/     YouTube Music client (search, browse, lyrics, streams, artwork, rustls on mobile)
│  ├─ audio-spike/         AudioEngine trait, loopback Range proxy, libmpv backend, downloads
│  └─ kyuutube-core/       Queue, playlists, history, downloads, sleep timer, settings
├─ tools/                  Mobile project patcher, icon generator, multi-ABI NDK check, release bundler, perf profilers
├─ tests/                  JS UI tests, Python provisioning/mobile-packaging/release tests
├─ .github/workflows/      ci-verify.yml, android-build.yml, ios-build.yml (plus desktop workflows)
├─ docs/                   MOBILE_PORT_PLAN.md, RELEASE_CHECKLIST.md, BUGFIX_NOTES.md
├─ PERFORMANCE.md          Measured desktop & mobile performance baselines and budgets
└─ TEST_REPORT.md          Test results and verification notes
```

---

## Testing

```bash
# JavaScript UI & design-system tests
node --test tests/*.test.mjs

# Python provisioning, mobile icon/template packaging & release bundler tests
python3 -m unittest discover -s tests -p "test_*.py"

# Rust mobile-decoupled audio crate (no libmpv)
cargo test -p kyuutube-audio-spike --no-default-features

# Full Rust workspace tests (point at system/bundled libmpv)
KYUUTUBE_MPV_LIBRARY=/usr/lib/x86_64-linux-gnu/libmpv.so.2 KYUUTUBE_NULL_OUTPUT=1 cargo test --workspace

# Strict Clippy lint
cargo clippy --workspace --all-targets -- -D warnings

# Multi-ABI Android NDK check + Clippy (arm64-v8a, x86_64, armeabi-v7a)
bash tools/check_android_rust.sh

# Frontend & mobile performance + CSS GPU/battery budget gate
node tools/bench_frontend.mjs
node tools/bench_mobile.mjs --check-budgets
```

Performance tooling lives in `tools/bench_frontend.mjs` (frontend hot paths),
`tools/bench_mobile.mjs` (mobile hot paths + CSS `backdrop-filter` / accessibility
budget profiler), and `tools/run_windows_perf.ps1` (Windows process-tree idle
measurement); results are recorded in [`PERFORMANCE.md`](PERFORMANCE.md).

---

## Troubleshooting

| Symptom | What to try |
|---|---|
| A song keeps stopping or won't play | Try again, lower the quality in Settings → Audio FX, or skip to another track. (The old HTTP 403 mid-track cutoff is fixed — see [To be fixed](#to-be-fixed).) |
| Lyrics look wrong or are missing | Some tracks simply have no lyrics; the app says so instead of showing junk. Synced lyrics depend on external providers being reachable. |
| "Saved session paused" banner | Your sign-in is saved but YouTube Music couldn't be reached — check your connection, then hit **Retry connection**. |
| Windows SmartScreen warning | The build isn't code-signed yet. Verify the SHA-256 checksum in `SHA256SUMS.txt`, then choose *More info → Run anyway*. |
| Sluggish or flickery UI | The app enables WebView2 GPU acceleration by default; set `KYUUTUBE_SOFTWARE_RENDER=1` before launching to fall back to software rendering. |
| Downloaded song won't play | The file failed its integrity check. Remove it from Downloads and download it again. |

---

## Disclaimer

Kokis Player is an independent, unofficial project. It is not affiliated with,
endorsed by, or connected to Google, YouTube, YouTube Music, Apple, or mpv.
YouTube Music does not offer a public API; this app's unofficial integration
may break when YouTube changes its backend. Please respect YouTube Music's
Terms of Service and only listen to content you're entitled to hear. There is
no telemetry, no ad skipping, and no circumvention of paywalls or DRM.

---

*Want the deeper story? [`docs/BUGFIX_NOTES.md`](docs/BUGFIX_NOTES.md) records
what broke, why, and how it was fixed — a good read if you're contributing.*
