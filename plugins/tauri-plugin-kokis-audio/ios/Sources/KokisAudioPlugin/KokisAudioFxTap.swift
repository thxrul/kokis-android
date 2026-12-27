import Accelerate
import AVFoundation
import CoreMedia
import Foundation
import MediaToolbox
import os

/// Normalized Direct Form II Transposed biquad filter coefficients (`a0 == 1`).
public struct BiquadCoefficients: Equatable {
  public let b0: Double
  public let b1: Double
  public let b2: Double
  public let a1: Double
  public let a2: Double

  public static let unity = BiquadCoefficients(b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0)

  public var isFinite: Bool {
    b0.isFinite && b1.isFinite && b2.isFinite && a1.isFinite && a2.isFinite
  }

  /// Computes Audio EQ Cookbook peaking EQ coefficients at `Q = 1.41`.
  ///
  /// Returns exact unity passthrough when `|gainDb| < 1e-4` or when `centerFreqHz` is
  /// non-positive or too close to Nyquist (`>= sampleRate * 0.495`).
  public static func peaking(
    sampleRate: Double,
    centerFreqHz: Double,
    gainDb: Double,
    q: Double = 1.41
  ) -> BiquadCoefficients {
    guard sampleRate.isFinite, sampleRate > 0,
      centerFreqHz.isFinite, centerFreqHz > 0,
      centerFreqHz < sampleRate * 0.495,
      gainDb.isFinite,
      q.isFinite, q > 0
    else {
      return .unity
    }

    let clampedGain = min(Double(eqMaxDb), max(Double(eqMinDb), gainDb))
    if abs(clampedGain) < 1e-4 {
      return .unity
    }

    let aAmp = pow(10.0, clampedGain / 40.0)
    let w0 = 2.0 * Double.pi * centerFreqHz / sampleRate
    let cosW0 = cos(w0)
    let sinW0 = sin(w0)
    let alpha = sinW0 / (2.0 * q)

    let b0Raw = 1.0 + alpha * aAmp
    let b1Raw = -2.0 * cosW0
    let b2Raw = 1.0 - alpha * aAmp
    let a0Raw = 1.0 + alpha / aAmp
    let a1Raw = -2.0 * cosW0
    let a2Raw = 1.0 - alpha / aAmp

    guard a0Raw.isFinite, abs(a0Raw) > 1e-12 else {
      return .unity
    }

    let coeffs = BiquadCoefficients(
      b0: b0Raw / a0Raw,
      b1: b1Raw / a0Raw,
      b2: b2Raw / a0Raw,
      a1: a1Raw / a0Raw,
      a2: a2Raw / a0Raw
    )
    return coeffs.isFinite ? coeffs : .unity
  }

  /// Computes all 10 peaking EQ biquad sections for `eqCenterFrequenciesHz`.
  public static func tenBandPeaking(
    sampleRate: Double,
    gainsDb: [Float],
    q: Double = 1.41
  ) -> [BiquadCoefficients] {
    let sanitized = sanitizeEqBands(gainsDb)
    return (0..<eqBandCount).map { index in
      peaking(
        sampleRate: sampleRate,
        centerFreqHz: Double(eqCenterFrequenciesHz[index]),
        gainDb: Double(sanitized[index]),
        q: q
      )
    }
  }
}

/// Fixed-size, zero-ARC value snapshot of DSP parameters shared safely with CoreAudio's
/// real-time render callback without any heap allocations or retain/release traffic.
public struct KokisFxParameters {
  public var generation: UInt64
  public var eqEnabled: Bool
  public var band0: Float
  public var band1: Float
  public var band2: Float
  public var band3: Float
  public var band4: Float
  public var band5: Float
  public var band6: Float
  public var band7: Float
  public var band8: Float
  public var band9: Float
  public var normalize: Bool
  public var skipSilence: Bool

  public static let flat = KokisFxParameters(
    generation: 0,
    eqEnabled: false,
    band0: 0, band1: 0, band2: 0, band3: 0, band4: 0,
    band5: 0, band6: 0, band7: 0, band8: 0, band9: 0,
    normalize: false,
    skipSilence: false
  )

  @inline(__always)
  public func bandGain(at index: Int) -> Float {
    switch index {
    case 0: return band0
    case 1: return band1
    case 2: return band2
    case 3: return band3
    case 4: return band4
    case 5: return band5
    case 6: return band6
    case 7: return band7
    case 8: return band8
    case 9: return band9
    default: return 0.0
    }
  }
}

