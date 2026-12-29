# Kokis Mobile — Pre-Release & Physical Hardware Verification Checklist

Use this checklist before tagging a mobile release (`v*`), uploading to Google Play / TestFlight, or publishing sideloadable APK/IPA bundles. Every item should be verified on at least one physical Android device (API 31+ recommended, plus API 24–30 fallback spot-check) and one physical iPhone (iOS 15–18 and/or iOS 26+).

---

## 1. Automated Pre-Flight Gate (Required Before Device Testing)

Run all repository gates from the workspace root and confirm 100% pass:

- [ ] **Rust mobile-decoupled audio crate**:
  ```bash
  cargo check -p kyuutube-audio-spike --no-default-features
  cargo test -p kyuutube-audio-spike --no-default-features
  cargo clippy -p kyuutube-audio-spike --no-default-features --lib --tests -- -D warnings
  ```
- [ ] **Rust workspace tests & strict Clippy** (Linux host with system `libmpv` and null output):
  ```bash
  KYUUTUBE_MPV_LIBRARY=/usr/lib/x86_64-linux-gnu/libmpv.so.2 KYUUTUBE_NULL_OUTPUT=1 cargo test --workspace
  cargo clippy --workspace --all-targets -- -D warnings
  ```
- [ ] **Multi-ABI Android Rust + NDK check** (`aarch64-linux-android`, `x86_64-linux-android`, `armv7-linux-androideabi`):
  ```bash
  bash tools/check_android_rust.sh
  ```
- [ ] **Frontend JS unit & security tests**:
  ```bash
  node --test tests/*.test.mjs
  ```
- [ ] **Python packaging, asset & release-bundler tests**:
  ```bash
  python3 -m unittest discover -s tests -p "test_*.py"
  ```
- [ ] **Performance & CSS GPU/battery budget gate**:
  ```bash
  node tools/bench_frontend.mjs
  node tools/bench_mobile.mjs --check-budgets
  ```
- [ ] **CI workflows green**: `.github/workflows/ci-verify.yml`, `.github/workflows/android-build.yml`, and `.github/workflows/ios-build.yml` pass cleanly with zero secret leakage.

---

## 2. Android Physical Device & Store Release Checklist

### 2.1 Project Generation, Icons & Security Manifests
- [ ] **Initialize & patch Android project**:
  ```bash
  cargo tauri android init
  python3 tools/configure_mobile_project.py --android
  python3 tools/configure_mobile_project.py --android --check
  ```
- [ ] **SDK floor**: Confirm `src-tauri/tauri.conf.json` declares `bundle.android.minSdkVersion: 24` and generated Gradle config preserves `minSdk = 24`.
- [ ] **Adaptive & monochrome launcher icons**:
  - Verify `mipmap-anydpi-v26/ic_launcher.xml`, `ic_launcher_round.xml`, `drawable/ic_launcher_background.xml`, and all 5 density sets (`mdpi`..`xxxhdpi`) are installed in `app/src/main/res/`.
  - On a physical Android 13+ device, enable **Themed icons** (Material You) and verify `ic_launcher_monochrome.png` tints cleanly; disable Themed icons and check circular, squircle, and rounded-square launcher masks for zero clipped foreground art.
