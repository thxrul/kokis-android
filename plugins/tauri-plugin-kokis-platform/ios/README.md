# `tauri-plugin-kokis-platform` (iOS)

Native iOS platform-UX, Liquid Glass backdrop, haptics, Dynamic Type, Share Sheet, and CarPlay plugin for Kokis Mobile, built on Swift 5.9 (iOS 15+) using:

- **UIKit Haptics & System Appearance (`KokisHapticsAndAppearance`)**:
  - Dispatches the 7 shared haptic styles (`selection`, `light`, `medium`, `heavy`, `success`, `warning`, `error`) on the main thread via `UISelectionFeedbackGenerator`, `UIImpactFeedbackGenerator`, and `UINotificationFeedbackGenerator`.
  - Reports `UIAccessibility.isReduceTransparencyEnabled`, `UIAccessibility.isReduceMotionEnabled`, clamped Dynamic Type scaling (`UIFontMetrics.default.scaledValue(for: 16.0) / 16.0`, `0.75...2.0`), dark mode (`userInterfaceStyle == .dark`), and runtime `UIGlassEffect` availability (`NSClassFromString("UIGlassEffect") != nil`).
  - Observes `UIAccessibility.reduceTransparencyStatusDidChangeNotification`, `UIAccessibility.reduceMotionStatusDidChangeNotification`, `UIContentSizeCategory.didChangeNotification`, and `UIApplication.didBecomeActiveNotification`, emitting `system-appearance-changed` events and cleanly unregistering observers in `deinit`.
- **Native Liquid Glass Backdrop (`KokisLiquidGlassBackdrop`)**:
  - Manages an optional floating rounded `UIVisualEffectView` underlay pinned behind the Tauri `WKWebView` above `safeAreaLayoutGuide.bottomAnchor` (`isUserInteractionEnabled = false`).
  - On **iOS 26+**, instantiates `UIGlassEffect` dynamically via Objective-C runtime dispatch (`NSClassFromString("UIGlassEffect")`, `effectWithStyle:` for `"regular"`/`"clear"` with `+new` fallback), allowing the exact same Swift package to build cleanly on both **Xcode 16 (iOS 18 SDK)** and **Xcode 26 (iOS 26 SDK)**.
  - On **iOS 15–18**, falls back cleanly to `UIBlurEffect` (`.systemThinMaterial` for `"clear"`, `.systemUltraThinMaterial` for `"regular"`).
  - When disabled, set to `"off"`, or when **Reduce Transparency** is enabled, removes the underlay immediately, restores `webView.isOpaque = true`, and returns `{ applied: false, nativeGlassAvailable }`.
- **Native Share Sheet (`shareTrack`)**:
  - Presents `UIActivityViewController` on the top-most view controller with iPad `popoverPresentationController` centering, strictly validating that shared links are HTTPS URLs on `music.youtube.com`, `www.youtube.com`, or `youtu.be`.
- **CarPlay Audio Integration (`KokisCarPlayManager` & `KokisCarPlaySceneDelegate`)**:
  - Wrapped cleanly with `#if canImport(CarPlay)` (with a safe storage stub when CarPlay is unavailable).
  - Maintains a thread-safe sanitized library (max 8 sections, max 50 items per section) and presents a live-updating `CPTabBarTemplate` of up to 4 root `CPListTemplate` tabs. Selecting any item emits `automotive-play` (`{ id, kind }`) to Tauri/JS and pushes `CPNowPlayingTemplate.shared`.

## Post `cargo tauri ios init` Setup (macOS / Xcode)

1. Generate the iOS Xcode project from `src-tauri`:
   ```bash
   cargo tauri ios init
   ```

2. Merge `Info.plist.snippet.xml` into `src-tauri/gen/apple/kokis-mobile_iOS/Info.plist`:
   - Enable `UIApplicationSupportsMultipleScenes: true` inside `UIApplicationSceneManifest`.
   - Add `CPTemplateApplicationSceneSessionRoleApplication` under `UISceneConfigurations` pointing `UISceneDelegateClassName` to `KokisCarPlaySceneDelegate` (exported unmangled via `@objc(KokisCarPlaySceneDelegate)`), while preserving the existing `UIWindowSceneSessionRoleApplication` entry for the phone UI.

3. Configure the CarPlay Audio Entitlement (Apple Developer Portal & Xcode):
   - Request approval for the **CarPlay Audio** entitlement in Apple Developer Portal for your App ID (`com.thxrul.kokis.mobile`).
   - Add the entitlement to your iOS target's `.entitlements` file:
     ```xml
     <key>com.apple.developer.carplay-audio</key>
     <true/>
     ```
   - Ensure `UIBackgroundModes` includes `audio` (already documented in `plugins/tauri-plugin-kokis-audio/ios/Info.plist.snippet.xml`).

4. Verify Swift unit tests on macOS (after `cargo tauri ios init` populates `../.tauri/tauri-api`):
   ```bash
   swift test --package-path plugins/tauri-plugin-kokis-platform/ios
   ```

## Security Invariants

- **Share Sheet allowlist**: `shareTrack` accepts **only** HTTPS URLs (default/443 port, no userinfo, no control characters, `<= 1,024` UTF-8 bytes) on `music.youtube.com`, `www.youtube.com`, or `youtu.be`. Signed media stream hosts such as `googlevideo.com` are strictly rejected.
- **CarPlay artwork allowlist**: Remote CarPlay row artwork fetches enforce the exact 9-host HTTPS allowlist (`lh3.googleusercontent.com`, `i.ytimg.com`, `is1-ssl.mzstatic.com`..`is5-ssl.mzstatic.com`, `cdn-images.dzcdn.net`, `e-cdns-images.dzcdn.net`), including across HTTP redirects.
- **Bounded automotive library**: `sanitizeAutomotiveSections` caps to 8 sections and 50 items per section, validates `[A-Za-z0-9_-]` (`1...64` ASCII bytes) IDs and `"track" | "playlist" | "album"` kinds, strips ASCII control characters, and drops disallowed artwork URLs.
