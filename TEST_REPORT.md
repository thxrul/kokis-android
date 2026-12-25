# Test report

Date: 2026-10-21 (Asia/Colombo). Phase 0 only; native diagnostic checks passed, full application tests remain unrun.

| Check | Result |
| --- | --- |
| Git remote read and repository metadata | Passed; empty repository, metadata lists push permission |
| Install isolated research dependencies | Passed, including a fresh environment and dependency check |
| Rust/Tauri Linux release build | Passed |
| Native integration tests | 2 passed, 0 failed, 0 skipped |
| Clippy, native core/all targets, warnings as errors | Passed |
| Tauri/WebKitGTK UI diagnostic | Six checks completed, described below |
| Direct launch without WebDriver | Measured; memory budget failed |
| Local package SHA-256 verification | Passed |
| Anonymous music search | Failed: proxy denial |
| Stream metadata resolution, no media download | Failed: proxy denial |
| Independent YouTube / YouTube Music HTTPS checks | CONNECT HTTP 403; diagnostics identify policy denial |
| Live Google login and token refresh | Not run; no client configuration/interactive consent; local protocol tests are recorded below |
| Audio playback | Generated local WAV through a virtual sink passed; physical audio and YouTube not run |
| Production Music API, queue, stream resolution tests | Not run; production implementation absent |
| Full application UI end-to-end tests | Not run; only local diagnostic UI exercised |
| Three full bug-hunt passes | Not run; no fake clean passes recorded |
| Failure injection | Not run |
| Two-hour playback soak | Not run |
| Windows/Linux/macOS throttled playback | Not run |
| Desktop/minimum OS, device changes, sleep/wake, HiDPI/multi-monitor | Not run |

No full application implementation exists. The diagnostic is not a production client.
The observed live probe failures are environment access failures, not evidence
that upstream search or playback is broken. Full application completion and
release remain blocked; the report must be updated with actual run evidence.

## Native and UI evidence

The two native tests cover URL/missing-file/directory rejection, advancing local
WAV decode time, pause stability, seek completion, volume/seek bounds including
nonfinite values, resume, and invalid-command errors. Rust's zero-test doctest
phase contributes no validation count.

Actual Tauri/WebKitGTK automation verified UI loading, Play sample timeline
advancement, pause stability, seeking to five seconds, submission of a volume UI
event, and no horizontal overflow at 360×480 and 1920×1080. Hardware loudness,
full keyboard/screen-reader behavior, and physical display/device changes remain
unverified. Screenshot: `reports/desktop-spike.png`.

## Setup and spike iterations

1. Host apt could not write the system database. Resolved with an isolated native
   development container and verified dependencies.
2. D-Bus rejected an unnamed UID. Added the matching user to the image.
3. WebDriver rejected an unsupported `--host` option. Removed it.
4. A fixed two-second wait inspected playback before async loading completed.
   Replaced it with a bounded wait for actual progress. The assertions then passed;
   none was disabled or changed to a skip.
5. Direct launch confirmed the high memory was not primarily WebDriver overhead.
   The default configuration fails the memory budget; no performance pass is claimed.

These are targeted setup/spike iterations, not three complete application
bug-hunt passes. Windows/macOS CI compilation must be checked separately and does
not establish runtime or minimum-OS compatibility. Real playback, failure
injection, soak, throttle, Wayland, and physical hardware tests remain outstanding.

## Graphics comparisons and native CI

After user approval, the same six actual Tauri UI assertions passed with WebKit's
Never policy, and again with Never plus its prelaunch compositing switch. Both
cases retain failing memory measurements in `PERFORMANCE.md`. The comparisons are
not three complete bug-hunt passes of the full music application.

Baseline workflow run 39500201138 compiled all four platform targets successfully.
Linux CI executed 2 native integration tests, both passing. All four downloaded
artifacts passed their own SHA-256 manifests and binary architecture inspection.
Windows/macOS runtime tests, real audio devices, and minimum-OS compatibility are
still unrun. The updated Windows measurement helper has a separate CI validation;
its result must be checked before calling that helper verified on Windows.

## Verified updated diagnostic artifacts

Workflow **39502246120**, source commit `508ecab`, passed compilation for Linux
x64, Windows x64, Intel macOS, and Apple Silicon macOS. Linux executed 2 native
tests, both passing. Windows executed the process-tree helper for five seconds
against its shell and a real child, requiring positive RAM and at least two
processes. That validates the helper, not Windows GUI/audio.

All 28 entries across the four artifact SHA-256 manifests verified byte-for-byte.
Both executables in every artifact had the selected PE, ELF, or Mach-O architecture.
The helper text matched source after normalizing Windows checkout line endings;
no artifact or expected checksum was modified. `reports/ci-builds.json` records
artifact links, digests, and binary sizes. The full client remains incomplete.

## Native Google account iteration (2026-10-21)

The user confirmed system-browser OAuth, requested offline downloads, and excluded
Last.fm/Discord. Metrolist's Android cookie login was inspected but not copied.
The new Rust account diagnostic implements desktop OAuth and read-only YouTube
Data API checks. It is not verified YouTube Music authentication or playback.

- `cargo test --locked -p kyuutube-youtube-account`: **13 passed, 0 failed**.
  Tests use fictitious credentials and in-memory test stores; they include a real
  local TCP callback and HTTP response parsing. Coverage includes RFC 7636 PKCE,
  fresh random state/verifier, callback host/path/state/duplicate rejection,
  cancellation/timeout, bounded responses and redacted errors, refresh lifecycle,
  transient failure versus revoked grant, one retry after an API 401, configuration
  changes, unavailable secure store, disconnect while offline, bounded playlist
  pages, and overlapping account operations. No real Google tokens were used.
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: passed.
- `cargo build --release --locked --workspace`: passed on Linux.
- Real Tauri/WebKitGTK/Xvfb UI run with the previously tested software graphics
  settings: **7 checks passed**. The new check submitted an invalid client through
  native IPC, verified a validation error, checked that the password field was
  cleared, and checked there were no localStorage credentials. Existing local
  play/pause/seek/volume and compact/wide layout checks passed.
- Evidence: `reports/account-desktop.json`, `reports/account-desktop.png`.
  Local playback measured median **473.07 MiB summed RSS / 277.40 MiB PSS**,
  **1.91%** of one CPU core during the short automated measurement. Idle was
  **429.11 MiB RSS / 235.78 MiB PSS**, **0.42%** CPU. Memory still fails.

