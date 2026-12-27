import Foundation
import MediaPlayer
import UIKit

/// Callback dispatched when lockscreen, Control Center, Dynamic Island, or Bluetooth/AirPods
/// remote commands arrive from `MPRemoteCommandCenter`.
public typealias RemoteActionHandler = (_ action: String, _ positionSeconds: Double?) -> Void

/// Enforces the 9-host HTTPS artwork allowlist across HTTP redirects too.
private final class ArtworkRedirectGuard: NSObject, URLSessionTaskDelegate {
  func urlSession(
    _ session: URLSession,
    task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse,
    newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    if isAllowedArtworkURL(request.url?.absoluteString) != nil {
      completionHandler(request)
    } else {
      completionHandler(nil)
    }
  }
}

/// Manages `MPNowPlayingInfoCenter` metadata/artwork and `MPRemoteCommandCenter`
/// lockscreen, Control Center, Dynamic Island, and AirPods/Bluetooth controls.
public final class KokisNowPlayingManager {
  private static let maxArtworkBytes = 8 * 1024 * 1024

  private let artworkCache: NSCache<NSString, UIImage>
  private let sessionDelegate = ArtworkRedirectGuard()
  private lazy var artworkSession: URLSession = {
    let config = URLSessionConfiguration.ephemeral
    config.timeoutIntervalForRequest = 10
    config.timeoutIntervalForResource = 15
    config.httpShouldSetCookies = false
    config.urlCache = nil
    return URLSession(configuration: config, delegate: sessionDelegate, delegateQueue: nil)
  }()

  private var commandTargets: [(MPRemoteCommand, Any)] = []
  private var remoteActionHandler: RemoteActionHandler?
  private var currentMetadata: NowPlayingMetadata?
  private var currentArtworkUrl: String?
  private var activeArtworkTask: URLSessionDataTask?
  private var nowPlayingInfo: [String: Any] = [:]

  public init() {
    artworkCache = NSCache<NSString, UIImage>()
    artworkCache.countLimit = 24
    artworkCache.totalCostLimit = 16 * 1024 * 1024
  }

  deinit {
    activeArtworkTask?.cancel()
    artworkSession.invalidateAndCancel()
    unregisterRemoteCommands()
  }

  /// Registers `MPRemoteCommandCenter` targets for play, pause, toggle, next, previous, stop,
  /// and timeline scrubbing (`changePlaybackPositionCommand`).
  public func registerRemoteCommands(handler: @escaping RemoteActionHandler) {
    runOnMain {
      self.unregisterRemoteCommandsLocked()
      self.remoteActionHandler = handler

      let center = MPRemoteCommandCenter.shared()

      let register: (MPRemoteCommand, @escaping (MPRemoteCommandEvent) -> MPRemoteCommandHandlerStatus) -> Void = {
        command, block in
        command.isEnabled = true
        let token = command.addTarget(handler: block)
        self.commandTargets.append((command, token))
      }

      register(center.playCommand) { [weak self] _ in
        self?.remoteActionHandler?("play", nil)
        return .success
      }

      register(center.pauseCommand) { [weak self] _ in
        self?.remoteActionHandler?("pause", nil)
        return .success
      }

      register(center.togglePlayPauseCommand) { [weak self] _ in
        self?.remoteActionHandler?("toggle", nil)
        return .success
      }

      register(center.nextTrackCommand) { [weak self] _ in
        self?.remoteActionHandler?("next", nil)
        return .success
      }

      register(center.previousTrackCommand) { [weak self] _ in
        self?.remoteActionHandler?("previous", nil)
        return .success
      }

      register(center.stopCommand) { [weak self] _ in
        self?.remoteActionHandler?("stop", nil)
        return .success
      }

      register(center.changePlaybackPositionCommand) { [weak self] event in
        guard let posEvent = event as? MPChangePlaybackPositionCommandEvent,
          posEvent.positionTime.isFinite,
          posEvent.positionTime >= 0
        else {
          return .commandFailed
        }
        self?.remoteActionHandler?("seek", posEvent.positionTime)
        return .success
      }
    }
  }

  public func unregisterRemoteCommands() {
    if Thread.isMainThread {
      unregisterRemoteCommandsLocked()
    } else {
      DispatchQueue.main.async { [weak self] in
        self?.unregisterRemoteCommandsLocked()
      }
    }
  }

  private func unregisterRemoteCommandsLocked() {
    for (command, token) in commandTargets {
      command.removeTarget(token)
    }
    commandTargets.removeAll()
    remoteActionHandler = nil
  }

