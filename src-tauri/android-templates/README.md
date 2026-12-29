# Android Project Templates (`src-tauri/android-templates`)

This directory holds the checked-in Android native resources and security templates applied
after generating the Android Gradle project with `cargo tauri android init`.

## Quick Setup (Recommended)

After running `cargo tauri android init` (or `cargo tauri android init --ci`), run the
idempotent project configurator from the repository root:

```bash
python3 tools/configure_mobile_project.py --android
```

To verify that a generated `src-tauri/gen/android` project matches these templates
without modifying files:

```bash
python3 tools/configure_mobile_project.py --android --check
```

`configure_mobile_project.py --android` performs three idempotent steps:

1. **Copies `network_security_config.xml`** into
   `src-tauri/gen/android/app/src/main/res/xml/network_security_config.xml` so Android 9+
   (API 28+) permits Media3 / ExoPlayer to read from Rust's authenticated
   `LoopbackStreamProxy` (`http://127.0.0.1:<port>/stream/<token>/<seq>`) while keeping
   cleartext HTTP disabled for every external host.
2. **Syncs adaptive & monochrome launcher icons** from `src-tauri/android-templates/res/`
   into `src-tauri/gen/android/app/src/main/res/`:
   - `drawable/ic_launcher_background.xml` (Material 3 violet-night `#1B1726` vector with
     subtle `#2E2547` radial accent)
   - `mipmap-anydpi-v26/ic_launcher.xml` & `ic_launcher_round.xml` (adaptive icons wiring
     background, foreground, and monochrome layers)
   - `mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/` PNGs:
     - `ic_launcher.png` & `ic_launcher_round.png` (48 / 72 / 96 / 144 / 192 px)
     - `ic_launcher_foreground.png` (108 / 162 / 216 / 324 / 432 px, centered strictly inside
       the inner 66dp adaptive safe zone)
     - `ic_launcher_monochrome.png` (108 / 162 / 216 / 324 / 432 px, pure white silhouette +
       alpha mask for Android 13+ Material You themed icons)
3. **Patches `src-tauri/gen/android/app/src/main/AndroidManifest.xml`** so `<application>`
   declares:
   - `android:networkSecurityConfig="@xml/network_security_config"`
   - `android:usesCleartextTraffic="false"`
   - `android:enableOnBackInvokedCallback="true"` (enables Android 13+ / API 33+ predictive
     back gesture callbacks bridged to the web navigation stack)

## Regenerating Launcher Icons

All Android icon PNGs and adaptive XMLs under `src-tauri/android-templates/res/` are
generated deterministically from `src-tauri/icons/icon.png`:

```bash
python3 tools/generate_mobile_icons.py
```

## Manual `AndroidManifest.xml` Reference

When configured, the `<application>` element in
`src-tauri/gen/android/app/src/main/AndroidManifest.xml` includes:

```xml
<application
    android:icon="@mipmap/ic_launcher"
    android:label="@string/app_name"
    android:networkSecurityConfig="@xml/network_security_config"
    android:theme="@style/Theme.kokis_mobile"
    android:usesCleartextTraffic="false"
    android:enableOnBackInvokedCallback="true">
```

Keep `android:usesCleartextTraffic="false"` alongside `network_security_config.xml`:
`<base-config cleartextTrafficPermitted="false" />` denies cleartext HTTP globally and the
narrow `<domain-config cleartextTrafficPermitted="true">` opens only `127.0.0.1`.

## Foreground Media Playback & Notifications

`plugins/tauri-plugin-kokis-audio/android/src/main/AndroidManifest.xml` automatically merges:

- `android.permission.FOREGROUND_SERVICE`
- `android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK`
- `android.permission.WAKE_LOCK`
- `android.permission.POST_NOTIFICATIONS`
- `com.thxrul.kokis.audio.KokisPlaybackService` (`foregroundServiceType="mediaPlayback"`)

On Android 13+ (API 33+), `POST_NOTIFICATIONS` is a runtime permission: media playback
continues to work even if denied, and granting it allows the persistent lockscreen / shade
media controls notification to remain visible.

## Release Keystore Signing (`keystore.properties`)

Release `.apk` and Google Play `.aab` builds require a release upload keystore (minimum SDK
`24` is configured in `src-tauri/tauri.conf.json` under `bundle.android.minSdkVersion`).

1. Generate an upload keystore once (store it securely outside the repository — **never**
   commit `.jks`, `.keystore`, or `keystore.properties` files):

   ```bash
   keytool -genkeypair -v -keystore kokis-release.jks -alias kokis \
     -keyalg RSA -keysize 4096 -validity 10000
   ```

2. For local release builds, create `src-tauri/gen/android/keystore.properties` (ignored by
   git) with:

   ```properties
   password=<store-password>
   keyAlias=kokis
   storeFile=/absolute/path/to/kokis-release.jks
   ```

   Then run `cargo tauri android build --apk --aab` (or Gradle `assembleUniversalRelease` /
   `bundleUniversalRelease`).

3. In GitHub Actions CI (`.github/workflows/android-build.yml`), release signing uses
   repository secrets (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`,
   `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`) decoded to a `chmod 600` temporary keystore
   and deleted in an `if: always()` cleanup step.
