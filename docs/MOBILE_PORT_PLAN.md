# Kokis Mobile — 5-Phase Android & iOS Port Plan

**Kokis Mobile** ports the zero-framework YouTube Music client (`kokis-player`) to **Android** and **iOS** on top of Tauri v2 mobile, preserving the Rust core (`kyuutube-core`, `youtube-account`, `audio-spike`) while shipping **dual platform-native design systems** and **native background audio engines**.

- **Android (`data-platform="android"`, `data-design="material3"`)**: Material 3 tonal surfaces, dynamic artwork-driven and Material You accent colors, M3 bottom navigation bar with active pill indicator, `>= 48x48px` touch targets, predictive back gestures, and **Media3 / ExoPlayer** + `DynamicsProcessing` 10-band EQ.
- **iOS (`data-platform="ios"`, `data-design="liquid-glass"`)**: Optical translucent Liquid Glass (`web/liquid-glass.css`, plus optional native `UIGlassEffect` / `UIVisualEffectView` backing), specular edge highlights, concentric rounded corners, floating capsule tab bar & mini-player capsule, SF system font stack, spring motion, and **AVPlayer / AVAudioEngine** + `AVAudioUnitEQ`.
- **Desktop (`linux` / `macos` / `windows`, `data-design="material3"`)**: Visually unchanged, retaining `libmpv` playback and desktop window controls.

---

## Architecture Overview

```mermaid
flowchart TD
    subgraph UI["Shared Zero-Framework Frontend (web/)"]
        HTML["index.html (viewport-fit=cover, strict CSP)"]
        M3["style.css (Material 3 — Android & Desktop)"]
        LG["liquid-glass.css (Liquid Glass — iOS)"]
        JS["ui-common.js / shell.js / music.js / native-account.js"]
    end

    subgraph Tauri["Tauri v2 Shell (src-tauri / kokis-mobile)"]
        LIB["lib.rs (#[cfg_attr(mobile, tauri::mobile_entry_point)])"]
        INFO["get_platform_info() -> os, default_design, audio_backend"]
        ART["kyuuart custom protocol (kyuuart://localhost on WKWebView, http://kyuuart.localhost elsewhere)"]
        CAP["Scoped capabilities: main-core + desktop-window-controls"]
    end

    subgraph RustCore["Shared Rust Crates (crates/)"]
        CORE["kyuutube-core (queue, playlists, history, downloads, settings, sleep timer)"]
        ACCT["youtube-account (rustls on mobile, Account::with_store)"]
        AUDIO["audio-spike (AudioEngine trait, LoopbackStreamProxy, ChunkedRangeReader, TeeCacheWriter)"]
    end

    subgraph Android["Android Native Plugins (Kotlin)"]
        A_PLAYER["Media3 / ExoPlayer Foreground Service + MediaSession"]
        A_EQ["DynamicsProcessing (10-band EQ) + PlaybackParams"]
        A_KEY["Android Keystore SecretStore"]
        A_LOGIN["Isolated WebView Login Sheet"]
        A_UI["Material You Dynamic Palette + Predictive Back"]
    end

    subgraph IOS["iOS Native Plugins (Swift)"]
        I_PLAYER["AVPlayer / AVAudioEngine + MPRemoteCommandCenter"]
        I_EQ["AVAudioUnitEQ (10-band EQ) + AVAudioUnitTimePitch"]
        I_KEY["iOS Keychain SecretStore"]
        I_LOGIN["Isolated WKWebView Login Sheet"]
        I_UI["Optional UIGlassEffect / UIVisualEffectView + CarPlay"]
    end

    UI <-->|Tauri IPC (no cookies / no signed URLs)| Tauri
    Tauri --> CORE
    Tauri --> ACCT
    Tauri --> AUDIO

    AUDIO -->|"http://127.0.0.1:<port>/stream/<128b-token>/<seq>"| A_PLAYER
    AUDIO -->|"http://127.0.0.1:<port>/stream/<128b-token>/<seq>"| I_PLAYER
    AUDIO -.->|"Desktop libmpv"| Tauri

    A_PLAYER --> A_EQ
    I_PLAYER --> I_EQ
    A_KEY -.->|SecretStore| ACCT
    I_KEY -.->|SecretStore| ACCT
    A_LOGIN -.->|"Verified session"| ACCT
    I_LOGIN -.->|"Verified session"| ACCT
    A_UI -.-> UI
    I_UI -.-> UI
```

---

## Security & Platform Invariants

