# `tauri-plugin-kokis-auth` (iOS)

Native iOS authentication, Keychain secret storage, isolated `WKWebView` login sheet, and Files app export plugin for Kokis Mobile, built on Swift 5.9 (iOS 15+) using:

- **iOS Keychain Services (`Security`)**: `KokisKeychainStore` persists YouTube Music session secrets as `kSecClassGenericPassword` items under service `"com.thxrul.kokis.mobile.auth"` with `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` — never synced to iCloud Keychain, available during background audio playback refresh once the device has been unlocked after boot, and with zero plaintext fallback.
- **Isolated `WKWebView` Login Sheet (`WebKit` + `UIKit`)**: `KokisLoginViewController` and `KokisLoginSheetManager` present a modal `UINavigationController` sheet backed by `WKWebsiteDataStore.nonPersistent()`, completely isolated from the main Tauri WebView. It enforces the exact 13-host Google/YouTube HTTPS allowlist plus regional `accounts.google.*` domains, intercepts `target="_blank"` / `window.open` links in-place, registers zero native script bridges or injected user scripts, and emits only a boolean `login-ready` signal (`["ready": true]`) when settled YouTube Music session cookies are detected.
- **iOS Files App Exporter (`UIKit` + `UniformTypeIdentifiers`)**: `KokisFileExporter` validates the source file and export filename, atomically copies exported tracks into `Documents/Kokis Mobile/<unique_name>` (visible in the iOS **Files** app under **On My iPhone -> Kokis Mobile**), and optionally presents `UIDocumentPickerViewController(forExporting:asCopy:)` when a top-most `UIViewController` is available.

## Post `cargo tauri ios init` Setup (macOS / Xcode)

1. Generate the iOS Xcode project from `src-tauri`:
   ```bash
   cargo tauri ios init
   ```

2. Merge `Info.plist.snippet.xml` into `src-tauri/gen/apple/kokis-mobile_iOS/Info.plist`:
   - `UIFileSharingEnabled`: `true`
   - `LSSupportsOpeningDocumentsInPlace`: `true`

3. Keychain Access Group Notes (Xcode Signing & Capabilities):
   - By default, `KokisKeychainStore` uses the app's implicit private Keychain access group (`$(AppIdentifierPrefix)<BundleIdentifier>`) with `kSecAttrService = "com.thxrul.kokis.mobile.auth"` and `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, which requires no extra entitlement on signed iOS builds.
   - If you later share credentials with an iOS App Extension (e.g., Share or Widget extension), add the **Keychain Sharing** capability in Xcode under **Signing & Capabilities** -> **+ Capability** -> **Keychain Sharing**, and ensure the app's provisioning profile includes the shared `keychain-access-groups` entitlement.
   - Never switch accessibility away from `*ThisDeviceOnly` for session cookies so credentials remain bound to the device and excluded from iCloud Keychain backups.

4. Verify Swift unit tests on macOS (after `cargo tauri ios init` populates `../.tauri/tauri-api`):
   ```bash
   swift test --package-path plugins/tauri-plugin-kokis-auth/ios
   ```

## Security Invariants

- **Keychain**: Keys are restricted to `1..=128` ASCII `[A-Za-z0-9._-]` bytes; values are bounded to `<= 16,384` UTF-8 bytes with no NUL bytes. Plaintext secret values are never logged and are redacted in `CustomDebugStringConvertible` / `CustomStringConvertible`.
- **Login Sheet**: `beginLogin` accepts only HTTPS URLs on `music.youtube.com` (default/443 port, no userinfo). Subsequent navigations are strictly gated by the 13-host Google/YouTube allowlist plus regional `accounts.google.<ccTLD>` / `accounts.google.co.<ccTLD>` / `accounts.google.com.<ccTLD>`. Zero native JS bridges or injected scripts exist on the login `WKWebView`, and `login-ready` never carries cookie values.
- **File Export**: Source paths must be existing regular files with no `..` traversal or control characters; filenames reject `/`, `\`, `..`, control characters, empty names, and lengths `> 255` UTF-8 bytes.