Initial integration found a missing explicit reqwest query feature; enabling it
fixed compilation. Review also added a total callback-read deadline and a single
refresh retry after API authorization rejection, with tests. These are targeted
account iterations, not three full application bug-hunt passes.

Live system-browser consent, actual OS-keystore persistence on each platform,
real Music metadata/playback/downloads, physical audio, soak, throttle, and full
Metrolist parity tests remain unrun. Windows consent needs the user's own Desktop
app client and interactive browser. See `docs/GOOGLE_ACCOUNT.md` for safe steps.


The account source at `14cc092589f06412ae66353aff304f97fc40e515` passed
[four-platform build run 39567857094](https://github.com/thxrul/kYuutube/actions/runs/39567857094).
Thirteen account tests executed and passed on each of Windows x64, Linux x64,
and macOS Apple Silicon. Intel macOS was cross-compiled and did not execute the
tests. Linux's two native audio tests passed, and Windows's process-tree helper
check passed. All nine manifest entries per target were verified after download,
and the desktop executable architectures matched their labels. This does not
validate Google consent, platform keychain persistence, or Windows/macOS GUI/audio.

[Alpha 2](https://github.com/thxrul/kYuutube/releases/tag/v0.0.1-alpha.2) was
published as an unsigned diagnostic prerelease from that exact source commit.
The publication workflow downloaded all public release assets and verified the
four archive SHA-256 hashes. See `reports/account-ci-builds.json`. Full Music
login/playback, offline downloads, final audits, and production release gates
remain outstanding.


## Streamlined account and experimental native Music iteration

The user requested a download-and-open product and explicitly required working
native Music playback before any further publication. The main UI now has a
single browser sign-in action and no user client-ID/secret or Cloud setup fields.
The publisher registration is supplied at build time. The old configuration IPC
was removed. Newly received credentials are saved only after Music account
verification, and a cancelled/failed attempt preserves an existing working grant.

The native source now implements Music account-menu verification, bounded Music
search, direct expiring audio lease resolution, and native player controls. Only
the fixed Music origin is used for provider requests; there are no alternate
clients, cookie imports, cipher transformations, or PO-token workarounds. The
resolver refuses unplayable, ad-requiring, cipher-only, and protected responses.
These checks do not establish compliant live free-account or Premium behavior.

Executed local checks:

- **29 account/Music tests passed.** These use fictitious credentials, mocked
  provider responses, and real local callback/HTTP parsing tests. They include
  Music-versus-Google account verification, refresh retry, publisher/client
  binding, transaction/cancellation, bounded search, playability/ad/DRM rejection,
  and direct-lease selection. They are not Google service tests.
- **4 native audio integration tests passed.** A generated WAV was also served
  from a loopback HTTP fixture; the real libmpv decoder advanced, paused, sought,
  and stopped. Signed lease validation rejected arbitrary hosts, insecure URLs,
  credentials in URLs, invalid ports, duplicate expiry, and expired input.
  The fixture does not contact YouTube or establish real Music playback.
- **14 frontend state tests passed** for browser sign-in, cancellation,
  restoration, sign-out, bounded search, stale-result/startup races, hidden-window
  polling, and required-ad errors.
- **3 publication gate tests passed.** OAuth configuration alone cannot publish
  a build whose native Music playback is unverified.
- **10 real Tauri/WebKitGTK checks passed**, including the new welcome, rejected
  old credential IPC, compact/wide layouts, About/diagnostics separation, and
  local play/pause/seek/volume. Source: `reports/streamlined-desktop.json`.
  Actual X11 captures: `reports/streamlined-welcome.png` and
  `reports/streamlined-audio.png`.
- Clippy passed with warnings as errors. A complete fictitious publisher
  registration compiled; a partial registration failed without exposing values.
  No browser login was attempted by those build tests.

The first WebKit WebDriver screenshot attempts timed out (later retired as a
historical failure log). Native GDK capture of the actual X11 window replaced the
stalled screenshot endpoint. The actual rendered welcome was inspected, and the
functional UI assertions passed. This was a test-capture issue, not a live Music
playback pass.

The latest origin check at **2026-10-21 09:01:06 UTC** still failed at proxy
CONNECT with **HTTP 403** (curl exit 56), before any provider API response.
Live browser consent, Music OAuth compatibility, real stream playback, ads and
entitlements, physical audio/device recovery, native runtime bundling, soak,
platform/throttle suites, and full Metrolist parity remain unverified or unfinished.
No new release was published. See `reports/native-music-status.json`.


Source `97467add71a13736569e081c069ec698c845f1d2` passed
[four-platform CI run 39575217341](https://github.com/thxrul/kYuutube/actions/runs/39575217341).
The 29 account/Music protocol tests executed and passed on Windows x64, Linux x64,
and Apple Silicon macOS; Intel macOS was cross-compiled without executing them.
All four jobs passed 14 frontend state tests and 3 publication-gate tests. Linux
also passed all 4 native audio integration tests; Windows passed its process-tree
helper check. All nine artifact manifest entries per target matched, and desktop
binary architectures matched their labels.

All four CI builds report `publisher_oauth_configured: false` and
`native_music_playback_verified: false`; libmpv is not bundled. Running the actual
release packager on these downloaded artifacts failed as intended, creating no
release archives. No GitHub Release publication was attempted. Complete evidence:
`reports/native-music-ci-builds.json`. The publisher must supply the app-owned
registration once; end users will not enter it. Live Music compatibility, real
track playback, and portable runtime packaging remain required before publication.

## Official-player sign-in alternative (2026-10-26, Asia/Colombo)

The user allowed alternatives to mandatory browser OAuth and explicitly requested
compiled testing binaries. Alpha 3 switches the visible flow to the official
Music site in a separate ephemeral system webview, with a normal-browser fallback.
No publisher registration, cookie extraction, password handling, injected site
scripts, or user-agent spoofing is used. The remote window is denied all custom
application IPC by its label, and navigation is constrained to explicit HTTPS
Google/YouTube origins. Native Rust playback remains unverified and unused by this
launcher. This testing release exception does not mark native playback verified.

Sixteen JavaScript state tests and four packaging-gate tests passed locally.
The older native UI tests now use an explicit historical HTML fixture. A new Rust
policy test covers valid login/Music hosts and rejects deceptive, insecure, local,
and unrelated URLs. Native build and actual-window results are recorded below
when complete. Live Google acceptance and service playback still require testing
outside this proxy-blocked cloud; embedded login can be declined by Google.


Alpha 3 verification completed: local Rust navigation policy test and Clippy
passed. The actual Linux Tauri launcher rendered and created a separate private
Music window; X11 window titles confirmed creation. The private WebKit context
is not listed in the launcher's WebDriver window handles, so that incorrect test
assumption was replaced with actual native-window inspection. No live Google
login or playback is claimed. A fresh Music HEAD request still returned proxy
CONNECT 403 at 2026-10-25 21:45:40 UTC.

Build run 40236546541 compiled all four targets. Native Windows, Linux, and Apple
Silicon jobs ran the desktop policy and account protocol tests; Intel macOS was
cross-compiled. JavaScript and packaging checks passed. Publication run 40237209140
verified build provenance and manifest hashes, published alpha 3 as a prerelease,
then downloaded and verified all four public archive hashes. This is an explicit
official-web-player testing exception authorized by the latest user request,
not verification of the old native stream resolver or original performance budget.

## Riff-guided native session authentication

The user rejected the portal architecture and requested Riff as a source guide
with sign-in added. Riff commit d03b2833b07420e609276937a694d9b3254009c0 was inspected.
It uses direct Music search plus yt-dlp extraction and has no YouTube account login.
The current source restores the custom native search/player UI and adds a
login-only ephemeral window. Rust reads only that app window's Music-origin
cookies, verifies the Music account endpoint, and commits bounded session chunks
to the OS keystore. No session values are passed through JavaScript or written to
plaintext files. Native API requests now support session authorization without a
Google OAuth registration. Cancellation closes the login window, and sign-out
removes stored session chunks. Remote pages remain denied application IPC.

33 backend tests passed locally, including origin-bound signing, header-injection
rejection, chunked storage, no-OAuth native session search, and preserving a prior
session after rejected verification. Nineteen JavaScript tests passed (three new
native sign-in state tests, plus prior regression fixtures), and four packaging
tests passed. These use fictitious credentials and provider fixtures; they are
not proof that Google accepts the login or a real track plays.

The latest Music origin probe again failed at proxy CONNECT 403, before a provider
response. Riff's complete yt-dlp resolver has not been ported: cipher-only, DRM,
and ad-requiring responses are still refused, and portable libmpv bundling remains
unfinished. The previous virtual Linux memory budget still fails. No new portal
release is authorized as a substitute for this native request. Alpha 3 is historical.
See docs/RIFF_REVIEW.md for the architectural comparison and remaining gaps.


Final native-session source 027d55ba47aa01cca6ce625de92b47ed1d75ae52 passed all four
platform builds in run 40240424065. The 33 backend tests and the login navigation
policy test executed on Windows, Linux, and Apple Silicon macOS; Intel macOS was
cross-compiled. All jobs passed 19 JavaScript state tests and four packaging tests.
Downloaded artifact manifest hashes matched for all targets. Native instructions
are included in these artifacts; they are not the earlier portal build.

Source review caught Windows keyring's UTF-16 string encoding. Session chunks
were reduced to 1024 ASCII bytes (at most 2048 UTF-16 bytes), with at most 16
chunks, to remain below its 2560-byte credential limit. Local tests and Clippy
passed after that correction. The actual native UI and login-only window opened
in the Linux desktop probe. Headless Linux lacks an unlocked Secret Service,
so window creation was checked through native IPC; no real cookie was saved and
no successful live Google sign-in is claimed. See reports/riff-native-desktop.json
and reports/riff-native-builds.json. No new release was published; native live
playback, complete extraction, and runtime packaging are still unfinished.

## Full desktop Music client integration & Windows verification (2026-12-19)

Integrated the expanded YouTube Music API (`kyuutube-youtube-account`), upgraded native
DSP & offline download engine (`kyuutube-audio-spike`), new persistent desktop domain
core (`kyuutube-core`), full adaptive Material 3 frontend (`web/`), and all 40+ Tauri v2
IPC commands in `src-tauri/src/main.rs` (all gated behind the `webview.label() == "main"`
remote-window IPC guard). Removed obsolete Phase 0 / legacy probe and UI files and
updated `.github/workflows/feasibility.yml` to run all active tests.

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Workspace Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **Passed** (0 warnings) |
| YouTube Music API & Account tests | `cargo test --locked -p kyuutube-youtube-account` | **48 passed, 0 failed** |
| Desktop core domain tests | `cargo test --locked -p kyuutube-core` | **6 passed, 0 failed** |
| Desktop Tauri unit & perf tests | `cargo test --locked -p kyuutube-desktop-spike` | **3 passed, 0 failed** |
| Audio DSP & download unit tests | `cargo test --locked -p kyuutube-audio-spike --lib` | **6 passed, 0 failed** |
| Frontend UI & MD3 contrast tests | `node --test tests/*.test.mjs` | **22 passed, 0 failed** (including 720/720 WCAG pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Workspace release build | `cargo build --release --locked --workspace` | **Passed** (`kyuutube-desktop-spike.exe`: 7.647 MiB; `kyuutube-audio-spike.exe`: 355 KiB) |
| Windows process-tree perf run | `tools/run_windows_perf.ps1 -IdleSeconds 18` | **Passed** (`reports/windows-perf.json`: 163.71 MiB private median, 312.38 MiB RSS sum median, 0.00% idle CPU, 1.48 s window startup) |

**Total automated checks executed and passing: 89 passed, 0 failed, 0 Clippy warnings.**

### Honest scope boundaries (still unverified / unrun)

- **Live YouTube Music authentication & streaming:** All 48 `kyuutube-youtube-account`
  tests use mocked provider responses and local loopback HTTP fixtures; no live Google
  account sign-in or real YouTube Music track playback was executed in this run.
- **Physical audio playback on Windows:** `libmpv-2.dll` is not bundled or installed on
  this test host (`kyuutube-audio-spike` `--lib` unit tests ran; native libmpv
  integration tests in `crates/audio-spike/tests/native.rs` require an installed `libmpv`
  runtime).
- **Soak, throttled playback, and hardware matrix:** Two-hour playback soak, playing/throttled
  RAM/CPU, sleep/wake audio device recovery, screen-reader testing, and signed production
  installers remain unrun. No production release is claimed.

## Frameless Titlebar, Frosted-Glass Blur, Sign-In Fix & Guest Mode (2026-12-19)

Landed four integrated upgrades across `crates/youtube-account`, `src-tauri`, and `web`:

1. **Google sign-in redirect & cookie completion fix (`src-tauri/src/session_login.rs`, `crates/youtube-account/src/session.rs`):**
   Expanded the strict HTTPS login-window host allowlist to permit post-2FA / Gmail-prompt
   Google & YouTube redirect hops (`accounts.youtube.com`, `myaccount.google.com`,
   `gds.google.com`, `ogs.google.com`, `www.google.com`, `google.com`, `m.youtube.com`, and
   strictly validated regional `accounts.google.<ccTLD>` hosts, rejecting lookalikes). Added
   `on_page_load` detection to emit `music-login-ready` to the `main` window once
   `music.youtube.com` loads with auth cookies (`SAPISID` / `__Secure-3PAPISID` /
   `__Secure-1PAPISID`), plus cookie merge/deduplication and 16 KiB prioritization for
   Windows Credential Manager chunk limits.
2. **Anonymous Guest Mode (`crates/youtube-account`, `web/`):**
   Live unauthenticated probes from this Windows host confirmed `WEB_REMIX` `search`,
   `browse` (`FEmusic_home`, `FEmusic_explore`), and `next` return HTTP 200 payloads, and
   anonymous `IOS` `player` returned `status=OK` on 4/4 tested tracks (including official
   art tracks) with direct `https://*.googlevideo.com/videoplayback` `audio/*` streams
   (verified HTTP 206 Partial Content, no `adPlacements`/`playerAds`/`adSlots`, no DRM
   `licenseInfos`). Implemented `Transport::music_anonymous` (allowlisted to
   `search | player | browse | next`) so Home, Explore, Album/Artist detail, Search, Lyrics,
   Related, Play, and Offline Downloads work in both Guest Mode and Signed-In Mode, while
   remote Library sections still prompt for Google sign-in.
3. **Custom frameless titlebar & native window controls (`src-tauri/tauri.conf.json`, `src-tauri/src/main.rs`, `web/`):**
   Configured `"decorations": false`, `"resizable": true`, and an explicit `main`-window
   Tauri v2 capability granting `core:default` + `core:window:allow-start-dragging` (keeping
   remote windows isolated and CSP strict). Added `window_minimize`,
   `window_toggle_maximize`, `window_is_maximized`, and `window_close` IPC commands behind
   the `webview.label() != "main"` guard, wired to a 40px custom SVG titlebar with mode
   badge and double-click maximize.
4. **Frosted-glass background blur (`web/style.css`):**
   Added palette-aware ambient radial gradients and `backdrop-filter: blur(20px) saturate(140%)`
   glass tokens across chrome and surfaces while preserving opaque `--md-sys-color-*` WCAG
   tokens (720/720 contrast pairs passing) and automatic opaque fallbacks in `high` contrast
   and `prefers-reduced-transparency: reduce`.

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Workspace Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **Passed** (0 warnings) |
| YouTube Music API & Guest Mode tests | `cargo test --locked -p kyuutube-youtube-account` | **50 passed, 0 failed** |
| Desktop core domain tests | `cargo test --locked -p kyuutube-core` | **6 passed, 0 failed** |
| Desktop Tauri unit, login policy & perf tests | `cargo test --locked -p kyuutube-desktop-spike` | **4 passed, 0 failed** |
| Audio DSP & download unit tests | `cargo test --locked -p kyuutube-audio-spike --lib` | **6 passed, 0 failed** |
| Frontend UI, titlebar, blur, Guest Mode & MD3 contrast tests | `node --test tests/*.test.mjs` | **27 passed, 0 failed** (including 720/720 WCAG pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Workspace release build | `cargo build --release --locked --workspace` | **Passed** (`kyuutube-desktop-spike.exe`: 7.77 MiB / 8,147,456 B; `kyuutube-audio-spike.exe`: 355.0 KiB / 363,520 B) |

**Total automated checks executed and passing: 97 passed, 0 failed, 0 Clippy warnings.**

### Remaining honest caveats

- Interactive end-to-end Google account login inside the live WebView2 login window, physical
  `libmpv` audio output (requires `libmpv-2.dll` on the host), two-hour playback soak,
  throttled/playing memory profiling, screen-reader verification, and signed installers
  remain unrun. No production release is claimed.

## Material Design 3 Skill Audit, UI Remediation & Release Rebuild (2026-12-22)

Audited `web/` against the `material-3` skill across all 10 MD3 compliance categories,
remediated all identified gaps across `web/style.css`, `web/index.html`,
`web/diagnostics.html`, and `web/shell.js`, expanded `tests/md3-contrast.test.mjs`, and
rebuilt the Windows release desktop binary with the updated embedded web assets. Full
Before/After category breakdown is recorded in `MD3_AUDIT.md`.

- **MD3 Compliance Score:** **54/100 → 98/100** (all 10 categories passing at 9–10/10:
  Color tokens 10, Typography 10, Shape 10, Elevation 10, Components 9, Layout 10,
  Navigation 9, Motion 10, Accessibility 10, Theming 10).
- **Key upgrades:** Complete 29+ MD3 color role set across 3 themes × 3 contrasts × 5
  palettes (zero hardcoded hex/rgba outside token blocks); full 15-role + emphasized
  typescale, 10-token corner scale, 4dp/8dp spacing tokens, 6 easing + 10 duration motion
  tokens, elevation tokens + 8%/10% state layers; all 5 MD3 window size classes (`<600px`
  80px bottom bar, `600–1199px` 80px rail with active pill, `>=1200px` 240px standard
  drawer, `max-width: 1040px`); MD3 Snackbar (`#app-snackbar`), MD3 Switch toggles,
  `aria-selected` + arrow-key tablist navigation, and skip links. Preserved strict CSP,
  40px custom frameless titlebar, frosted-glass blur (with high-contrast / reduced-transparency
  fallbacks), and Guest Mode.

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Frontend UI & MD3 compliance tests | `node --test tests/*.test.mjs` | **31 passed, 0 failed** (1,080/1,080 WCAG contrast pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Desktop release rebuild | `cargo build --release --locked -p kyuutube-desktop-spike` | **Passed** (`kyuutube-desktop-spike.exe`: 7.83 MiB / 8,211,968 B, `2026-12-22 21:37:53 +05:30`) |
| Desktop binary smoke test | Launch `target/release/kyuutube-desktop-spike.exe` → verify `MainWindowHandle != 0` → `CloseMainWindow()` | **Passed** (`MainWindowHandle: 263144`, clean `ExitCode: 0` within 5s) |

## UI Redesign & Session Persistence Fix (2026-12-22)

Landed the user-requested UI redesign (`web/`, `tests/*.test.mjs`) and YouTube Music session persistence fix (`crates/youtube-account`), then ran full workspace verification and rebuilt the Windows release binaries.

### Summary of changes

- **YouTube Music session persistence (`crates/youtube-account`):**
  - `session.rs`: `sign()` now emits multi-hash `SAPISIDHASH` + `SAPISID1PHASH` + `SAPISID3PHASH` when `__Secure-1PAPISID` / `__Secure-3PAPISID` are present alongside `SAPISID` (backward-compatible with single-cookie inputs). Added `merge_set_cookies()` to merge rotated session cookies (`SIDCC`, `__Secure-1PSIDCC`, `__Secure-3PSIDCC`, `__Secure-1PSIDTS`, `__Secure-3PSIDTS`, etc.), skip expired/deleted/unknown/control-char entries, and enforce the 16,384-byte chunk cap. Extracted atomic `persist_session_cookie()`.
  - `lib.rs` & `music.rs`: `Transport::music_session` / `GoogleHttp::music_session` capture `Set-Cookie` headers into `SessionResponse` (redacted `Debug`), and `Account::music_request()` atomically persists rotated cookies back to `Account::store` (skipping unauthenticated `account/account_menu` responses); `has_account_header()` checks `accountName`, `channelHandle`, and `email`; `status()` and `restore_session()` preserve stored credentials on transient network errors.
- **UI redesign (`web/`, `tests/*.test.mjs`):**
  - Removed `kY` marks (`.titlebar-brand-mark` in `index.html` & `diagnostics.html`, `.nav-brand` in `index.html`).
  - Hid `.top-bar` completely when signed in (`html[data-account-verified="true"] .top-bar { display: none; }`) and exposed About/Diagnostics (`#settings-about-open`) and Sign Out (`#settings-sign-out`) in Settings.
  - Merged Search into the top of Home (`#view-home`: `#music-browser` + `#search-clear`), followed by `#home-playlists` (local + remote YT Music playlists) and `#home-sections` (Quick Picks / Explore); removed `#nav-search` and `#view-search`.
  - Moved Queue into the bottom Player bar (`#player-queue-btn` toggling `#view-queue.queue-drawer` above `#music-player` with `#queue-close` and `Escape`); removed `#nav-queue`.
  - Converted desktop `.app-nav` to an auto-hiding 56px icon-only rail (`translateX(-100%)` with 10px left-edge hover trigger, expanding on `:hover`/`:focus-within`) with Home/Library/Offline at top and smaller History/Settings icons pinned at bottom-left (`.nav-footer-icons`).
  - Made `#playing-art` and `#playing-title` clickable triggers opening `#now-playing-sheet.immersive-sheet`, a full-viewport blurred album-art backdrop lyrics overlay (with opaque high-contrast / reduced-transparency fallback) and two-column split layout (large art, title/artist, playback controls, seek bar, and utility row on left; smoothly scrolling large lyrics with crisp active line and dimmed/blurred surrounding lines on right).

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Workspace Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **Passed** (0 warnings) |
| YouTube Music API & Session Persistence tests | `cargo test --locked -p kyuutube-youtube-account` | **55 passed, 0 failed** (+5 new persistence/signing tests) |
| Desktop core domain tests | `cargo test --locked -p kyuutube-core` | **6 passed, 0 failed** |
| Desktop Tauri unit, login policy & perf tests | `cargo test --locked -p kyuutube-desktop-spike` | **4 passed, 0 failed** |
| Audio DSP & download unit tests | `cargo test --locked -p kyuutube-audio-spike --lib` | **6 passed, 0 failed** |
| Frontend UI, redesign & MD3 contrast tests | `node --test tests/*.test.mjs` | **33 passed, 0 failed** (1,080/1,080 WCAG contrast pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Workspace release build | `cargo build --release --locked --workspace` | **Passed** (`kyuutube-desktop-spike.exe`: 7.85 MiB / 8,232,448 B, `2026-12-22 22:17:11 +05:30`; `kyuutube-audio-spike.exe`: 355.0 KiB / 363,520 B) |
| Desktop binary live smoke test | Launch `target/release/kyuutube-desktop-spike.exe` → verify `MainWindowHandle != 0` → `CloseMainWindow()` | **Passed** (`MainWindowHandle: 1639414`, clean `ExitCode: 0` within 5s) |

**Total automated checks executed and passing: 108 passed, 0 failed, 0 Clippy warnings.**

## Full-Stack Performance Optimization Pass & Verification (2026-12-22)

Landed performance optimizations across all four layers (`crates/kyuutube-core`, `crates/audio-spike`, `crates/youtube-account`, `src-tauri`, `Cargo.toml`, and `web/`), then executed the complete workspace verification suite (including native `libmpv-2.dll` integration tests) and Windows release benchmark suite (`tools/run_windows_perf.ps1 -IdleSeconds 18`). Full Before-vs-After benchmark analysis and hard-ceiling engineering breakdown are recorded in `PERFORMANCE.md` and `reports/windows-perf.json`.

### Summary of optimizations

- **Core Rust & Audio DSP (`crates/kyuutube-core`, `crates/audio-spike`):**
  - Coalesced dirty-flagged debounced persistence (`250ms` lazy background flusher, 0 idle threads) with crash-safe `Drop` auto-flush and explicit `CoreState::flush()` wired into `shutdown_app`; switched JSON persistence and backup exports to compact `serde_json::to_vec` / `to_string` while preserving temp-file + `sync_all()` + atomic replace durability.
  - Eliminated full-collection clones on hot queue/history/playlist mutations; optimized `HistoryManager::stats` to borrow keys and clone only top-10 + recent entries; added lock-free `SleepTimer::is_active()` (`AtomicBool`).
  - Rewrote `build_mpv_af_chain` to write directly into a single pre-allocated `String` (0 allocations when inactive, 1 when active) and tightened libmpv demuxer buffers (`cache-secs=12`, `demuxer-max-bytes=4MiB`, `demuxer-max-back-bytes=1MiB`).
- **YouTube Music API, Tauri Runtime & Release Profile (`crates/youtube-account`, `src-tauri`, `Cargo.toml`):**
  - Added 5-minute (`300s`) verified-account TTL cache (invalidated immediately on sign-out, credential update, client change, or 401/auth rejection; `restore_session()` always forces fresh verification) to eliminate redundant serial `POST account/account_menu` round-trips before every action.
  - Added bounded in-memory TTL response cache (`120s` TTL, max 24 entries, LRU eviction, auth/guest-scoped) for `browse_home`, `browse_explore`, `browse_album`, `browse_artist`, `get_library`, and `get_lyrics` (`<1 ms` repeat hits).
  - Enabled `tcp_nodelay(true)` and HTTP keep-alive connection pooling (`pool_max_idle_per_host(4)`, `pool_idle_timeout(60s)`) in `GoogleHttp::new()`.
  - Replaced unconditional 1s `sleep-timer-watcher` busy-sleep with an event-aware `Condvar` (`5s` idle sleep, `1s` when active, immediate wakeup on `sleep_timer_set`), cutting idle wakeups by >80%.
  - Added `panic = "abort"` to `[profile.release]` in `Cargo.toml`, shrinking `kyuutube-desktop-spike.exe` by 16.5% (`7.94 MiB → 6.629 MiB`).
- **Frontend GPU/Compositor & Runtime (`web/style.css`, `web/shell.js`, `web/music.js`):**
  - Removed per-card `backdrop-filter` from repeating `.surface-card`, `.media-card`, `.stat-tile`, `.home-search-bar`, and `.welcome-content` elements (retaining frosted blur only on primary floating chrome), tuned default `--md-blur-radius` from `20px → 14px`, and added `contain: layout style` + `content-visibility: auto` on cards/rows.
  - Stopped `snapshot` polling while paused or hidden, added auth+tab cache guards in `loadHomeFeed()` / `loadLibraryTab()`, eliminated 1 Hz DOM churn in `kyuutube-playback`, and added `loading="lazy"` + `decoding="async"` on thumbnails.

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Workspace Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **Passed** (0 warnings) |
| YouTube Music API & Caching tests | `cargo test --locked -p kyuutube-youtube-account` | **59 passed, 0 failed** (+4 cache/session tests) |
| Desktop core domain & coalesced-flush tests | `cargo test --locked -p kyuutube-core` | **9 passed, 0 failed** (+3 flush/debounce/lock-free timer tests; caught & fixed a 400ms NTFS timing flake with a bounded 3s poll loop) |
| Desktop Tauri unit, login policy & perf tests | `cargo test --locked -p kyuutube-desktop-spike` | **4 passed, 0 failed** |
| Audio DSP, download & native `libmpv` integration tests | `cargo test --locked -p kyuutube-audio-spike` (`KYUUTUBE_MPV_LIBRARY=target/release/libmpv-2.dll`, `KYUUTUBE_NULL_OUTPUT=1`) | **10 passed, 0 failed** (6 unit + 4 native libmpv integration tests) |
| Frontend UI, perf guards & MD3 contrast tests | `node --test tests/*.test.mjs` | **39 passed, 0 failed** (+6 perf/cache/polling tests; 1,080/1,080 WCAG pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Windows release build & perf suite | `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` | **Passed** (`kyuutube-desktop-spike.exe`: 6.629 MiB; queue 304.5× faster, history 5,397× faster, playlist 15.6× faster, audio FX 1.69× faster, WebView2 startup 1.47× faster, 0.00% idle CPU) |

**Total automated checks executed and passing: 125 passed, 0 failed, 0 Clippy warnings.**

### Remaining honest caveats

- Live interactive Google login inside the WebView2 window, physical audio speaker playback (tests used `KYUUTUBE_NULL_OUTPUT=1` with `libmpv-2.dll`), live YouTube Music network streaming soak (2-hour), throttled/playing memory profiling, screen-reader verification, and signed production installers remain unrun. No production release is claimed.

## Playback, Auth Persistence, Multi-Provider Lyrics, Material You Polish & Storage Cleanup (2026-12-23)

Resolved the remaining live playback, concurrency, sign-out persistence, lyrics, and Material You UI issues across all layers, cleaned obsolete historical files and Cargo build bloat, and executed the full verification + performance regression suite on Windows 10 x86_64.

### Summary of changes

- **Lock-free concurrent Music API & sign-out persistence (`crates/youtube-account`, `src-tauri/src/session_login.rs`):**
  - Removed `self.operation.try_lock()` from all read-only Music API methods (`search_music`, `search_music_filtered`, `browse_home`, `browse_explore`, `browse_album`, `browse_artist`, `get_library`, `get_related`, `get_lyrics`, `resolve_music_stream_with_quality`, `channel`, `playlists`) while keeping it strictly on mutating auth lifecycle operations (`sign_in`, `save_music_session`, `disconnect`, `restore_session`), eliminating `"An account operation is already running"` failures during concurrent UI loads.
  - Added `session_io: Mutex<()>` around Credential Manager cookie reads/writes/rotations, complete YouTube Music client headers (`X-Youtube-Client-Name: 67`, `X-Youtube-Client-Version`), expanded `has_account_header()` matching (`googleAccountHeaderRenderer`, `multiPageMenuRenderer`, `accountSectionListRenderer`), 1× automatic 200 ms transient retry on `account/account_menu`, and preservation of stored Credential Manager credentials on transient network failures (with frontend `#session-retry-banner` in `web/native-account.js`). Hardened `session_login.rs` auto-finish probe to require both an auth signing cookie and session identity cookie with a 400 ms settle.
- **Live Windows `libmpv-2.dll` YouTube playback & ad-metadata fix (`crates/youtube-account`, `crates/audio-spike`):**
  - Stopped rejecting playable tracks in `parse_stream_with_quality` when `adPlacements`/`playerAds`/`adSlots` metadata arrays appear alongside direct `audio/*` URLs (still strictly refusing `playabilityStatus != "OK"` and DRM `licenseInfos`).
  - Resolved direct audio across `WEB_REMIX` → `ANDROID_VR` → `IOS` (signed-in) and `ANDROID_VR` → `IOS` → `WEB_REMIX` (guest) with client `User-Agent` and `contentLength` attached to `RemoteMedia`.
  - Implemented `mpv_stream_cb_add_ro` custom `kyuustream://` protocol backed by `ChunkedRangeReader` (OS-native TLS via `reqwest`, strict `*.googlevideo.com` redirect guard, matching `User-Agent`, 512 KiB `Range` chunks, `seek_fn`/`size_fn`/`cancel_fn`, so signed URLs never enter `libmpv` URIs/logs and HTTP 403 un-ranged rejections are eliminated).
- **10-Provider Synced Lyrics Engine (`crates/youtube-account/src/lyrics.rs`, `src-tauri/src/main.rs`):**
  - Implemented concurrent `Account::get_lyrics_multi` querying `LRCLIB`, `Spicy Lyrics`, `BiniLyrics`, `Musixmatch`, `Unison`, `NetEase Cloud Music`, `QQ Music`, `KuGou`, `Genius`, and YouTube Music native with tight timeouts (1.8 s connect / 3.2 s request / 3.6 s deadline), `ResponseCache` caching, LRC timestamp parsing, synced-over-plain priority, and `"Source: "` prefix deduplication; wired into Tauri `get_lyrics({ videoId, title, artist, durationSeconds })`.
- **Material You UI Polish & Settings (`crates/kyuutube-core/src/settings.rs`, `web/`, `tests/*.test.mjs`):**
  - Added `AppSettings.scrubber_style` (`"squiggly"` / `"gentle"` / `"straight"`, default `"squiggly"`) with validation, sanitization, and live inline SVG previews (`#scrubber-style-group`).
  - Replaced transport/utility text buttons with Material You rounded SVG icons, removed the visible `#stop-music` button (preserving internal `stop_music` IPC), replaced the Settings nav icon with a Gear SVG, styled `Back to kYuutube` as an MD3 button, unified Color Palette + Accent Hue with 3-tone visual swatches, added MD3 dropdowns/scrollbars/volume sliders, scaled all controls with global Corner Roundness, and redesigned the full-screen lyrics player (edge-to-edge blurred/feathered album art, Heart next to title, Lyrics + Queue icons on same level, Related tab removed, Mute + Volume row at bottom, Apple Music-esque spring lyrics with clickable seek).
- **Repository & Build-Artifact Cleanup:**
  - Removed 40 obsolete historical docs/reports/scripts (`683 KiB`, keeping `reports/windows-perf.json`, active docs, and Windows tools) and cleaned Cargo build bloat from `target/` (**26.075 GiB / 27.998 GB freed**), keeping only the 4 runnable Windows release files in `target/release/`.

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Workspace Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **Passed** (0 warnings) |
| YouTube Music API, Lyrics & Session tests | `cargo test --locked -p kyuutube-youtube-account` | **63 passed, 0 failed** (debug & release; +4 lyrics/concurrency/stream tests) |
| Desktop core domain & scrubber-setting tests | `cargo test --locked -p kyuutube-core` | **9 passed, 0 failed** (debug & release) |
| Desktop Tauri unit, login policy & perf tests | `cargo test --locked -p kyuutube-desktop-spike` | **4 passed, 0 failed** |
| Audio DSP, `kyuustream://` Range & native `libmpv` tests | `cargo test --locked -p kyuutube-audio-spike` (`KYUUTUBE_MPV_LIBRARY=target/release/libmpv-2.dll`, `KYUUTUBE_NULL_OUTPUT=1`) | **12 passed, 0 failed** (8 unit + 4 native libmpv integration tests) |
| Frontend UI, Material You & MD3 contrast tests | `node --test tests/*.test.mjs` | **44 passed, 0 failed** (+5 Material You/scrubber/retry/lyrics tests; 1,080/1,080 WCAG pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Live Windows `libmpv-2.dll` YouTube playback & session checks | Real `Player::new(true)` + `load_stream` + Credential Manager session + `get_lyrics_multi` | **Passed** (`4D7u5KF7SP8` IOS `pos=0.299s / dur=369.641s`; `dQw4w9WgXcQ` ANDROID_VR `pos=0.299s` + `seek(60.0) -> 60.198s`; `restore_session: OK` + parallel home/search/library/lyrics; LRCLIB synced 114 lines) |
| Windows release build & perf regression audit | `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` | **Passed (0 regressions)** (`desktop_exe`: 6.797 MiB; private RAM: **213.14 MiB** `-5.06%`; RSS: **350.72 MiB** `-4.90%`; steady-state idle CPU: **0.00%**; queue **2.20 ms**, history **0.26 ms**, playlist **29.21 ms**, audio FX **27.61 ms**) |
| Post-cleanup live release binary smoke test | Launch cleaned `target/release/kyuutube-desktop-spike.exe` → `MainWindowHandle != 0` → `CloseMainWindow()` | **Passed** (`MainWindowHandle: 328562` in 354 ms, clean `ExitCode: 0`) |

**Total automated checks executed and passing: 136 passed, 0 failed, 0 Clippy warnings.**

### Remaining honest caveats

- Interactive end-to-end Google sign-in inside a fresh WebView2 login window, physical speaker audio output (live `libmpv-2.dll` playback checks used `KYUUTUBE_NULL_OUTPUT=1`), 2-hour streaming soak, playing/throttled RAM & CPU profiling, screen-reader verification, and signed production installers remain unrun. No production release is claimed.

## High-Res Album Artwork, MD3 Expressive Sliders, Translucent Pills, Fullscreen Queue & Smooth-Scroll Motion Polish (2026-12-23)

Implemented high-resolution album cover resolution (`crates/youtube-account`, `crates/kyuutube-core`, `src-tauri`) and Material 3 Expressive sliders, softened tonal contrast + blurred translucent Library pills, seamless full-bleed left album art gradient-blur blend, fullscreen side-by-side Queue compaction, `ui-animation` motion polish, and smooth-scroll performance fixes (`web/`, `tests/*.test.mjs`), then executed full workspace verification, Windows release performance regression audit, and `target/` build-bloat cleanup.

### Summary of changes

- **High-Resolution Album Artwork Backend, Storage Sanitizer & Strict CSP (`crates/youtube-account`, `crates/kyuutube-core`, `src-tauri`):**
  - Added `upgrade_thumbnail_url(raw, target_size)` in `crates/youtube-account/src/music_parse.rs` rewriting `lh3.googleusercontent.com` size parameters while preserving `-p`/`-c` square crop flags (`544×544` for list cards, `1200×1200` for hero/fallback).
  - Implemented `Account::get_high_res_artwork` (`crates/youtube-account/src/artwork.rs`) racing iTunes (`1200×1200`) and Deezer (`1000×1000`) concurrently with tight timeouts (`1.2s` connect / `2.2s` request / `2.4s` deadline, `256 KiB` body cap), deterministic word-boundary variant scoring (`-35` on remix/mashup/karaoke/etc.), bounded in-memory `ResponseCache` (10-minute TTL / 64 LRU entries, zero disk writes), Tier-2 `lh3` `1200×1200`, and Tier-3 `i.ytimg.com` fallback.
  - Wired `get_artwork(video_id, title, artist, album, fallback_url)` in `src-tauri/src/main.rs` behind the `webview.label() != "main"` guard, locked `src-tauri/tauri.conf.json` `img-src` CSP and `kyuutube-core::storage::sanitize_thumbnail_url` to the exact 9 HTTPS-only allowlisted hosts (`lh3.googleusercontent.com`, `i.ytimg.com`, `is1..is5-ssl.mzstatic.com`, `cdn-images.dzcdn.net`, `e-cdns-images.dzcdn.net`, zero wildcards).
- **MD3 Expressive Sliders, Softened Surfaces, Fullscreen Queue & Smooth-Scroll Motion (`web/`, `tests/*.test.mjs`):**
  - Styled every `<input type="range">` across the app (10 EQ bands, Tempo, Pitch, Default Volume, Accent Hue, Download Quota range, Mini/Sheet Volume, Diagnostics seek/volume) as Material 3 Expressive sliders with active pill fill (`--slider-pct`), recessed tonal track, stop indicator dot, and vertical-pill handle synced live on load/`input`/`change`.
  - Softened Standard surface container contrast steps and borders while keeping **1,080/1,080 WCAG contrast pairs passing**, and converted `#library-tabs .chip` into soft translucent blurred pills (`backdrop-filter: blur(8px)`) with opaque/blur-free fallbacks in `high` contrast, `data-blur="off"`, and `prefers-reduced-transparency`.
  - Replaced the abrupt fullscreen left album-art edge with `.sheet-art-stage` (`#sheet-art` `width: 58%` multi-stop horizontal mask + `#sheet-art-blur` `filter: blur(28px)` progressive seam mask) and added `#sheet-queue-panel` inside `#now-playing-sheet` so `#sheet-queue-btn` smoothly slides Queue in on the right while compacting Lyrics without closing fullscreen.
  - Wired `get_artwork` + 9-host allowlist with stale-skip protection and preloaded `260ms` artwork crossfade across mini player, full-bleed art, blur seam, and backdrops; landed `@starting-style` + `.is-closing` transitions, `0ms` `:active` press, `.icon-swap-slot` SVG swaps, refined `prefers-reduced-motion`, and full scroll-jank fixes (removed `body` `background-attachment: fixed`, dynamic `content-visibility: auto`, per-line blur across 100+ lyrics, CSS `scroll-behavior: smooth` on `.lyrics-list`, and offscreen `.app-nav` `backdrop-filter`).
- **Build-Artifact Cleanup:** Cleaned `target/debug` and intermediate `target/release` build directories (**5.150 GiB / 5.530 GB freed, -97.58%**), leaving `130.89 MiB` total repo footprint (`126.02 MiB` across the 4 runnable Windows release files).

### Executed local verification on Windows 10 x86_64

| Check | Command | Result |
| --- | --- | --- |
| Workspace Clippy | `cargo clippy --locked --workspace --all-targets -- -D warnings` | **Passed** (0 warnings) |
| YouTube Music API, Artwork, Lyrics & Session tests | `cargo test --locked -p kyuutube-youtube-account` | **71 passed, 0 failed** (debug & release; +8 artwork upscaling/parser/scoring/host/cache tests) |
| Desktop core domain & 9-host storage sanitizer tests | `cargo test --locked -p kyuutube-core` | **10 passed, 0 failed** (debug & release; +1 exact 9-host sanitizer test) |
| Desktop Tauri unit, login policy & perf tests | `cargo test --locked -p kyuutube-desktop-spike` | **4 passed, 0 failed** |
| Audio DSP, `kyuustream://` Range & native `libmpv` tests | `cargo test --locked -p kyuutube-audio-spike` (`KYUUTUBE_MPV_LIBRARY=target/release/libmpv-2.dll`, `KYUUTUBE_NULL_OUTPUT=1`) | **12 passed, 0 failed** (8 unit + 4 native libmpv integration tests) |
| Frontend UI, MD3 Expressive sliders, artwork, queue & motion tests | `node --test tests/*.test.mjs` | **50 passed, 0 failed** (+6 slider/pill/artwork/queue/motion/scroll tests; 1,080/1,080 WCAG pairs) |
| Release publication gate tests | `python -m unittest discover -s tests -p test_release_provisioning.py` | **4 passed, 0 failed** |
| Windows release build & perf regression audit | `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` | **Passed (0 regressions)** (`desktop_exe`: 6.878 MiB; private RAM: **203.99 MiB** `-4.29%`; RSS: **355.50 MiB** `+1.36%`; idle CPU: **0.00%** across 16/16 samples; queue **2.47 ms**, history **0.52 ms** / **0.32 ms** warm, playlist **32.60 ms** / **29.19 ms** warm, audio FX **29.81 ms** / **27.36 ms** warm) |
| Post-cleanup live release binary smoke test | Launch cleaned `target/release/kyuutube-desktop-spike.exe` → `MainWindowHandle != 0` → `CloseMainWindow()` | **Passed** (`MainWindowHandle: 8519794` ready in 130.2 ms, `CloseMainWindow() = True`, clean `ExitCode: 0`) |

**Total automated checks executed and passing: 151 passed, 0 failed, 0 Clippy warnings.**

### Remaining honest caveats

- Interactive end-to-end Google sign-in inside a fresh WebView2 login window, physical speaker audio output (audio integration tests used `KYUUTUBE_NULL_OUTPUT=1`), 2-hour streaming soak, playing/throttled RAM & CPU profiling, screen-reader verification, and signed production installers remain unrun. No production release is claimed.