/// Real-time-safe shared FX parameter container using a heap-allocated `os_unfair_lock`
/// (preserving stable lock memory address) and a lock-free `DispatchSourceUserDataAdd`
/// channel for notifying the main queue when sustained silence is detected.
public final class KokisFxState {
  private let lock: UnsafeMutablePointer<os_unfair_lock_s>
  private var params: KokisFxParameters = .flat
  private let silenceSource: DispatchSourceUserDataAdd
  private var onSilenceDetected: (() -> Void)?

  public init() {
    lock = UnsafeMutablePointer<os_unfair_lock_s>.allocate(capacity: 1)
    lock.initialize(to: os_unfair_lock_s())
    silenceSource = DispatchSource.makeUserDataAddSource(queue: .main)
    silenceSource.setEventHandler { [weak self] in
      self?.onSilenceDetected?()
    }
    silenceSource.resume()
  }

  deinit {
    silenceSource.cancel()
    lock.deinitialize(count: 1)
    lock.deallocate()
  }

  /// Registers the main-queue callback triggered when `skipSilence` detects sustained silence.
  public func setSilenceHandler(_ handler: (() -> Void)?) {
    if Thread.isMainThread {
      onSilenceDetected = handler
    } else {
      DispatchQueue.main.async { [weak self] in
        self?.onSilenceDetected = handler
      }
    }
  }

  /// Updates live DSP parameters from the control/main thread.
  public func update(
    eqEnabled: Bool,
    eqBands: [Float],
    normalize: Bool,
    skipSilence: Bool
  ) {
    let b = sanitizeEqBands(eqBands)
    os_unfair_lock_lock(lock)
    params.generation &+= 1
    params.eqEnabled = eqEnabled
    params.band0 = b[0]
    params.band1 = b[1]
    params.band2 = b[2]
    params.band3 = b[3]
    params.band4 = b[4]
    params.band5 = b[5]
    params.band6 = b[6]
    params.band7 = b[7]
    params.band8 = b[8]
    params.band9 = b[9]
    params.normalize = normalize
    params.skipSilence = skipSilence
    os_unfair_lock_unlock(lock)
  }

  /// Non-blocking snapshot for the CoreAudio render callback.
  /// Returns `nil` only during the brief nanosecond window while the control thread writes,
  /// allowing the audio thread to keep using its cached snapshot with zero blocking.
  @inline(__always)
  public func tryReadForAudioThread() -> KokisFxParameters? {
    guard os_unfair_lock_trylock(lock) else {
      return nil
    }
    let copy = params
    os_unfair_lock_unlock(lock)
    return copy
  }

  /// Blocking snapshot for non-realtime threads (e.g. `prepare` or unit tests).
  public func read() -> KokisFxParameters {
    os_unfair_lock_lock(lock)
    let copy = params
    os_unfair_lock_unlock(lock)
    return copy
  }

  /// Lock-free, allocation-free signal from the audio render callback to main queue.
  @inline(__always)
  internal func notifySilenceFromAudioThread() {
    silenceSource.add(data: 1)
  }
}

/// Pre-allocated per-channel 10-band Direct Form II Transposed biquad bank + RMS normalizer
/// and silence detector. All buffers are allocated once outside the audio render callback.
public final class KokisDspProcessor {
  public static let maxChannels = 8

  private static let targetRms: Float = 0.19952623 // approx -14 dBFS
  private static let noiseGateRms: Float = 1e-4 // -80 dBFS gate prevents noise pumping
  private static let minNormalizerGain: Float = 0.25 // -12 dB
  private static let maxNormalizerGain: Float = 3.1622777 // +10 dB
  private static let attackSeconds: Double = 0.030
  private static let releaseSeconds: Double = 0.350
  private static let softLimiterThreshold: Float = 0.90
  private static let softLimiterCeiling: Float = 0.99
  private static let silenceThresholdRms: Float = 0.0031622777 // -50 dBFS
  private static let silenceTriggerSeconds: Double = 0.350
  private static let silenceCooldownSeconds: Double = 0.500

  private var sampleRate: Double = 44100.0
  private var cachedGeneration: UInt64 = UInt64.max
  private var cachedParams: KokisFxParameters = .flat

