# Android Project Templates (`src-tauri/android-templates`)

After generating the Android Gradle project with `cargo tauri android init`, apply the
loopback-only Network Security Config so Android 9+ (API 28+) permits Media3 / ExoPlayer
to read from Rust's authenticated `LoopbackStreamProxy` (`http://127.0.0.1:<port>/stream/<token>/<seq>`)
while keeping cleartext HTTP disabled for every external host.

## Applying `network_security_config.xml`

1. Copy the template into the generated Android app resources (the `tauri-plugin-kokis-audio`
   library module also bundles an identical `res/xml/network_security_config.xml`, and placing
   it in `app/src/main/res/xml/` ensures the app manifest resolves it explicitly):

   ```bash
   mkdir -p src-tauri/gen/android/app/src/main/res/xml
   cp src-tauri/android-templates/network_security_config.xml \
     src-tauri/gen/android/app/src/main/res/xml/network_security_config.xml
   ```

2. Open `src-tauri/gen/android/app/src/main/AndroidManifest.xml` and add
   `android:networkSecurityConfig="@xml/network_security_config"` to the `<application>` tag:

   ```xml
   <application
       android:icon="@mipmap/ic_launcher"
       android:label="@string/app_name"
       android:networkSecurityConfig="@xml/network_security_config"
       android:theme="@style/Theme.kokis_mobile"
       android:usesCleartextTraffic="false">
   ```

   Keep `android:usesCleartextTraffic="false"` (or omit it in favor of
   `network_security_config.xml`), because `<base-config cleartextTrafficPermitted="false" />`
   already denies cleartext traffic for every host except `127.0.0.1`.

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
