import Foundation

/// Valid haptic feedback styles shared across Rust, Android, and iOS.
public let validHapticStyles: Set<String> = [
  "selection",
  "light",
  "medium",
  "heavy",
  "success",
  "warning",
  "error"
]

/// Valid Liquid Glass backdrop styles shared across Rust, Android, and iOS.
public let validGlassStyles: Set<String> = [
  "regular",
  "clear",
  "off"
]

/// Valid automotive media item kinds shared across Rust, Android Auto, and iOS CarPlay.
public let validAutomotiveKinds: Set<String> = [
  "track",
  "playlist",
  "album"
]

/// Exact 3-host HTTPS allowlist for native share sheet URLs.
/// Signed media stream hosts such as `googlevideo.com` are strictly excluded.
public let allowedShareHosts: Set<String> = [
  "music.youtube.com",
  "www.youtube.com",
  "youtu.be"
]

/// Exact 9-host HTTPS allowlist for remote track artwork loading, matching Rust and Android.
public let allowedArtworkHosts: Set<String> = [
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

/// Lower bound for reported iOS Dynamic Type scale factor.
public let minDynamicTypeScale: Float = 0.75

/// Upper bound for reported iOS Dynamic Type scale factor.
public let maxDynamicTypeScale: Float = 2.0

/// Lower bound for native Liquid Glass bottom inset in CSS points/pixels.
public let minLiquidGlassBottomInsetPx: Double = 0.0

/// Upper bound for native Liquid Glass bottom inset in CSS points/pixels.
public let maxLiquidGlassBottomInsetPx: Double = 400.0

/// Maximum UTF-8 byte length accepted for a shared track URL.
public let maxShareUrlBytes: Int = 1_024

/// Maximum UTF-8 byte length accepted for shared track title or artist strings.
public let maxShareTextBytes: Int = 256

/// Maximum UTF-8 byte length accepted for remote artwork URLs.
public let maxArtworkUrlBytes: Int = 2_048

/// Maximum number of automotive library sections retained for CarPlay / Android Auto.
public let maxAutomotiveSections: Int = 8

/// Maximum number of items retained per automotive section.
public let maxAutomotiveItemsPerSection: Int = 50

/// Maximum ASCII byte length for an automotive section or media identifier.
public let maxAutomotiveIdLength: Int = 64

/// Maximum character count retained for sanitized automotive titles and subtitles.
public let maxAutomotiveTextChars: Int = 256

/// Validation errors returned when native platform command arguments fail contract checks.
public enum KokisPlatformValidationError: LocalizedError, Equatable {
  case invalidHapticStyle(String)
  case invalidGlassStyle(String)
  case invalidGlassBottomInset
  case invalidShareTitle
  case invalidShareArtist
  case invalidShareUrl

  public var errorDescription: String? {
    switch self {
    case let .invalidHapticStyle(style):
      return "Unsupported haptic feedback style: \(style)"
    case let .invalidGlassStyle(style):
      return "Unsupported Liquid Glass style: \(style)"
    case .invalidGlassBottomInset:
      return "Liquid Glass bottomInsetPx must be a finite number in 0...400"
    case .invalidShareTitle:
      return "Share title must be non-empty, <= 256 bytes, and free of control characters"
    case .invalidShareArtist:
      return "Share artist must be <= 256 bytes and free of control characters"
    case .invalidShareUrl:
      return "Share URL must be an HTTPS music.youtube.com, www.youtube.com, or youtu.be link"
    }
  }
}

/// Validated share sheet payload returned by `KokisPlatformValidation.validateShareTrackArgs(_:)`.
public struct ValidatedShareTrack: Equatable {
  public let title: String
  public let artist: String
  public let url: URL

  public init(title: String, artist: String, url: URL) {
    self.title = title
    self.artist = artist
    self.url = url
  }
}

/// Pure Foundation security validation and sanitization helpers for `KokisPlatformPlugin`.
public enum KokisPlatformValidation {
  /// Returns `true` when `scalar` is an ASCII/Unicode C0 or C1 control scalar (`< 0x20` or `0x7F...0x9F`).
  private static func isControlScalar(_ scalar: UnicodeScalar) -> Bool {
    return scalar.value < 0x20 || (scalar.value >= 0x7F && scalar.value <= 0x9F)
  }

  /// Returns `true` when `raw` contains C0/C1 control characters (`< 0x20` or `0x7F...0x9F`).
  public static func hasControlCharacters(_ raw: String) -> Bool {
    for scalar in raw.unicodeScalars {
      if isControlScalar(scalar) {
        return true
      }
    }
    return false
  }

  /// Returns `true` when `raw` contains control characters, whitespace, or backslashes.
  private static func hasDisallowedUrlCharacters(_ raw: String) -> Bool {
    for scalar in raw.unicodeScalars {
      if isControlScalar(scalar) || scalar.properties.isWhitespace || scalar == "\\" {
        return true
      }
    }
    return false
  }

  /// Returns `true` if the URL authority segment contains `@` (userinfo indicator), guarding
  /// against parser differentials such as `https://@host/`.
  private static func hasAuthorityAtSign(_ raw: String) -> Bool {
    guard let schemeRange = raw.range(of: "://") else {
      return false
    }
    let afterScheme = raw[schemeRange.upperBound...]
    let authorityEnd =
      afterScheme.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" })
      ?? afterScheme.endIndex
    return afterScheme[..<authorityEnd].contains("@")
  }

  /// Returns `true` if the URL authority segment is immediately followed by `/`.
  private static func hasSlashPathAfterAuthority(_ raw: String) -> Bool {
    guard let schemeRange = raw.range(of: "://") else {
      return false
    }
    let afterScheme = raw[schemeRange.upperBound...]
    let authorityEnd =
      afterScheme.firstIndex(where: { $0 == "/" || $0 == "?" || $0 == "#" })
      ?? afterScheme.endIndex
    return authorityEnd < afterScheme.endIndex && afterScheme[authorityEnd] == "/"
  }

  /// Returns `true` when a URL path contains traversal sequences or disallowed encoded separators.
  private static func hasPathTraversal(_ percentEncodedPath: String, decodedPath: String) -> Bool {
    let lowerEncoded = percentEncodedPath.lowercased()
    if lowerEncoded.contains("..")
      || lowerEncoded.contains("//")
      || lowerEncoded.contains("\\")
      || lowerEncoded.contains("%2e")
      || lowerEncoded.contains("%2f")
      || lowerEncoded.contains("%5c")
      || lowerEncoded.contains("%00")
    {
      return true
    }
    if decodedPath.contains("..") || decodedPath.contains("\\") || decodedPath.contains("\0") {
      return true
    }
    return false
  }

  /// Validates that `style` is one of the 7 supported haptic feedback styles.
  public static func isValidHapticStyle(_ style: String) -> Bool {
    return validHapticStyles.contains(style)
  }

  /// Validates that `style` is one of `"regular"`, `"clear"`, or `"off"`.
  public static func isValidGlassStyle(_ style: String) -> Bool {
    return validGlassStyles.contains(style)
  }

  /// Validates that `bottomInsetPx` is finite and within `0.0...400.0`.
  public static func isValidLiquidGlassBottomInset(_ bottomInsetPx: Double) -> Bool {
    return bottomInsetPx.isFinite
      && bottomInsetPx >= minLiquidGlassBottomInsetPx
      && bottomInsetPx <= maxLiquidGlassBottomInsetPx
  }

  /// Validates a `LiquidGlassArgs` payload before mutating the native backdrop.
  /// Returns `nil` when valid, or the corresponding `KokisPlatformValidationError`.
  public static func validateGlassArgs(_ args: LiquidGlassArgs) -> KokisPlatformValidationError? {
    guard isValidGlassStyle(args.style) else {
      return .invalidGlassStyle(args.style)
    }
    guard isValidLiquidGlassBottomInset(args.bottomInsetPx) else {
      return .invalidGlassBottomInset
    }
    return nil
  }

  /// Strictly validates that `raw` is an HTTPS URL (default/443 port, no userinfo, no control
  /// characters, `<= 1024` UTF-8 bytes) on `music.youtube.com`, `www.youtube.com`, or `youtu.be`.
  /// Strictly rejects `googlevideo.com`, `http://`, and all other hosts.
  public static func isAllowedShareURL(_ raw: String) -> URL? {
    guard !raw.isEmpty, raw.utf8.count <= maxShareUrlBytes else {
      return nil
    }
    guard !hasDisallowedUrlCharacters(raw), !hasAuthorityAtSign(raw) else {
      return nil
    }
    guard let components = URLComponents(string: raw) else {
      return nil
    }
    guard components.scheme?.lowercased() == "https" else {
      return nil
    }
    guard components.user == nil,
      components.password == nil,
      components.percentEncodedUser == nil,
      components.percentEncodedPassword == nil
    else {
      return nil
    }
    if let port = components.port, port != 443 {
      return nil
    }
    guard let rawHost = components.host, !rawHost.isEmpty else {
      return nil
    }
    let host = rawHost.lowercased()
    guard allowedShareHosts.contains(host) else {
      return nil
    }
    guard !hasPathTraversal(components.percentEncodedPath, decodedPath: components.path) else {
      return nil
    }
    guard let url = components.url,
      url.scheme?.lowercased() == "https",
      url.host?.lowercased() == host,
      url.user == nil,
      url.password == nil
    else {
      return nil
    }
    if let urlPort = url.port, urlPort != 443 {
      return nil
    }
    return url
  }

  /// Validates `ShareTrackArgs` and returns trimmed title, trimmed artist, and validated HTTPS URL.
  public static func validateShareTrackArgs(
    _ args: ShareTrackArgs
  ) -> Result<ValidatedShareTrack, KokisPlatformValidationError> {
    guard !hasControlCharacters(args.title) else {
      return .failure(.invalidShareTitle)
    }
    let trimmedTitle = args.title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmedTitle.isEmpty, args.title.utf8.count <= maxShareTextBytes else {
      return .failure(.invalidShareTitle)
    }
    guard !hasControlCharacters(args.artist) else {
      return .failure(.invalidShareArtist)
    }
    let trimmedArtist = args.artist.trimmingCharacters(in: .whitespacesAndNewlines)
    guard args.artist.utf8.count <= maxShareTextBytes else {
      return .failure(.invalidShareArtist)
    }
    guard let url = isAllowedShareURL(args.url) else {
      return .failure(.invalidShareUrl)
    }
    return .success(ValidatedShareTrack(title: trimmedTitle, artist: trimmedArtist, url: url))
  }

  /// Strictly validates an artwork URL against the exact 9-host HTTPS allowlist.
  public static func isAllowedArtworkURL(_ raw: String?) -> URL? {
    guard let raw = raw, !raw.isEmpty, raw.utf8.count <= maxArtworkUrlBytes else {
      return nil
    }
    guard !hasDisallowedUrlCharacters(raw),
      !hasAuthorityAtSign(raw),
      hasSlashPathAfterAuthority(raw)
    else {
      return nil
    }
    guard let components = URLComponents(string: raw) else {
      return nil
    }
    guard components.scheme?.lowercased() == "https" else {
      return nil
    }
    guard components.user == nil,
      components.password == nil,
      components.percentEncodedUser == nil,
      components.percentEncodedPassword == nil
    else {
      return nil
    }
    if let port = components.port, port != 443 {
      return nil
    }
    guard components.fragment == nil, components.path.hasPrefix("/") else {
      return nil
    }
    guard let rawHost = components.host, !rawHost.isEmpty else {
      return nil
    }
    let host = rawHost.lowercased()
    guard allowedArtworkHosts.contains(host) else {
      return nil
    }
    guard !hasPathTraversal(components.percentEncodedPath, decodedPath: components.path) else {
      return nil
    }
    guard let url = components.url,
      url.scheme?.lowercased() == "https",
      url.host?.lowercased() == host,
      url.user == nil,
      url.password == nil
    else {
      return nil
    }
    if let urlPort = url.port, urlPort != 443 {
      return nil
    }
    return url
  }

  /// Clamps a Dynamic Type scale factor into `0.75...2.0`, defaulting non-finite values to `1.0`.
  public static func clampDynamicTypeScale(_ scale: Float) -> Float {
    guard scale.isFinite else {
      return 1.0
    }
    return min(maxDynamicTypeScale, max(minDynamicTypeScale, scale))
  }

  /// Validates an exact `#RRGGBB` 6-digit hexadecimal RGB color string.
  public static func isValidHexColor(_ raw: String) -> Bool {
    let bytes = Array(raw.utf8)
    guard bytes.count == 7, bytes[0] == 0x23 else { // '#'
      return false
    }
    for index in 1..<7 {
      let b = bytes[index]
      let isHex =
        (b >= 0x30 && b <= 0x39) // 0-9
        || (b >= 0x41 && b <= 0x46) // A-F
        || (b >= 0x61 && b <= 0x66) // a-f
      if !isHex {
        return false
      }
    }
    return true
  }

  /// Validates that an automotive section/item ID consists of `1...64` ASCII `[A-Za-z0-9_-]` bytes.
  public static func isValidAutomotiveId(_ raw: String) -> Bool {
    let utf8 = raw.utf8
    guard !utf8.isEmpty, utf8.count <= maxAutomotiveIdLength else {
      return false
    }
    return utf8.allSatisfy { byte in
      (byte >= 0x30 && byte <= 0x39) // 0-9
        || (byte >= 0x41 && byte <= 0x5A) // A-Z
        || (byte >= 0x61 && byte <= 0x7A) // a-z
        || byte == 0x5F // _
        || byte == 0x2D // -
    }
  }

  /// Validates that `kind` is one of `"track"`, `"playlist"`, or `"album"`.
  public static func isValidAutomotiveKind(_ kind: String) -> Bool {
    return validAutomotiveKinds.contains(kind)
  }

  /// Strips C0/C1 control characters (`< 0x20` and `0x7F...0x9F`), trims outer whitespace, and caps
  /// the resulting string to `maxChars` Unicode characters.
  public static func sanitizeText(_ raw: String, maxChars: Int) -> String {
    guard maxChars > 0 else {
      return ""
    }
    var scalars = String.UnicodeScalarView()
    scalars.reserveCapacity(raw.unicodeScalars.count)
    for scalar in raw.unicodeScalars {
      if isControlScalar(scalar) {
        continue
      }
      scalars.append(scalar)
    }
    let cleaned = String(scalars).trimmingCharacters(in: .whitespacesAndNewlines)
    if cleaned.count <= maxChars {
      return cleaned
    }
    return String(cleaned.prefix(maxChars))
  }

  /// Sanitizes automotive browse sections for CarPlay:
  /// - Caps to at most `maxAutomotiveSections` (8) valid sections with unique IDs.
  /// - Caps each section to at most `maxAutomotiveItemsPerSection` (50) valid items.
  /// - Strips control characters and bounds titles/subtitles.
  /// - Filters out invalid IDs, invalid item kinds, and empty titles.
  /// - Drops any `artworkUrl` not matching the exact 9-host HTTPS allowlist.
  public static func sanitizeAutomotiveSections(
    _ sections: [AutomotiveSection]
  ) -> [AutomotiveSection] {
    var result: [AutomotiveSection] = []
    result.reserveCapacity(min(sections.count, maxAutomotiveSections))
    var seenSectionIds = Set<String>()

    for section in sections {
      if result.count >= maxAutomotiveSections {
        break
      }
      guard isValidAutomotiveId(section.id) else {
        continue
      }
      guard seenSectionIds.insert(section.id).inserted else {
        continue
      }
      let cleanSectionTitle = sanitizeText(section.title, maxChars: maxAutomotiveTextChars)
      guard !cleanSectionTitle.isEmpty else {
        continue
      }

      var cleanItems: [AutomotiveItem] = []
      cleanItems.reserveCapacity(min(section.items.count, maxAutomotiveItemsPerSection))

      for item in section.items {
        if cleanItems.count >= maxAutomotiveItemsPerSection {
          break
        }
        guard isValidAutomotiveId(item.id), isValidAutomotiveKind(item.kind) else {
          continue
        }
        let cleanTitle = sanitizeText(item.title, maxChars: maxAutomotiveTextChars)
        guard !cleanTitle.isEmpty else {
          continue
        }
        let cleanSubtitle = sanitizeText(item.subtitle, maxChars: maxAutomotiveTextChars)
        let safeArtworkUrl = isAllowedArtworkURL(item.artworkUrl)?.absoluteString
        cleanItems.append(
          AutomotiveItem(
            id: item.id,
            title: cleanTitle,
            subtitle: cleanSubtitle,
            kind: item.kind,
            artworkUrl: safeArtworkUrl
          )
        )
      }

      result.append(
        AutomotiveSection(
          id: section.id,
          title: cleanSectionTitle,
          items: cleanItems
        )
      )
    }

    return result
  }
}

// MARK: - Top-level Convenience Functions

public func isValidHapticStyle(_ style: String) -> Bool {
  KokisPlatformValidation.isValidHapticStyle(style)
}

public func isValidGlassStyle(_ style: String) -> Bool {
  KokisPlatformValidation.isValidGlassStyle(style)
}

public func isAllowedShareURL(_ raw: String) -> URL? {
  KokisPlatformValidation.isAllowedShareURL(raw)
}

public func isAllowedArtworkURL(_ raw: String?) -> URL? {
  KokisPlatformValidation.isAllowedArtworkURL(raw)
}

public func clampDynamicTypeScale(_ scale: Float) -> Float {
  KokisPlatformValidation.clampDynamicTypeScale(scale)
}

public func isValidAutomotiveId(_ raw: String) -> Bool {
  KokisPlatformValidation.isValidAutomotiveId(raw)
}

public func sanitizeAutomotiveSections(_ sections: [AutomotiveSection]) -> [AutomotiveSection] {
  KokisPlatformValidation.sanitizeAutomotiveSections(sections)
}

// MARK: - Shared Plugin Codable Models (100% camelCase parity with Rust `src/models.rs`)

public struct HapticArgs: Codable, Equatable {
  public let style: String

  public init(style: String) {
    self.style = style
  }
}

public struct SystemAppearanceResponse: Codable, Equatable {
  public let materialYouSeedHex: String?
  public let materialYouPrimaryHex: String?
  public let materialYouSecondaryHex: String?
  public let materialYouTertiaryHex: String?
  public let dynamicTypeScale: Float
  public let reducedTransparency: Bool
  public let reducedMotion: Bool
  public let nativeGlassAvailable: Bool
  public let darkMode: Bool

  enum CodingKeys: String, CodingKey {
    case materialYouSeedHex
    case materialYouPrimaryHex
    case materialYouSecondaryHex
    case materialYouTertiaryHex
    case dynamicTypeScale
    case reducedTransparency
    case reducedMotion
    case nativeGlassAvailable
    case darkMode
  }

  public init(
    materialYouSeedHex: String? = nil,
    materialYouPrimaryHex: String? = nil,
    materialYouSecondaryHex: String? = nil,
    materialYouTertiaryHex: String? = nil,
    dynamicTypeScale: Float = 1.0,
    reducedTransparency: Bool = false,
    reducedMotion: Bool = false,
    nativeGlassAvailable: Bool = false,
    darkMode: Bool = true
  ) {
    self.materialYouSeedHex = materialYouSeedHex
    self.materialYouPrimaryHex = materialYouPrimaryHex
    self.materialYouSecondaryHex = materialYouSecondaryHex
    self.materialYouTertiaryHex = materialYouTertiaryHex
    self.dynamicTypeScale = clampDynamicTypeScale(dynamicTypeScale)
    self.reducedTransparency = reducedTransparency
    self.reducedMotion = reducedMotion
    self.nativeGlassAvailable = nativeGlassAvailable
    self.darkMode = darkMode
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.materialYouSeedHex = try container.decodeIfPresent(String.self, forKey: .materialYouSeedHex)
    self.materialYouPrimaryHex = try container.decodeIfPresent(
      String.self,
      forKey: .materialYouPrimaryHex
    )
    self.materialYouSecondaryHex = try container.decodeIfPresent(
      String.self,
      forKey: .materialYouSecondaryHex
    )
    self.materialYouTertiaryHex = try container.decodeIfPresent(
      String.self,
      forKey: .materialYouTertiaryHex
    )
    let rawScale = try container.decodeIfPresent(Float.self, forKey: .dynamicTypeScale) ?? 1.0
    self.dynamicTypeScale = clampDynamicTypeScale(rawScale)
    self.reducedTransparency =
      try container.decodeIfPresent(Bool.self, forKey: .reducedTransparency) ?? false
    self.reducedMotion = try container.decodeIfPresent(Bool.self, forKey: .reducedMotion) ?? false
    self.nativeGlassAvailable =
      try container.decodeIfPresent(Bool.self, forKey: .nativeGlassAvailable) ?? false
    self.darkMode = try container.decodeIfPresent(Bool.self, forKey: .darkMode) ?? true
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(materialYouSeedHex, forKey: .materialYouSeedHex)
    try container.encode(materialYouPrimaryHex, forKey: .materialYouPrimaryHex)
    try container.encode(materialYouSecondaryHex, forKey: .materialYouSecondaryHex)
    try container.encode(materialYouTertiaryHex, forKey: .materialYouTertiaryHex)
    try container.encode(dynamicTypeScale, forKey: .dynamicTypeScale)
    try container.encode(reducedTransparency, forKey: .reducedTransparency)
    try container.encode(reducedMotion, forKey: .reducedMotion)
    try container.encode(nativeGlassAvailable, forKey: .nativeGlassAvailable)
    try container.encode(darkMode, forKey: .darkMode)
  }
}

public struct SystemBarStyleArgs: Codable, Equatable {
  public let darkIcons: Bool

  public init(darkIcons: Bool) {
    self.darkIcons = darkIcons
  }
}

public struct LiquidGlassArgs: Codable, Equatable {
  public let enabled: Bool
  public let style: String
  public let bottomInsetPx: Double

  enum CodingKeys: String, CodingKey {
    case enabled
    case style
    case bottomInsetPx
  }

  public init(enabled: Bool, style: String = "regular", bottomInsetPx: Double = 0.0) {
    self.enabled = enabled
    self.style = style
    self.bottomInsetPx = bottomInsetPx
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.enabled = try container.decode(Bool.self, forKey: .enabled)
    self.style = try container.decode(String.self, forKey: .style)
    self.bottomInsetPx = try container.decodeIfPresent(Double.self, forKey: .bottomInsetPx) ?? 0.0
  }
}

public struct LiquidGlassResponse: Codable, Equatable {
  public let applied: Bool
  public let nativeGlassAvailable: Bool

  public init(applied: Bool, nativeGlassAvailable: Bool) {
    self.applied = applied
    self.nativeGlassAvailable = nativeGlassAvailable
  }
}

public struct CanGoBackArgs: Codable, Equatable {
  public let canGoBack: Bool

  public init(canGoBack: Bool) {
    self.canGoBack = canGoBack
  }
}

public struct ShareTrackArgs: Codable, Equatable {
  public let title: String
  public let artist: String
  public let url: String

  enum CodingKeys: String, CodingKey {
    case title
    case artist
    case url
  }

  public init(title: String, artist: String, url: String) {
    self.title = title
    self.artist = artist
    self.url = url
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.title = try container.decode(String.self, forKey: .title)
    self.artist = try container.decodeIfPresent(String.self, forKey: .artist) ?? ""
    self.url = try container.decode(String.self, forKey: .url)
  }
}

public struct ShareTrackResponse: Codable, Equatable {
  public let shared: Bool

  public init(shared: Bool) {
    self.shared = shared
  }
}

public struct AutomotiveItem: Codable, Equatable {
  public let id: String
  public let title: String
  public let subtitle: String
  public let kind: String
  public let artworkUrl: String?

  enum CodingKeys: String, CodingKey {
    case id
    case title
    case subtitle
    case kind
    case artworkUrl
  }

  public init(
    id: String,
    title: String,
    subtitle: String = "",
    kind: String = "track",
    artworkUrl: String? = nil
  ) {
    self.id = id
    self.title = title
    self.subtitle = subtitle
    self.kind = kind
    self.artworkUrl = artworkUrl
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.id = try container.decode(String.self, forKey: .id)
    self.title = try container.decode(String.self, forKey: .title)
    self.subtitle = try container.decodeIfPresent(String.self, forKey: .subtitle) ?? ""
    self.kind = try container.decode(String.self, forKey: .kind)
    self.artworkUrl = try container.decodeIfPresent(String.self, forKey: .artworkUrl)
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(id, forKey: .id)
    try container.encode(title, forKey: .title)
    try container.encode(subtitle, forKey: .subtitle)
    try container.encode(kind, forKey: .kind)
    try container.encode(artworkUrl, forKey: .artworkUrl)
  }
}

public struct AutomotiveSection: Codable, Equatable {
  public let id: String
  public let title: String
  public let items: [AutomotiveItem]

  enum CodingKeys: String, CodingKey {
    case id
    case title
    case items
  }

  public init(id: String, title: String, items: [AutomotiveItem] = []) {
    self.id = id
    self.title = title
    self.items = items
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.id = try container.decode(String.self, forKey: .id)
    self.title = try container.decode(String.self, forKey: .title)
    self.items = try container.decodeIfPresent([AutomotiveItem].self, forKey: .items) ?? []
  }
}

public struct SyncAutomotiveLibraryArgs: Codable, Equatable {
  public let sections: [AutomotiveSection]

  enum CodingKeys: String, CodingKey {
    case sections
  }

  public init(sections: [AutomotiveSection]) {
    self.sections = sections
  }

  public init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.sections = try container.decodeIfPresent([AutomotiveSection].self, forKey: .sections) ?? []
  }
}

public struct AckResponse: Codable, Equatable {
  public let ok: Bool

  public init(ok: Bool = true) {
    self.ok = ok
  }
}