  // Fixed-size pre-allocated coefficient storage (10 bands).
  private let coeffs: UnsafeMutablePointer<BiquadCoefficients>
  // Fixed-size DF2T delay states: index = channel * eqBandCount + band.
  private let z1: UnsafeMutablePointer<Double>
  private let z2: UnsafeMutablePointer<Double>

  private var smoothedGain: Float = 1.0
  private var consecutiveSilentSeconds: Double = 0.0
  private var silenceCooldownRemaining: Double = 0.0

  public init(sampleRate: Double = 44100.0) {
    self.sampleRate = sampleRate > 0 ? sampleRate : 44100.0
    self.coeffs = UnsafeMutablePointer<BiquadCoefficients>.allocate(capacity: eqBandCount)
    self.coeffs.initialize(repeating: .unity, count: eqBandCount)

    let stateCount = Self.maxChannels * eqBandCount
    self.z1 = UnsafeMutablePointer<Double>.allocate(capacity: stateCount)
    self.z2 = UnsafeMutablePointer<Double>.allocate(capacity: stateCount)
    self.z1.initialize(repeating: 0.0, count: stateCount)
    self.z2.initialize(repeating: 0.0, count: stateCount)
  }

  deinit {
    coeffs.deinitialize(count: eqBandCount)
    coeffs.deallocate()
    let stateCount = Self.maxChannels * eqBandCount
    z1.deinitialize(count: stateCount)
    z1.deallocate()
    z2.deinitialize(count: stateCount)
    z2.deallocate()
  }

  public func configure(sampleRate: Double, initialParams: KokisFxParameters) {
    self.sampleRate = (sampleRate.isFinite && sampleRate > 0) ? sampleRate : 44100.0
    self.cachedGeneration = UInt64.max
    resetState()
    updateCoefficientsIfNeeded(params: initialParams)
  }

  public func resetState() {
    let stateCount = Self.maxChannels * eqBandCount
    for i in 0..<stateCount {
      z1[i] = 0.0
      z2[i] = 0.0
    }
    smoothedGain = 1.0
    consecutiveSilentSeconds = 0.0
    silenceCooldownRemaining = 0.0
  }

  @inline(__always)
  private func updateCoefficientsIfNeeded(params: KokisFxParameters) {
    guard params.generation != cachedGeneration else { return }
    cachedParams = params
    cachedGeneration = params.generation

    for band in 0..<eqBandCount {
      if params.eqEnabled {
        coeffs[band] = BiquadCoefficients.peaking(
          sampleRate: sampleRate,
          centerFreqHz: Double(eqCenterFrequenciesHz[band]),
          gainDb: Double(params.bandGain(at: band)),
          q: 1.41
        )
      } else {
        coeffs[band] = .unity
      }
    }
  }

  /// Processes a single contiguous Float32 channel buffer in-place (zero allocation).
  /// Exposed internally for unit tests as well as the `MTAudioProcessingTap` render callback.
  @inline(__always)
  public func processChannelInPlace(
    samples: UnsafeMutablePointer<Float>,
    frameCount: Int,
    channelIndex: Int,
    params: KokisFxParameters
  ) {
    updateCoefficientsIfNeeded(params: params)
    guard params.eqEnabled, frameCount > 0, channelIndex >= 0, channelIndex < Self.maxChannels else {
      return
    }
    let stateOffset = channelIndex * eqBandCount
    for band in 0..<eqBandCount {
      let c = coeffs[band]
      // Skip unity bands for zero CPU overhead on flat sliders.
      if c.b0 == 1.0 && c.b1 == 0.0 && c.b2 == 0.0 && c.a1 == 0.0 && c.a2 == 0.0 {
        continue
      }
      var s1 = z1[stateOffset + band]
      var s2 = z2[stateOffset + band]
      let b0 = c.b0
      let b1 = c.b1
      let b2 = c.b2
      let a1 = c.a1
      let a2 = c.a2

      for i in 0..<frameCount {
        let x = Double(samples[i])
        let y = b0 * x + s1
        s1 = b1 * x - a1 * y + s2
        s2 = b2 * x - a2 * y
        samples[i] = Float(y)
      }

      // Flush denormals at block boundary to keep CPU load constant during silence.
      z1[stateOffset + band] = abs(s1) < 1e-24 ? 0.0 : s1
      z2[stateOffset + band] = abs(s2) < 1e-24 ? 0.0 : s2
    }
  }

