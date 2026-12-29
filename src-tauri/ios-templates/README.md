# iOS Project Templates (`src-tauri/ios-templates`)

This directory holds the checked-in iOS native configuration, Apple Privacy Manifest,
opaque App Store icon catalog, and entitlements templates applied after generating the
Xcode project with `cargo tauri ios init`.

## Quick Setup (Recommended)

After running `cargo tauri ios init` (or `cargo tauri ios init --ci`), run the
idempotent project configurator from the repository root:

```bash
python3 tools/configure_mobile_project.py --ios
```

To verify that a generated `src-tauri/gen/apple` project matches these templates
without modifying files:

```bash
python3 tools/configure_mobile_project.py --ios --check
```

`configure_mobile_project.py --ios` performs four idempotent steps:

1. **Merges `Info.plist.overlay.xml`** into `src-tauri/gen/apple/kokis-mobile_iOS/Info.plist`
   (preserving existing Tauri keys and deduplicating `UIBackgroundModes`):
   - `UIBackgroundModes`: `["audio"]` (keeps `AVQueuePlayer` running while locked or backgrounded)
   - `NSAppTransportSecurity.NSAllowsLocalNetworking`: `true` (allows loopback HTTP to Rust's
     authenticated `127.0.0.1` stream proxy while keeping strict HTTPS ATS for external hosts)
   - `UIFileSharingEnabled`: `true` and `LSSupportsOpeningDocumentsInPlace`: `true` (exposes
     exported audio under `Documents/Kokis Mobile/` in the iOS Files app)
   - `ITSAppUsesNonExemptEncryption`: `false` (declares standard OS HTTPS encryption only)
2. **Copies `PrivacyInfo.xcprivacy`** into the iOS app bundle directory.
3. **Syncs `Assets.xcassets/AppIcon.appiconset/`** with opaque RGB PNG icons (`mode="RGB"`,
   zero alpha channel, including `AppIcon-1024.png` plus standard iPhone/iPad slots).
4. **Copies `KokisMobile.entitlements`** (clean baseline without restricted entitlements).

## Apple Privacy Manifest (`PrivacyInfo.xcprivacy`)

App Store Connect requires a valid `PrivacyInfo.xcprivacy` bundled in the iOS app target.
Kokis Mobile declares:

- `NSPrivacyTracking`: `false` (no cross-app tracking or ad SDKs)
- `NSPrivacyTrackingDomains`: `[]`
- `NSPrivacyCollectedDataTypes`: `[]`
- `NSPrivacyAccessedAPITypes`:
  - `NSPrivacyAccessedAPICategoryFileTimestamp` (`C617.1`) — local cache/download timestamps inside the app container
  - `NSPrivacyAccessedAPICategoryDiskSpace` (`E174.1`) — checking available storage before offline downloads
  - `NSPrivacyAccessedAPICategoryUserDefaults` (`CA92.1`) — storing app-local UI preferences

Make sure `PrivacyInfo.xcprivacy` is included in the app target's **Copy Bundle Resources**
build phase in Xcode when archiving for TestFlight or the App Store.

## Regenerating App Icons

All PNGs in `Assets.xcassets/AppIcon.appiconset/` are generated deterministically from
`src-tauri/icons/icon.png` composited onto an opaque `#1B1726` violet-night RGB canvas
(Apple rejects any AppIcon PNG containing an alpha channel):

```bash
python3 tools/generate_mobile_icons.py
```

## Signing, TestFlight, and Sideloading

- **Minimum deployment target**: iOS `15.0` (configured in `src-tauri/tauri.conf.json` under
  `bundle.iOS.minimumSystemVersion`).
- **Local Xcode / TestFlight**:
  1. Set your Apple Developer Team ID (`APPLE_DEVELOPMENT_TEAM` or Xcode Signing & Capabilities).
  2. Attach `KokisMobile.entitlements` to the `kokis-mobile_iOS` target (`CODE_SIGN_ENTITLEMENTS`).
  3. Archive via Xcode (`Product -> Archive`) or `cargo tauri ios build`, then upload the
     signed `.ipa` to TestFlight / App Store Connect.
- **GitHub Actions CI**: `.github/workflows/ios-build.yml` builds an unsigned Simulator bundle
  on pull requests and a signed `.ipa` on release tags when `APPLE_CERTIFICATE_BASE64`,
  `APPLE_CERTIFICATE_PASSWORD`, `APPLE_PROVISIONING_PROFILE_BASE64`, and `APPLE_TEAM_ID`
  secrets are configured (importing the certificate into an ephemeral CI keychain cleaned up
  with `if: always()`).
- **Personal sideloading** (AltStore / Sideloadly): use the baseline `KokisMobile.entitlements`
  (do **not** enable CarPlay), because free Apple ID provisioning profiles reject restricted
  CarPlay entitlements.

## Optional CarPlay Support (`--enable-carplay`)

CarPlay audio requires Apple Developer approval for the `com.apple.developer.carplay-audio`
entitlement and a matching provisioning profile. It is intentionally **opt-in**:

```bash
python3 tools/configure_mobile_project.py --ios --enable-carplay
```

With `--enable-carplay`, the script additionally:

- Deep-merges `Info.plist.carplay.overlay.xml` into `UIApplicationSceneManifest`
  (adding `CPTemplateApplicationSceneSessionRoleApplication` -> `KokisCarPlaySceneDelegate`
  while preserving the existing phone window scene configuration).
- Installs `KokisMobile.carplay.entitlements` as `KokisMobile.entitlements` (declaring
  `com.apple.developer.carplay-audio = true`).
