# `tauri-plugin-kokis-audio` (iOS)

Native iOS audio playback plugin for Kokis Mobile, built on Swift 5.9 (iOS 15+) using:

- `AVQueuePlayer` + `AVAudioSession` (`.playback` category, `.default` mode) for background audio, interruption resume, and headphone/AirPods disconnect pause.
- `MTAudioProcessingTap` + `Accelerate` (`vDSP`) for real-time, zero-allocation 10-band peaking EQ (`31..16000 Hz`, `-12..+12 dB`, `Q = 1.41`), soft-knee RMS loudness normalization/limiting, and silence-skip detection, plus an `AVAudioUnitEQ` helper for direct-PCM `AVAudioEngine` fallback.
- `MPNowPlayingInfoCenter` + `MPRemoteCommandCenter` for lockscreen, Control Center, Dynamic Island, and AirPods/Bluetooth controls, with redirect-guarded artwork loading restricted to the 9-host HTTPS allowlist.

## Post `cargo tauri ios init` Setup (macOS / Xcode)

1. Generate the iOS Xcode project from `src-tauri`:
   ```bash
   cargo tauri ios init
   ```

2. Merge `Info.plist.snippet.xml` into `src-tauri/gen/apple/kokis-mobile_iOS/Info.plist`:
   - `UIBackgroundModes`: `["audio"]`
   - `NSAppTransportSecurity`: `{ "NSAllowsLocalNetworking": true }` (permits Rust's `http://127.0.0.1:<port>/stream/...` loopback Range proxy while keeping ATS strict HTTPS for all remote hosts).

3. Configure Xcode Capabilities:
   - Open the generated `.xcodeproj` in Xcode.
   - Select the iOS app target -> **Signing & Capabilities** -> **+ Capability** -> **Background Modes**.
   - Enable **Audio, AirPlay, and Picture in Picture**.

4. Verify Swift unit tests on macOS (after `cargo tauri ios init` populates `../.tauri/tauri-api`):
   ```bash
   swift test --package-path plugins/tauri-plugin-kokis-audio/ios
   ```

## Security Invariants

- `loadUrl` accepts **only** `http://127.0.0.1:<port>/stream/...` (rejects remote hosts, `https`, userinfo, control characters, query/fragment, and path traversal). Signed upstream `googlevideo` leases remain strictly inside Rust's `LoopbackStreamProxy`.
- Remote artwork fetches accept **only** HTTPS URLs on the 9 allowlisted artwork hosts (`lh3.googleusercontent.com`, `i.ytimg.com`, `is1-ssl.mzstatic.com`..`is5-ssl.mzstatic.com`, `cdn-images.dzcdn.net`, `e-cdns-images.dzcdn.net`), including across HTTP redirects.