1. **Loopback audio proxy authentication**: `LoopbackStreamProxy` binds strictly to `127.0.0.1:0` with a 128-bit random hex token generated via `getrandom::fill`. Requests validate the token in constant time (`403 Forbidden` on mismatch), active sequence ID (`404 Not Found` on stale/unknown), and HTTP method (`GET`/`HEAD` only, `405` otherwise). Signed upstream `googlevideo.com` URLs are never logged or returned to JavaScript or WebViews.
2. **Cookies never cross JS IPC**: Account session cookies are captured inside isolated native login WebViews (`WebView` on Android, `WKWebView` on iOS), verified in Rust, and persisted directly into **Android Keystore** or **iOS Keychain** via `Account::with_store`. Remote login surfaces cannot invoke Tauri app commands.
3. **Strict WebView CSP & zero HTML injection**: All HTML keeps zero inline `<style>`, zero inline `<script>`, zero `style="..."`, zero `on*="..."`. All JS keeps zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/`document.write`. `tauri.conf.json` allows `kyuuart://localhost` in `img-src` (for WKWebView) and `https://ipc.localhost` in `connect-src`.
4. **Dual design isolation**: `web/liquid-glass.css` scopes 100% of selectors (including inside `@media` blocks) under `html[data-design="liquid-glass"]`. Desktop `material3` remains visually untouched.
5. **Accessibility parity**: Both Material 3 and Liquid Glass implement full fallbacks for `prefers-reduced-transparency: reduce`, `prefers-contrast: more`, `prefers-reduced-motion: reduce`, `data-blur="off"`, and `data-contrast="high"`.

---

## 5-Phase Rollout Plan

### Phase 1 — Shared Mobile Foundation & Dual Design Systems *(Completed)*
- **Audio decoupling (`crates/audio-spike/`)**:
  - Gate `libloading` / `libmpv` behind `mpv-backend` default feature; add `rustls` TLS on Android/iOS targets.
  - Export `AudioEngine` trait and `LoopbackStreamProxy` (`127.0.0.1:0`, constant-time 128-bit token, HTTP/1.1 Range `206` including `bytes=0-1` AVPlayer probes, `HEAD`, `403`/`404`/`405`/`416`, `ChunkedRangeReader` 403 lease-refresh rotation, sequential `TeeCacheWriter`).
- **Account decoupling (`crates/youtube-account/`)**:
  - Target-gate `webbrowser` and desktop `keyring`; switch mobile TLS to `rustls`.
  - Expose `Account::with_store(app_client, Box<dyn SecretStore>)` for Phase 3 Keystore/Keychain plugins.
- **Tauri v2 mobile crate layout (`src-tauri/`)**:
  - Convert to `lib.rs` (`#[cfg_attr(mobile, tauri::mobile_entry_point)] pub fn run()`) + thin `main.rs`.
  - Rename identity to `Kokis Mobile` (`com.thxrul.kokis.mobile`), split capabilities (`main-core` vs desktop-only `desktop-window-controls`), and add `kyuuart://localhost` + `https://ipc.localhost` CSP entries.
  - Register `get_platform_info()` returning `{ os, is_mobile, default_design, audio_backend }`.
- **Dual frontend design systems (`web/`)**:
  - `viewport-fit=cover`, `data-design="material3"` default on `<html>`, `liquid-glass.css` linked after `style.css`.
  - `web/ui-common.js`: `cachedArtSrc(safeUrl, platformOverride)` routes Apple WKWebView (`ios`/`macos`) to `kyuuart://localhost/img?u=...` and Android/Windows/Linux to `http://kyuuart.localhost/img?u=...`.
  - `web/style.css`: mobile safe-area insets, `--titlebar-height: 0px`, hidden `#app-titlebar`, Android `48x48px` touch targets, and `#now-playing-sheet.lyrics-focus.focus-bar-visible #sheet-focus-bar`.
  - `web/liquid-glass.css`: strictly scoped iOS Liquid Glass optical tokens (`dark`/`black`/`light`), floating capsule tab bar, floating mini-player capsule, specular rims, concentric radii, SF font stack, spring curves, and all 5 accessibility fallbacks.
  - `web/shell.js`: `applyPlatformDesign(info)` (with `localStorage['kokis.designOverride']`), `get_platform_info` call with graceful fallback, and touch tap-to-toggle `focus-bar-visible` in lyrics focus mode.