  /// Processes an `AudioBufferList` in-place on the CoreAudio render thread.
  /// Returns `true` if sustained silence exceeded the skip-silence threshold on this block.
  @inline(__always)
  public func processAudioBufferList(
    _ bufferList: UnsafeMutablePointer<AudioBufferList>,
    frameCount: Int,
    isNonInterleaved: Bool,
    channelCount: Int,
    params: KokisFxParameters
  ) -> Bool {
    guard frameCount > 0 else { return false }
    updateCoefficientsIfNeeded(params: params)

    let buffers = UnsafeMutableAudioBufferListPointer(bufferList)
    let activeChannels = min(channelCount, Self.maxChannels)

    // Step 1: 10-band peaking EQ (zero allocation).
    if params.eqEnabled {
      if isNonInterleaved {
        let count = min(buffers.count, activeChannels)
        for ch in 0..<count {
          guard let rawData = buffers[ch].mData else { continue }
          let ptr = rawData.assumingMemoryBound(to: Float.self)
          processChannelInPlace(samples: ptr, frameCount: frameCount, channelIndex: ch, params: params)
        }
      } else if let first = buffers.first, let rawData = first.mData, activeChannels > 0 {
        let ptr = rawData.assumingMemoryBound(to: Float.self)
        let stride = max(channelCount, 1)
        for ch in 0..<activeChannels {
          let stateOffset = ch * eqBandCount
          for band in 0..<eqBandCount {
            let c = coeffs[band]
            if c.b0 == 1.0 && c.b1 == 0.0 && c.b2 == 0.0 && c.a1 == 0.0 && c.a2 == 0.0 {
              continue
            }
            var s1 = z1[stateOffset + band]
            var s2 = z2[stateOffset + band]
            for i in 0..<frameCount {
              let idx = i * stride + ch
              let x = Double(ptr[idx])
              let y = c.b0 * x + s1
              s1 = c.b1 * x - c.a1 * y + s2
              s2 = c.b2 * x - c.a2 * y
              ptr[idx] = Float(y)
            }
            z1[stateOffset + band] = abs(s1) < 1e-24 ? 0.0 : s1
            z2[stateOffset + band] = abs(s2) < 1e-24 ? 0.0 : s2
          }
        }
      }
    }

    // Step 2: Vectorized RMS measurement via Accelerate (`vDSP_rmsqv`) when normalize or skipSilence is active.
    var blockRms: Float = 0.0
    if params.normalize || params.skipSilence {
      if isNonInterleaved {
        var maxRms: Float = 0.0
        let count = min(buffers.count, activeChannels)
        for ch in 0..<count {
          guard let rawData = buffers[ch].mData else { continue }
          let ptr = rawData.assumingMemoryBound(to: Float.self)
          var chRms: Float = 0.0
          vDSP_rmsqv(ptr, 1, &chRms, vDSP_Length(frameCount))
          if chRms.isFinite && chRms > maxRms {
            maxRms = chRms
          }
        }
        blockRms = maxRms
      } else if let first = buffers.first, let rawData = first.mData {
        let totalSamples = frameCount * max(channelCount, 1)
        let ptr = rawData.assumingMemoryBound(to: Float.self)
        var rms: Float = 0.0
        vDSP_rmsqv(ptr, 1, &rms, vDSP_Length(totalSamples))
        blockRms = rms.isFinite ? rms : 0.0
      }
    }

    let blockDuration = Double(frameCount) / sampleRate

    // Step 3: Soft-knee RMS loudness normalization + peak soft limiter.
    if params.normalize {
      let desiredGain: Float
      if blockRms > Self.noiseGateRms {
        desiredGain = min(
          Self.maxNormalizerGain,
          max(Self.minNormalizerGain, Self.targetRms / blockRms)
        )
      } else {
        desiredGain = 1.0
      }

      let tau = desiredGain < smoothedGain ? Self.attackSeconds : Self.releaseSeconds
      let coeff = Float(1.0 - exp(-blockDuration / tau))
      smoothedGain += (desiredGain - smoothedGain) * coeff

      var gain = smoothedGain
      if isNonInterleaved {
        let count = min(buffers.count, activeChannels)
        for ch in 0..<count {
          guard let rawData = buffers[ch].mData else { continue }
          let ptr = rawData.assumingMemoryBound(to: Float.self)
          vDSP_vsmul(ptr, 1, &gain, ptr, 1, vDSP_Length(frameCount))
          applySoftLimiterInPlace(samples: ptr, count: frameCount)
        }
      } else if let first = buffers.first, let rawData = first.mData {
        let totalSamples = frameCount * max(channelCount, 1)
        let ptr = rawData.assumingMemoryBound(to: Float.self)
        vDSP_vsmul(ptr, 1, &gain, ptr, 1, vDSP_Length(totalSamples))
        applySoftLimiterInPlace(samples: ptr, count: totalSamples)
      }
    } else {
      // Smoothly return gain toward 1.0 when normalization is toggled off.
      smoothedGain = 1.0
      // Still guard against EQ boost clipping when EQ is enabled.
      if params.eqEnabled {
        if isNonInterleaved {
          let count = min(buffers.count, activeChannels)
          for ch in 0..<count {
            guard let rawData = buffers[ch].mData else { continue }
            applySoftLimiterInPlace(
              samples: rawData.assumingMemoryBound(to: Float.self),
              count: frameCount
            )
          }
        } else if let first = buffers.first, let rawData = first.mData {
          let totalSamples = frameCount * max(channelCount, 1)
          applySoftLimiterInPlace(
            samples: rawData.assumingMemoryBound(to: Float.self),
            count: totalSamples
          )
        }
      }
    }

    // Step 4: Silence-skip energy detector.
    if params.skipSilence {
      if silenceCooldownRemaining > 0 {
        silenceCooldownRemaining = max(0.0, silenceCooldownRemaining - blockDuration)
        consecutiveSilentSeconds = 0.0
        return false
      }
      if blockRms < Self.silenceThresholdRms {
        consecutiveSilentSeconds += blockDuration
        if consecutiveSilentSeconds >= Self.silenceTriggerSeconds {
          consecutiveSilentSeconds = 0.0
          silenceCooldownRemaining = Self.silenceCooldownSeconds
          return true
        }
      } else {
        consecutiveSilentSeconds = 0.0
      }
    } else {
      consecutiveSilentSeconds = 0.0
      silenceCooldownRemaining = 0.0
    }

    return false
  }