- [ ] **Loopback-only cleartext policy**:
  - Confirm `AndroidManifest.xml` has `android:networkSecurityConfig="@xml/network_security_config"` and `android:usesCleartextTraffic="false"`.
  - Confirm `res/xml/network_security_config.xml` blocks cleartext globally and permits HTTP **only** for `127.0.0.1` (Rust's authenticated `LoopbackStreamProxy`).
- [ ] **Zero unnecessary permissions**: Confirm the merged APK manifest contains no `VIBRATE`, `READ_EXTERNAL_STORAGE`, or `WRITE_EXTERNAL_STORAGE` permissions.

### 2.2 Background Audio, Media3 & DSP
- [ ] **Media3 foreground service & notification**: Start playback, lock the screen, and swipe away the app task card (or background for >5 min). Verify `KokisPlaybackService` keeps playing uninterrupted with live title, artist, album art, seek bar, play/pause, next, and previous controls in the media notification and lock screen.
- [ ] **Bluetooth / AVRCP & headphone unplug**:
  - Pair Bluetooth headphones or a car stereo: verify play/pause, next, previous, and track metadata sync via `MediaSession` (`kokis-audio://remote-action`).
  - Unplug wired headphones or disconnect Bluetooth mid-track: verify immediate automatic pause (`ACTION_AUDIO_BECOMING_NOISY`).
  - Trigger an incoming voice call or navigation prompt: verify clean audio focus pause/ducking and resume afterward.
- [ ] **`DynamicsProcessing` 10-band EQ & audio FX**:
  - Open Settings -> Audio FX, toggle 10-band EQ (31 Hz–16 kHz) across presets (`bass_boost`, `vocal`, custom sliders) and confirm audible real-time changes with zero pops/clipping.
  - Test tempo & pitch (`PlaybackParameters`), loudness normalization, skip-silence, and gapless transition between two consecutive album tracks.
- [ ] **HTTP 403 mid-stream lease rotation**: Play a long track (>10 min) or switch networks (Wi-Fi -> cellular) mid-stream; confirm `ChunkedRangeReader` refreshes the upstream lease seamlessly via `LoopbackStreamProxy` without cutting off playback or exposing signed `googlevideo.com` URLs in Logcat or WebView DevTools.

### 2.3 Credentials, Login & Offline Storage
- [ ] **Isolated WebView login sheet**:
  - Sign in via the native login sheet, verify YouTube Music library tabs (Likes, Playlists, Uploads, Podcasts) load, and confirm **zero** cookies appear in `document.cookie`, `localStorage`, or WebView DevTools of the main Tauri WebView.
  - Cancel a login mid-flow and sign out later: verify ephemeral WebView login cookies are wiped cleanly.
- [ ] **Android Keystore persistence across reboot**:
  - Sign in, force-stop the app, **reboot the physical phone**, relaunch Kokis Mobile, and verify the account session restores automatically from `AndroidKeyStore` (AES-256-GCM) with zero re-login prompt and zero plaintext credentials in app data (`adb shell run-as com.thxrul.kokis.mobile ls -la files/`).
- [ ] **Offline downloads & MediaStore export**:
  - Download a track for offline playback, enable Airplane Mode, and verify playback succeeds after SHA-256 integrity verification.
  - Export a track via direct download (`download_track_direct`) and verify it appears in the system Music/Downloads collection via MediaStore.

### 2.4 Material 3 UX, Predictive Back & Android Auto
- [ ] **Material You dynamic palette**: On Android 12+ (API 31+), change system wallpaper color and verify app surfaces/accent respond when Dynamic Colors is enabled and no active cover-art override is set; verify clean fallback on API 24–30.
- [ ] **Edge-to-edge system bars**: Switch between Dark, AMOLED Black, and Light themes and verify status bar & gesture navigation bar icon contrast updates immediately without overlapping content (`env(safe-area-inset-*)`).
- [ ] **API 33+ predictive back gesture**:
  - Confirm `android:enableOnBackInvokedCallback="true"` in `AndroidManifest.xml`.
  - Verify edge-back swipe unwinds in exact priority order: context menu -> Settings/History/About/Picker dialogs -> fullscreen queue -> lyrics focus -> cover fullscreen -> Now Playing sheet -> queue drawer -> detail view -> non-home tab -> root Home.
  - At root Home with all overlays closed (`canGoBack == false`), verify Android 13/14/15 predictive back-to-home animation previews the launcher smoothly.
- [ ] **Touch targets & tablet/foldable layout**: Verify primary nav and transport controls meet `>= 48×48dp`; test rotation or a `>= 600dp` tablet/foldable screen for adaptive navigation rail layout.
- [ ] **Native Share Sheet**: Share a track and confirm the shared URL is `https://music.youtube.com/watch?v=<id>` (never a `googlevideo.com` media link).
- [ ] **Android Auto browse tree**: Connect to Android Auto (physical head unit or Google Desktop Head Unit `desktop-head-unit`) and verify **Up Next**, **Playlists**, and **Downloads** browse cleanly, artwork loads from allowlisted hosts only, and tapping an item starts playback (`kokis-platform://automotive-play`).

### 2.5 Android Release Signing & Packaging
- [ ] **Play Store AAB build**:
  - Configure `keystore.properties` locally (never committed) or CI GitHub Secrets (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`).
  - Run `cargo tauri android build --aab`, verify release signature with `apksigner` / `jarsigner -verify -verbose -certs`, and confirm Google Play App Signing / Play Console pre-launch report passes on `arm64-v8a`, `armeabi-v7a`, and `x86_64`.
- [ ] **Sideloaded APK + checksum verification**:
  - Run `cargo tauri android build --apk` (signed release APK) and package with:
    ```bash
    python3 tools/package_mobile_release.py \
      --platform android --version <semver> --commit "$(git rev-parse HEAD)" \
      --out dist/android --signed <path/to/app-release.apk> <path/to/app-release.aab>
    python3 tools/package_mobile_release.py --verify dist/android
    ```
  - Verify `SHA256SUMS.txt` and `BUILD_INFO.json` (`"signed": true, "preview_unsigned": false`) and test clean install + upgrade over previous version via `adb install -r`.

---

## 3. iOS Physical Device & Store Release Checklist

### 3.1 Project Generation, Icons, Privacy & Info.plist
- [ ] **Initialize & patch iOS project** (on macOS with Xcode 16+):
  ```bash
  cargo tauri ios init
  python3 tools/configure_mobile_project.py --ios
  # Optional, only when Apple CarPlay Audio entitlement is approved for your App ID:
  # python3 tools/configure_mobile_project.py --ios --enable-carplay
  python3 tools/configure_mobile_project.py --ios --check
  ```
- [ ] **SDK floor**: Confirm `src-tauri/tauri.conf.json` declares `bundle.iOS.minimumSystemVersion: "15.0"` and Xcode Deployment Target is `15.0`.
- [ ] **Opaque 1024×1024 `AppIcon.appiconset`**:
  - Verify `Assets.xcassets/AppIcon.appiconset/Contents.json` and every PNG (including `AppIcon-1024.png`) are `RGB` with **zero alpha channel** (prevents App Store Connect ITMS-90717 rejection).
  - Verify crisp home-screen, Spotlight, and Settings icons on device.
- [ ] **Apple Privacy Manifest (`PrivacyInfo.xcprivacy`)**:
  - Confirm `PrivacyInfo.xcprivacy` is included in the iOS target's **Copy Bundle Resources** phase.
  - Verify `NSPrivacyTracking = false`, empty `NSPrivacyTrackingDomains` and `NSPrivacyCollectedDataTypes`, and declared required-reason APIs (`C617.1` FileTimestamp, `E174.1` DiskSpace, `CA92.1` UserDefaults).
- [ ] **`Info.plist` required keys**:
  - `UIBackgroundModes`: contains `"audio"` (and Xcode Background Modes capability enabled).
  - `NSAppTransportSecurity`: `NSAllowsLocalNetworking = true` (no `NSAllowsArbitraryLoads`).
  - `UIFileSharingEnabled = true` and `LSSupportsOpeningDocumentsInPlace = true` (Files app exports).
  - `ITSAppUsesNonExemptEncryption = false`.
- [ ] **Swift plugin unit tests (macOS)**:
  ```bash
  swift test --package-path plugins/tauri-plugin-kokis-audio/ios
  swift test --package-path plugins/tauri-plugin-kokis-auth/ios
  swift test --package-path plugins/tauri-plugin-kokis-platform/ios
  ```

### 3.2 Background Audio, AVPlayer & DSP
- [ ] **`AVAudioSession` background audio**: Start playback, lock the iPhone, and switch to another app; verify uninterrupted playback with `AVAudioSession` `.playback` category.
- [ ] **`MTAudioProcessingTap` 10-band EQ & audio FX**:
  - Adjust 10-band EQ (`31..16000 Hz`, `-12..+12 dB`), loudness normalization, skip-silence, and tempo/pitch live during playback; verify clean DSP output via `Accelerate`/`vDSP` with zero audio glitches or memory growth.
- [ ] **Now Playing, Dynamic Island & AirPods**:
  - Verify `MPNowPlayingInfoCenter` populates artwork (from the 9-host HTTPS allowlist only), title, artist, elapsed time, and duration on the Lock Screen, Control Center, and Dynamic Island.
  - Verify `MPRemoteCommandCenter` play/pause, next, previous, and scrubber seek work from Lock Screen and AirPods stem gestures.
  - Remove AirPods / disconnect Bluetooth or take a phone call: verify immediate pause on route change (`oldDeviceUnavailable`) and clean recovery after audio session interruption ends.
- [ ] **HTTP 403 mid-stream rotation**: Play a long track across Wi-Fi/cellular handoff and confirm `LoopbackStreamProxy` (`bytes=0-1` probe + chunked Range + 403 refresh) recovers transparently without stalling `AVQueuePlayer`.

### 3.3 Credentials, Login & Files Export
- [ ] **Non-persistent `WKWebView` login sheet**:
  - Sign in through the isolated `WKWebView` modal (`WKWebsiteDataStore.nonPersistent()`), verify signed-in library loads, and confirm zero session cookies exist in the main `WKWebView` JS context (`document.cookie`, `localStorage`).
  - Verify closing/canceling the login sheet discards ephemeral website data cleanly.
- [ ] **Keychain persistence across reboot**:
  - Sign in, swipe-kill the app from App Switcher, **reboot the physical iPhone**, unlock once, relaunch Kokis Mobile, and confirm session restores from Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, service `com.thxrul.kokis.mobile.auth`) without prompting for login and without syncing to iCloud Keychain.
- [ ] **Offline downloads & Files app export**:
  - Verify offline verified download playback in Airplane Mode.
  - Export a track and confirm it appears in the iOS **Files** app under **On My iPhone -> Kokis Mobile** and in the `UIDocumentPickerViewController` export sheet.

### 3.4 Liquid Glass, Gestures, Accessibility & CarPlay
- [ ] **Liquid Glass optical + native underlay**:
  - Confirm iOS defaults to `data-design="liquid-glass"` with floating capsule tab bar and floating mini-player capsule above the Home Indicator (`env(safe-area-inset-bottom)`).
  - Verify `KokisLiquidGlassBackdrop` activates (`data-native-glass="true"`) using runtime `UIGlassEffect` on iOS 26+ or `UIVisualEffectView` (`UIBlurEffect`) on iOS 15–18 without obstructing touches.
  - Toggle Settings -> **Interface style** (`Auto` / `Material 3` / `Liquid Glass`) and confirm instant switching and persistence across relaunch.
- [ ] **Reduce Transparency, Reduce Motion, High Contrast & Dynamic Type**:
  - Toggle **Settings -> Accessibility -> Display & Text Size -> Reduce Transparency** on iOS while the app is open: confirm `KokisLiquidGlassBackdrop` tears down immediately, `webView.isOpaque` restores to `true`, and `web/liquid-glass.css` switches to solid surfaces with readable contrast.
  - Toggle **Reduce Motion** and **Larger Text (Dynamic Type)**: confirm spring press/scale animations flatten and typography scales cleanly within clamped bounds (`0.85..=1.5`) without clipping buttons.
- [ ] **Swipe gestures & haptics**:
  - Swipe down on the fullscreen `#now-playing-sheet` drag handle to dismiss smoothly; swipe left/right on the floating mini-player capsule to skip next/previous track.
  - Verify crisp UIKit `UIImpactFeedbackGenerator` / `UISelectionFeedbackGenerator` haptics on nav tabs, play/pause, sheet transitions, and swipe skip.
  - Test native `UIActivityViewController` Share Sheet on iPhone and iPad popover positioning (confirm `music.youtube.com` link only).
- [ ] **Optional CarPlay (`--enable-carplay`)**:
  - When enabled with an approved `com.apple.developer.carplay-audio` provisioning profile, test in CarPlay Simulator or a physical CarPlay head unit: verify `CPTabBarTemplate` root lists (**Up Next**, **Playlists**, **Downloads**), tapping an item starts playback and pushes `CPNowPlayingTemplate`, and artwork obeys the 9-host redirect-guarded allowlist.

### 3.5 iOS Release Signing, TestFlight & Sideloading
- [ ] **TestFlight / App Store Connect archive**:
  - Sign with Apple Distribution certificate + App Store provisioning profile (locally in Xcode or via `.github/workflows/ios-build.yml` with `APPLE_CERTIFICATE_BASE64`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_PROVISIONING_PROFILE_BASE64`, `APPLE_TEAM_ID`).
  - Run Xcode **Validate App** (zero Privacy Manifest, AppIcon alpha, or ATS warnings), upload to TestFlight, and verify clean install on an external TestFlight tester device.
  - Package & verify release checksums:
    ```bash
    python3 tools/package_mobile_release.py \
      --platform ios --version <semver> --commit "$(git rev-parse HEAD)" \
      --out dist/ios --signed <path/to/KokisMobile.ipa>
    python3 tools/package_mobile_release.py --verify dist/ios
    ```
- [ ] **AltStore / SideStore / TrollStore sideloading**:
  - Confirm default builds (without `--enable-carplay`) contain no restricted Apple entitlements (`KokisMobile.entitlements`), so AltStore/SideStore re-signing with a personal Apple ID succeeds cleanly.
  - Verify Keychain persistence and background audio work after sideload re-signing under the rewritten bundle identifier.

---

## 4. Performance, Battery & Thermal Sign-Off

Follow the full hardware profiling commands in [`PERFORMANCE.md`](../PERFORMANCE.md#kokis-mobile-performance-baseline--profiling-targets-phase-5):

- [ ] **Cold start to interactive Home**: `< 1.2s` on mid-range physical Android & iOS hardware.
- [ ] **Warm audio start**: `< 400ms` from tap to first audible frame.
- [ ] **60/120 Hz scrolling**: Zero frame drops during fast 500-track queue scroll and 120-line synced lyrics scroll (verified with Android Perfetto / GPU Profile Rendering bars and Xcode Instruments Core Animation FPS).
- [ ] **30-minute screen-off background playback soak**:
  - Android: `adb shell dumpsys batterystats` confirms no runaway wake-locks or WebView timer wakeups, steady low CPU, and cool thermals.
  - iOS: Xcode Instruments **Time Profiler** + **Energy Log** confirms **Low** energy impact with screen locked and zero active animations/timers while backgrounded.