### Phase 2 — Native Background Audio Plugins (Media3/ExoPlayer & AVPlayer) *(Implemented — host & Android cross-compile verified; on-device Emulator/iOS Simulator runtime smoke pending Phase 5 `tauri android/ios init`)*
- **Android (Kotlin Tauri plugin — `plugins/tauri-plugin-kokis-audio/android/`)**:
  - Implemented `MediaSessionService` foreground service backed by **Media3 / ExoPlayer** (`KokisAudioPlugin.kt`, `KokisPlaybackService.kt`, `network_security_config.xml` restricting cleartext strictly to `127.0.0.1`).
  - Consumes `LoopbackStreamProxy` URLs (`http://127.0.0.1:<port>/stream/<token>/<seq>`) with custom `DataSource` timeouts and clean cancellation on track switch.
  - Exposes `MediaSession` lock-screen/notification controls, audio focus ducking/pause on unplug (`ACTION_AUDIO_BECOMING_NOISY`), and Bluetooth/Android Auto metadata.
  - Wired **10-band EQ** via `android.media.audiofx.DynamicsProcessing` (31 Hz–16 kHz) plus `PlaybackParameters` for tempo & pitch, loudness normalization, and gapless transitions.
- **iOS (Swift Tauri plugin — `plugins/tauri-plugin-kokis-audio/ios/`)**:
  - Configured `AVAudioSession` (`.playback` category + background audio `Info.plist.snippet.xml` with `UIBackgroundModes: audio` and `NSAllowsLocalNetworking: true`).
  - Streams via **AVPlayer** / **AVAudioEngine** (`AVAudioUnitEQ` 10-band parametric EQ + playback rate/pitch) with `MPRemoteCommandCenter` & `MPNowPlayingInfoCenter` lock screen, Control Center, Dynamic Island, AirPods gestures, and interruption handling.
- **Rust bridge (`plugins/tauri-plugin-kokis-audio/` & `src-tauri/src/lib.rs`)**:
  - Replaced all Phase 1 mobile `Audio` stubs with `MobileAudioEngine` (backed by `LoopbackStreamProxy` + native plugin) while preserving 100% desktop `libmpv` behavior and sharing queue/history/sleep-timer/offline-cache/prefetch orchestration in Rust.
  - Wired `kokis-audio://remote-action` lockscreen/Bluetooth event handling in `web/shell.js` (`handleRemoteAudioAction`).
  - Host and Android `aarch64-linux-android` cross-compile verified; on-device Android Emulator and iOS Simulator runtime smoke testing remains pending Phase 5 `tauri android/ios init`.

### Phase 3 — Secure Credential Storage & In-App Mobile Login *(Implemented — host & Android ARM64 cross-compile verified; on-device Keystore/Keychain & login sheet smoke pending Phase 5 `tauri android/ios init`)*
- **Android Keystore `SecretStore` & isolated WebView login (`plugins/tauri-plugin-kokis-auth/android/`)**:
  - Encrypts session payloads with an AES-256-GCM key held in `AndroidKeyStore` (with AAD and zero plaintext fallback), bridged to Rust `Account::with_store` via `MobileSecretStore`.
  - Isolated native **WebView login sheet** (ephemeral cookie store cleared on cancel/sign-out, strict HTTPS login host allowlist, zero `addJavascriptInterface` bridges to Tauri IPC); extracts verified cookies natively into Rust and emits cookie-free `login-ready` -> `music-login-ready`.
- **iOS Keychain `SecretStore` & isolated `WKWebView` login (`plugins/tauri-plugin-kokis-auth/ios/`)**:
  - Stores session data in Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, no iCloud sync, no plaintext fallback), bridged to Rust `Account::with_store` via `MobileSecretStore`.
  - Isolated **`WKWebView` login sheet** backed by `WKWebsiteDataStore.nonPersistent()` (strict HTTPS login host allowlist, zero `WKScriptMessageHandler` bridges to app JS); extracts verified session cookies natively into Rust.
- **Rust auth plugin & mobile export wiring (`plugins/tauri-plugin-kokis-auth/`, `src-tauri/src/lib.rs`, `src-tauri/src/session_login.rs`)**:
  - Shared cross-platform `session_login::shared` cookie sanitization and prioritized header builder; replaced all Phase 1 `MOBILE_LOGIN_STUB_ERR` stubs with `tauri_plugin_kokis_auth::KokisAuthExt`.
  - Mobile `Account` initialized in `.setup()` with `Account::with_store(publisher_client(), Box::new(MobileSecretStore::new(...)))` while keeping desktop `Account::new` untouched.
  - Offline downloads stay in app-private sandboxed storage (`app_local_data_dir`), while mobile `download_track_direct` exports verified audio files through `tauri-plugin-kokis-auth`'s native Android MediaStore / iOS Files exporter.