  /// Soft-knee hyperbolic tangent peak limiter mapping `|x| > 0.90` smoothly into `(0.90, 0.99)`.
  @inline(__always)
  private func applySoftLimiterInPlace(samples: UnsafeMutablePointer<Float>, count: Int) {
    let threshold = Self.softLimiterThreshold
    let headroom = Self.softLimiterCeiling - threshold
    for i in 0..<count {
      let x = samples[i]
      let ax = abs(x)
      if ax > threshold {
        let excess = (ax - threshold) / headroom
        let limited = threshold + headroom * tanhf(excess)
        samples[i] = x >= 0 ? limited : -limited
      }
    }
  }
}

/// Retained context stored inside `MTAudioProcessingTap` storage.
private final class KokisTapContext {
  let state: KokisFxState
  let processor: KokisDspProcessor
  var didInit: Bool = false
  var isFloat32: Bool = false
  var isNonInterleaved: Bool = true
  var channelCount: Int = 2
  var lastParams: KokisFxParameters = .flat

  init(state: KokisFxState) {
    self.state = state
    self.processor = KokisDspProcessor()
    self.lastParams = state.read()
  }
}

/// Factory for creating live `AVAudioMix` instances backed by `MTAudioProcessingTap`,
/// plus an `AVAudioUnitEQ` helper for direct-PCM `AVAudioEngine` fallback.
public enum KokisAudioFxTap {
  /// Builds an `AVAudioMix` synchronously if the asset's audio track is already loaded.
  public static func makeAudioMix(for asset: AVAsset, state: KokisFxState) -> AVAudioMix? {
    guard let track = asset.tracks(withMediaType: .audio).first else {
      return nil
    }
    return makeAudioMix(forTrack: track, state: state)
  }

  /// Asynchronously loads the asset's audio track (iOS 15+ concurrency API) and attaches
  /// the live `MTAudioProcessingTap`.
  public static func makeAudioMixAsync(for asset: AVAsset, state: KokisFxState) async -> AVAudioMix? {
    guard let tracks = try? await asset.loadTracks(withMediaType: .audio),
      let track = tracks.first
    else {
      return nil
    }
    return makeAudioMix(forTrack: track, state: state)
  }

