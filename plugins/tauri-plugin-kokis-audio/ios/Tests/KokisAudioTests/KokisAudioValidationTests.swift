import XCTest
@testable import tauri_plugin_kokis_audio

final class KokisAudioValidationTests: XCTestCase {
  // MARK: - Loopback URL Validation

  func testAllowsValidLoopbackStreamUrls() {
    let valid1 = isAllowedLoopbackURL("http://127.0.0.1:43210/stream/0123456789abcdef0123456789abcdef/1")
    XCTAssertNotNil(valid1)
    XCTAssertEqual(valid1?.host, "127.0.0.1")
    XCTAssertEqual(valid1?.port, 43210)

    let valid2 = isAllowedLoopbackURL("http://127.0.0.1:8080/stream/token_abc-123/42")
    XCTAssertNotNil(valid2)
  }

  func testRejectsDisallowedLoopbackUrls() {
    let rejected = [
      "",
      "https://127.0.0.1:8080/stream/token/1",
      "http://localhost:8080/stream/token/1",
      "http://0.0.0.0:8080/stream/token/1",
      "http://[::1]:8080/stream/token/1",
      "http://127.0.0.2:8080/stream/token/1",
      "http://example.com:8080/stream/token/1",
      "http://user:pass@127.0.0.1:8080/stream/token/1",
      "http://127.0.0.1/stream/token/1",
      "http://127.0.0.1:0/stream/token/1",
      "http://127.0.0.1:70000/stream/token/1",
      "http://127.0.0.1:8080/other/token/1",
      "http://127.0.0.1:8080/stream/",
      "http://127.0.0.1:8080/stream/../secret",
      "http://127.0.0.1:8080/stream/%2e%2e/secret",
      "http://127.0.0.1:8080/stream/a%2fb/1",
      "http://127.0.0.1:8080/stream/token/1?foo=bar",
      "http://127.0.0.1:8080/stream/token/1#frag",
      "http://127.0.0.1:8080/stream/token/1\r\nX-Injected: 1",
      "http://127.0.0.1:8080/stream/token/1\0"
    ]
    for candidate in rejected {
      XCTAssertNil(isAllowedLoopbackURL(candidate), "Expected rejection for: \(candidate)")
    }
  }

  // MARK: - Artwork URL Allowlist

  func testAllowsExactNineArtworkHostsOverHttps() {
    let hosts = [
      "lh3.googleusercontent.com",
      "i.ytimg.com",
      "is1-ssl.mzstatic.com",
      "is2-ssl.mzstatic.com",
      "is3-ssl.mzstatic.com",
      "is4-ssl.mzstatic.com",
      "is5-ssl.mzstatic.com",
      "cdn-images.dzcdn.net",
      "e-cdns-images.dzcdn.net"
    ]
    XCTAssertEqual(allowedArtworkHosts.count, 9)
    for host in hosts {
      let url = isAllowedArtworkURL("https://\(host)/vi/dQw4w9WgXcQ/hqdefault.jpg")
      XCTAssertNotNil(url, "Expected allow for \(host)")
    }
    XCTAssertNotNil(isAllowedArtworkURL("https://I.YTIMG.COM:443/vi/abc/default.jpg"))
  }

  func testRejectsDisallowedArtworkUrls() {
    let rejected: [String?] = [
      nil,
      "",
      "http://i.ytimg.com/vi/abc/hqdefault.jpg",
      "https://evil.example.com/art.jpg",
      "https://i.ytimg.com.evil.com/art.jpg",
      "https://is6-ssl.mzstatic.com/art.jpg",
      "https://user:pass@i.ytimg.com/art.jpg",
      "https://i.ytimg.com:8443/art.jpg",
      "https://i.ytimg.com/vi/../etc/passwd",
      "https://i.ytimg.com/vi/%2e%2e/secret",
      "https://i.ytimg.com/vi/abc\nheader"
    ]
    for candidate in rejected {
      XCTAssertNil(isAllowedArtworkURL(candidate), "Expected rejection for: \(String(describing: candidate))")
    }
  }

  // MARK: - EQ Sanitization & Parameter Clamping

  func testSanitizeEqBands() {
    XCTAssertEqual(eqCenterFrequenciesHz, [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000])

    let sanitizedShort = sanitizeEqBands([-20.0, 18.0, Float.nan, Float.infinity, -Float.infinity, 3.5])
    XCTAssertEqual(sanitizedShort.count, 10)
    XCTAssertEqual(sanitizedShort, [-12.0, 12.0, 0.0, 0.0, 0.0, 3.5, 0.0, 0.0, 0.0, 0.0])

    let sanitizedLong = sanitizeEqBands([Float](repeating: 6.0, count: 15))
    XCTAssertEqual(sanitizedLong.count, 10)
    XCTAssertEqual(sanitizedLong, [Float](repeating: 6.0, count: 10))
  }

  func testClampHelpers() {
    XCTAssertEqual(clampTempo(0.1), 0.5)
    XCTAssertEqual(clampTempo(3.5), 2.0)
    XCTAssertEqual(clampTempo(Double.nan), 1.0)

    XCTAssertEqual(clampPitch(0.2), 0.5)
    XCTAssertEqual(clampPitch(5.0), 2.0)
    XCTAssertEqual(clampPitch(Double.infinity), 1.0)

    XCTAssertEqual(clampVolume(-10.0), 0.0)
    XCTAssertEqual(clampVolume(150.0), 100.0)
    XCTAssertEqual(clampVolume(Double.nan), 100.0)
  }

  // MARK: - 10-Band Biquad Stability & Unity Passthrough