### Phase 4 — Platform-Native Polish, Gestures & Ecosystem Integrations *(Implemented — host & Android ARM64 cross-compile verified; on-device Emulator/Auto & iOS Simulator/CarPlay runtime smoke pending Phase 5 `tauri android/ios init`)*
- **Android (Material 3 Expressive — `plugins/tauri-plugin-kokis-platform/android/`)**:
  - Extracts **Material You** wallpaper seed palette (`system_accent{1,2,3}_500` on API 31+, graceful nulls on API 24–30) and blends cleanly with cover-art accent colors in `web/shell.js` (`applySystemAppearance` + OKLCH `rgbToOklch` / `nearestPaletteForHue`).
  - Implemented **predictive back** (`KokisBackNavigationController`: API 33+ `OnBackInvokedCallback` registered only when `canGoBack == true`, API 24–32 `OnBackPressedCallback` fallback) unwinding context menus -> dialogs -> fullscreen queue -> lyrics focus -> cover fullscreen -> fullscreen player -> queue drawer -> detail view -> non-home views -> native exit (`handleMobileBackNavigation` / `platform_set_can_go_back`).
  - Wired zero-permission haptic feedback (`decorView.performHapticFeedback`), edge-to-edge system bar icon contrast (`WindowInsetsControllerCompat` via `platform_set_system_bars`), adaptive tablet/foldable rail layout (`@media (min-width: 600px)` anchored to `env(safe-area-inset-top)`), native Share Sheet (`Intent.ACTION_SEND`), and **Android Auto** media browser tree (`KokisAutoBrowseTree` synced via `platform_sync_automotive`).
- **iOS (Liquid Glass — `plugins/tauri-plugin-kokis-platform/ios/`)**:
  - Optional native `UIGlassEffect` (iOS 26+ runtime dispatch) / `UIVisualEffectView` underlay (`KokisLiquidGlassBackdrop`) pinned behind `WKWebView`'s floating capsule zone (`platform_configure_liquid_glass` + `html[data-design="liquid-glass"][data-native-glass="true"]`), gracefully falling back to `web/liquid-glass.css` optical layers on earlier iOS versions, `blur="off"`, `contrast="high"`, or Reduce Transparency.
  - Added swipe-down dismiss gesture on fullscreen `#now-playing-sheet` (with `.sheet-drag-handle` pill and `.sheet-dragging` zero-transition tracking) and horizontal mini-player swipe track skip, native `UIImpactFeedbackGenerator` / `UISelectionFeedbackGenerator` haptics, Dynamic Type scaling (`--kyuu-dynamic-type-scale` clamped `0.85..=1.5`), **CarPlay** (`KokisCarPlayManager` / `KokisCarPlaySceneDelegate` with `CPTabBarTemplate`, `CPListTemplate`, `CPNowPlayingTemplate`), and native Share Sheet (`UIActivityViewController`).
  - Added **Interface style** Settings toggle (`#design-system-group`: `Auto` / `Material 3` / `Liquid Glass`) persisting `kokis.designOverride` and synchronizing `data-design` and native iOS glass live.

### Phase 5 — Performance Profiling, Release Signing & CI/CD Distribution
- **Performance targets**:
  - Cold start to interactive Home `< 1.2s` on mid-range devices; audio start `< 400ms` warm.
  - Steady 60/120 Hz scrolling with bounded backdrop-filter layers (no per-row GPU blur readbacks).
  - Battery/thermal audit during 30-min screen-off background playback + lyrics view.
- **CI/CD Build Workflows (`.github/workflows/`)**:
  - **Android (`ubuntu-latest`)**:
    - Install Rust targets (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`), Android SDK/NDK, Java 17, Node 22.
    - Run `cargo check/test -p kyuutube-audio-spike --no-default-features`, `node --test tests/*.test.mjs`, and `cargo tauri android build --apk --aab`.
    - Sign release AAB/APK with GitHub Secrets keystore (debug-signed artifact on PRs) and publish `SHA256SUMS.txt`.
  - **iOS (`macos-15`)**:
    - Install Rust targets (`aarch64-apple-ios`, `aarch64-apple-ios-sim`), Xcode 16+, CocoaPods (if needed), Node 22.
    - Run simulator build (`cargo tauri ios build --target aarch64-apple-ios-sim`) on PRs and archive/export signed `.ipa` via App Store Connect API key / provisioning profile on release tags, plus `SHA256SUMS.txt`.
- **Store / sideload readiness**:
  - App icons (adaptive icon XML + monochrome layer on Android; `AppIcon.appiconset` on iOS), privacy manifests (`PrivacyInfo.xcprivacy`), background audio entitlements (`UIBackgroundModes: audio`), and end-to-end smoke checks on physical hardware.