  /// Updates `MPNowPlayingInfoCenter` metadata and starts cached async artwork loading
  /// restricted strictly by `isAllowedArtworkURL`.
  public func updateMetadata(
    _ metadata: NowPlayingMetadata,
    position: Double?,
    duration: Double?,
    rate: Float
  ) {
    runOnMain {
      let previousArtworkUrl = self.currentArtworkUrl
      self.currentMetadata = metadata

      var info: [String: Any] = [
        MPMediaItemPropertyTitle: metadata.title,
        MPMediaItemPropertyArtist: metadata.artist,
        MPNowPlayingInfoPropertyDefaultPlaybackRate: 1.0,
        MPNowPlayingInfoPropertyPlaybackRate: Double(rate.isFinite ? rate : 0.0),
        MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.audio.rawValue
      ]

      if let album = metadata.album, !album.isEmpty {
        info[MPMediaItemPropertyAlbumTitle] = album
      }

      if let effectiveDuration = Self.bestDuration(runtime: duration, metadata: metadata.durationSeconds) {
        info[MPMediaItemPropertyPlaybackDuration] = effectiveDuration
      }

      if let pos = position, pos.isFinite, pos >= 0 {
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = pos
      } else {
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = 0.0
      }

      // Preserve existing artwork if the artwork URL did not change.
      let allowedUrl = isAllowedArtworkURL(metadata.artworkUrl)
      let allowedUrlString = allowedUrl?.absoluteString
      if let urlStr = allowedUrlString, urlStr == previousArtworkUrl,
        let existingArt = self.nowPlayingInfo[MPMediaItemPropertyArtwork]
      {
        info[MPMediaItemPropertyArtwork] = existingArt
      }

      self.nowPlayingInfo = info
      self.publishNowPlayingInfo(rate: rate)

      // Cancel stale artwork fetch whenever the artwork target changes.
      if allowedUrlString != previousArtworkUrl {
        self.activeArtworkTask?.cancel()
        self.activeArtworkTask = nil
        self.currentArtworkUrl = allowedUrlString
      }

      guard let validArtworkUrl = allowedUrl else {
        return
      }

      let cacheKey = validArtworkUrl.absoluteString as NSString
      if let cachedImage = self.artworkCache.object(forKey: cacheKey) {
        self.applyArtwork(cachedImage, expectedTrackId: metadata.id, expectedUrl: validArtworkUrl.absoluteString)
        return
      }

      let trackId = metadata.id
      let urlString = validArtworkUrl.absoluteString
      var request = URLRequest(url: validArtworkUrl)
      request.cachePolicy = .reloadIgnoringLocalCacheData
      request.httpMethod = "GET"

      let task = self.artworkSession.dataTask(with: request) { [weak self] data, response, error in
        guard let self = self, error == nil, let data = data else { return }
        guard data.count > 0, data.count <= Self.maxArtworkBytes else { return }
        if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
          return
        }
        guard let image = UIImage(data: data) else { return }
        let pixelCost = Int(image.size.width * image.size.height * image.scale * image.scale * 4)
        self.artworkCache.setObject(image, forKey: cacheKey, cost: max(data.count, pixelCost))

        DispatchQueue.main.async { [weak self] in
          self?.applyArtwork(image, expectedTrackId: trackId, expectedUrl: urlString)
        }
      }
      self.activeArtworkTask = task
      task.resume()
    }
  }

  /// Updates elapsed position, duration, and playback rate without refilling or clearing artwork.
  public func updatePlaybackProgress(position: Double?, duration: Double?, rate: Float) {
    runOnMain {
      guard self.currentMetadata != nil || !self.nowPlayingInfo.isEmpty else {
        MPNowPlayingInfoCenter.default().playbackState = rate > 0 ? .playing : .paused
        return
      }
      if let pos = position, pos.isFinite, pos >= 0 {
        self.nowPlayingInfo[MPNowPlayingInfoPropertyElapsedPlaybackTime] = pos
      }
      if let effectiveDuration = Self.bestDuration(
        runtime: duration,
        metadata: self.currentMetadata?.durationSeconds
      ) {
        self.nowPlayingInfo[MPMediaItemPropertyPlaybackDuration] = effectiveDuration
      }
      self.nowPlayingInfo[MPNowPlayingInfoPropertyPlaybackRate] = Double(rate.isFinite ? rate : 0.0)
      self.publishNowPlayingInfo(rate: rate)
    }
  }

  /// Clears Now Playing metadata, artwork, and cancels any in-flight artwork fetch.
  public func clear() {
    runOnMain {
      self.activeArtworkTask?.cancel()
      self.activeArtworkTask = nil
      self.currentMetadata = nil
      self.currentArtworkUrl = nil
      self.nowPlayingInfo.removeAll()
      MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
      MPNowPlayingInfoCenter.default().playbackState = .stopped
    }
  }

  private func applyArtwork(_ image: UIImage, expectedTrackId: String, expectedUrl: String) {
    guard currentMetadata?.id == expectedTrackId, currentArtworkUrl == expectedUrl else {
      return
    }
    let artwork = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
    nowPlayingInfo[MPMediaItemPropertyArtwork] = artwork
    let currentRate = (nowPlayingInfo[MPNowPlayingInfoPropertyPlaybackRate] as? Double) ?? 0.0
    publishNowPlayingInfo(rate: Float(currentRate))
  }

  private func publishNowPlayingInfo(rate: Float) {
    let center = MPNowPlayingInfoCenter.default()
    center.nowPlayingInfo = nowPlayingInfo
    center.playbackState = rate > 0 ? .playing : .paused
  }

  private static func bestDuration(runtime: Double?, metadata: Double?) -> Double? {
    if let d = runtime, d.isFinite, d > 0 {
      return d
    }
    if let m = metadata, m.isFinite, m > 0 {
      return m
    }
    return nil
  }

  private func runOnMain(_ work: @escaping () -> Void) {
    if Thread.isMainThread {
      work()
    } else {
      DispatchQueue.main.async(execute: work)
    }
  }
}