  func testFlatZeroDbEqIsExactUnityPassthrough() {
    for sampleRate in [44100.0, 48000.0] {
      let bank = BiquadCoefficients.tenBandPeaking(
        sampleRate: sampleRate,
        gainsDb: [Float](repeating: 0.0, count: 10)
      )
      XCTAssertEqual(bank.count, 10)
      for coeff in bank {
        XCTAssertEqual(coeff, .unity)
      }

      let processor = KokisDspProcessor(sampleRate: sampleRate)
      var params = KokisFxParameters.flat
      params.generation = 1
      params.eqEnabled = true
      processor.configure(sampleRate: sampleRate, initialParams: params)

      let input: [Float] = (0..<256).map { i in sinf(Float(i) * 0.1) * 0.5 }
      var output = input
      output.withUnsafeMutableBufferPointer { buf in
        processor.processChannelInPlace(
          samples: buf.baseAddress!,
          frameCount: buf.count,
          channelIndex: 0,
          params: params
        )
      }
      XCTAssertEqual(output, input)
    }
  }

  func testTenBandBiquadCoefficientsFiniteAndStableAt44100And48000() {
    let testGains: [[Float]] = [
      [Float](repeating: 12.0, count: 10),
      [Float](repeating: -12.0, count: 10),
      [6.0, 4.0, 2.0, 0.0, -2.0, -4.0, 3.0, 5.0, 7.0, 9.0]
    ]

    for sampleRate in [44100.0, 48000.0] {
      for gains in testGains {
        let bank = BiquadCoefficients.tenBandPeaking(sampleRate: sampleRate, gainsDb: gains)
        XCTAssertEqual(bank.count, 10)
        for (idx, c) in bank.enumerated() {
          XCTAssertTrue(c.isFinite, "Band \(idx) non-finite at \(sampleRate) Hz")
          // Jury stability criterion for H(z) = (b0 + b1*z^-1 + b2*z^-2) / (1 + a1*z^-1 + a2*z^-2):
          // Poles lie strictly inside the unit circle iff |a2| < 1 and |a1| < 1 + a2.
          XCTAssertLessThan(abs(c.a2), 1.0, "Band \(idx) unstable |a2| >= 1 at \(sampleRate) Hz")
          XCTAssertLessThan(abs(c.a1), 1.0 + c.a2, "Band \(idx) unstable |a1| >= 1 + a2 at \(sampleRate) Hz")
        }
      }
    }

    // Nyquist guard: 16 kHz band at 22.05 kHz sample rate safely degrades to unity.
    let lowSr = BiquadCoefficients.peaking(sampleRate: 22050.0, centerFreqHz: 16000.0, gainDb: 12.0)
    XCTAssertEqual(lowSr, .unity)
  }

  func testBiquadProcessorImpulseResponseRemainsFinite() {
    let processor = KokisDspProcessor(sampleRate: 48000.0)
    var params = KokisFxParameters.flat
    params.generation = 2
    params.eqEnabled = true
    params.band0 = 12.0
    params.band5 = -6.0
    params.band9 = 12.0
    processor.configure(sampleRate: 48000.0, initialParams: params)

    var samples = [Float](repeating: 0.0, count: 1024)
    samples[0] = 1.0
    samples.withUnsafeMutableBufferPointer { buf in
      processor.processChannelInPlace(
        samples: buf.baseAddress!,
        frameCount: buf.count,
        channelIndex: 0,
        params: params
      )
    }

    for sample in samples {
      XCTAssertTrue(sample.isFinite)
    }
    // Tail should decay cleanly for a stable IIR filter.
    XCTAssertLessThan(abs(samples.last ?? 1.0), 0.05)
  }

  // MARK: - Codable CamelCase Contract Parity

  func testCodableCamelCaseContractParity() throws {
    let loadUrlJson = """
      {
        "url": "http://127.0.0.1:45678/stream/deadbeef/1",
        "metadata": {
          "id": "track-1",
          "title": "Test Song",
          "artist": "Test Artist",
          "album": "Test Album",
          "artworkUrl": "https://i.ytimg.com/vi/abc/hqdefault.jpg",
          "durationSeconds": 215.5
        },
        "startPaused": true
      }
      """.data(using: .utf8)!
    let decodedLoad = try JSONDecoder().decode(LoadUrlArgs.self, from: loadUrlJson)
    XCTAssertEqual(decodedLoad.url, "http://127.0.0.1:45678/stream/deadbeef/1")
    XCTAssertTrue(decodedLoad.startPaused)
    XCTAssertEqual(decodedLoad.metadata?.artworkUrl, "https://i.ytimg.com/vi/abc/hqdefault.jpg")
    XCTAssertEqual(decodedLoad.metadata?.durationSeconds, 215.5)

    let snapshot = NativeSnapshot(
      positionSeconds: 12.25,
      durationSeconds: 215.5,
      paused: false,
      audioOutput: "ios-avplayer",
      eofReached: false,
      muted: false,
      volume: 85.0,
      streamError: nil
    )
    let encoded = try JSONEncoder().encode(snapshot)
    let jsonObj = try JSONSerialization.jsonObject(with: encoded) as? [String: Any]
    XCTAssertEqual(jsonObj?["audioOutput"] as? String, "ios-avplayer")
    XCTAssertEqual(jsonObj?["paused"] as? Bool, false)
    XCTAssertEqual(jsonObj?["eofReached"] as? Bool, false)
    XCTAssertEqual(jsonObj?["muted"] as? Bool, false)
    XCTAssertEqual(jsonObj?["volume"] as? Double, 85.0)
    XCTAssertEqual(jsonObj?["positionSeconds"] as? Double, 12.25)
    XCTAssertEqual(jsonObj?["durationSeconds"] as? Double, 215.5)
  }
}