  /// Builds an `AVAudioMix` for a specific `AVAssetTrack`.
  public static func makeAudioMix(forTrack track: AVAssetTrack, state: KokisFxState) -> AVAudioMix? {
    let context = KokisTapContext(state: state)
    let clientInfo = UnsafeMutableRawPointer(Unmanaged.passRetained(context).toOpaque())

    var callbacks = MTAudioProcessingTapCallbacks(
      version: kMTAudioProcessingTapCallbacksVersion_0,
      clientInfo: clientInfo,
      init: { _, clientInfo, tapStorageOut in
        tapStorageOut.pointee = clientInfo
        if let info = clientInfo {
          let ctx = Unmanaged<KokisTapContext>.fromOpaque(info).takeUnretainedValue()
          ctx.didInit = true
        }
      },
      finalize: { tap in
        let storage = MTAudioProcessingTapGetStorage(tap)
        Unmanaged<KokisTapContext>.fromOpaque(storage).release()
      },
      prepare: { tap, _, processingFormat in
        let storage = MTAudioProcessingTapGetStorage(tap)
        let ctx = Unmanaged<KokisTapContext>.fromOpaque(storage).takeUnretainedValue()
        let asbd = processingFormat.pointee
        ctx.isFloat32 =
          (asbd.mFormatID == kAudioFormatLinearPCM)
          && ((asbd.mFormatFlags & kAudioFormatFlagIsFloat) != 0)
          && (asbd.mBitsPerChannel == 32)
        ctx.isNonInterleaved = (asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        ctx.channelCount = max(1, Int(asbd.mChannelsPerFrame))
        let initial = ctx.state.read()
        ctx.lastParams = initial
        ctx.processor.configure(sampleRate: asbd.mSampleRate, initialParams: initial)
      },
      unprepare: { tap in
        let storage = MTAudioProcessingTapGetStorage(tap)
        let ctx = Unmanaged<KokisTapContext>.fromOpaque(storage).takeUnretainedValue()
        ctx.processor.resetState()
      },
      process: { tap, numberFrames, _, bufferListInOut, numberFramesOut, flagsOut in
        let status = MTAudioProcessingTapGetSourceAudio(
          tap,
          numberFrames,
          bufferListInOut,
          flagsOut,
          nil,
          numberFramesOut
        )
        guard status == noErr else { return }

        let frames = Int(numberFramesOut.pointee)
        guard frames > 0 else { return }

        let storage = MTAudioProcessingTapGetStorage(tap)
        let ctx = Unmanaged<KokisTapContext>.fromOpaque(storage).takeUnretainedValue()
        guard ctx.isFloat32 else { return }

        if let latest = ctx.state.tryReadForAudioThread() {
          ctx.lastParams = latest
        }

        let detectedSilence = ctx.processor.processAudioBufferList(
          bufferListInOut,
          frameCount: frames,
          isNonInterleaved: ctx.isNonInterleaved,
          channelCount: ctx.channelCount,
          params: ctx.lastParams
        )
        if detectedSilence {
          ctx.state.notifySilenceFromAudioThread()
        }
      }
    )

    var tapUnmanaged: Unmanaged<MTAudioProcessingTap>?
    let status = MTAudioProcessingTapCreate(
      kCFAllocatorDefault,
      &callbacks,
      kMTAudioProcessingTapCreationFlag_PostEffects,
      &tapUnmanaged
    )

    guard status == noErr, let tap = tapUnmanaged?.takeRetainedValue() else {
      // Balance passRetained if `init` never took ownership for `finalize`.
      if !context.didInit {
        Unmanaged.passUnretained(context).release()
      }
      return nil
    }

    let inputParams = AVMutableAudioMixInputParameters(track: track)
    inputParams.audioTapProcessor = tap

    let audioMix = AVMutableAudioMix()
    audioMix.inputParameters = [inputParams]
    return audioMix
  }

  /// Configures a 10-band `AVAudioUnitEQ` matching `eqCenterFrequenciesHz` for future
  /// `AVAudioEngine` direct-PCM fallback.
  public static func configureAVAudioUnitEQ(
    _ eq: AVAudioUnitEQ,
    bands: [Float],
    enabled: Bool
  ) {
    let sanitized = sanitizeEqBands(bands)
    eq.bypass = !enabled
    let count = min(eq.bands.count, eqCenterFrequenciesHz.count)
    for index in 0..<count {
      let band = eq.bands[index]
      band.filterType = .parametric
      band.frequency = eqCenterFrequenciesHz[index]
      band.bandwidth = 1.0 // 1 octave ~= Q 1.414
      band.gain = sanitized[index]
      band.bypass = !enabled
    }
  }
}
