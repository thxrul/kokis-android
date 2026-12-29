import Foundation
import UIKit

/// Dispatches native iOS UIKit haptic feedback, reads accessibility/Dynamic Type/appearance
/// snapshots, and observes live system appearance changes.
public final class KokisHapticsAndAppearance {
  private let notificationCenter: NotificationCenter
  private let lock = NSLock()
  private var observerTokens: [NSObjectProtocol] = []
  private var lastEmittedAppearance: SystemAppearanceResponse?
  private var appearanceChangedHandler: ((SystemAppearanceResponse) -> Void)?

  // Main-thread-only lazily created feedback generators.
  private var selectionGenerator: UISelectionFeedbackGenerator?
  private var lightImpactGenerator: UIImpactFeedbackGenerator?
  private var mediumImpactGenerator: UIImpactFeedbackGenerator?
  private var heavyImpactGenerator: UIImpactFeedbackGenerator?
  private var notificationGenerator: UINotificationFeedbackGenerator?

  /// Invoked on the main thread when accessibility, Dynamic Type, or system appearance changes.
  public var onAppearanceChanged: ((SystemAppearanceResponse) -> Void)? {
    get {
      lock.lock()
      defer { lock.unlock() }
      return appearanceChangedHandler
    }
    set {
      lock.lock()
      appearanceChangedHandler = newValue
      lock.unlock()
    }
  }

  public init(notificationCenter: NotificationCenter = .default) {
    self.notificationCenter = notificationCenter
  }

  deinit {
    stopObserving()
  }

  /// Runtime check for iOS 26+ `UIGlassEffect` so the package builds cleanly against both
  /// Xcode 16 (iOS 18 SDK) and Xcode 26 (iOS 26 SDK).
  public static func isNativeGlassAvailable() -> Bool {
    return NSClassFromString("UIGlassEffect") != nil
  }

  /// Dispatches the requested haptic feedback style on the main thread.
  public func triggerHaptic(style: String) {
    guard KokisPlatformValidation.isValidHapticStyle(style) else {
      return
    }
    runOnMain { [weak self] in
      guard let self = self else { return }
      switch style {
      case "selection":
        let generator = self.selectionGenerator ?? UISelectionFeedbackGenerator()
        self.selectionGenerator = generator
        generator.prepare()
        generator.selectionChanged()
      case "light":
        let generator = self.lightImpactGenerator ?? UIImpactFeedbackGenerator(style: .light)
        self.lightImpactGenerator = generator
        generator.prepare()
        generator.impactOccurred()
      case "medium":
        let generator = self.mediumImpactGenerator ?? UIImpactFeedbackGenerator(style: .medium)
        self.mediumImpactGenerator = generator
        generator.prepare()
        generator.impactOccurred()
      case "heavy":
        let generator = self.heavyImpactGenerator ?? UIImpactFeedbackGenerator(style: .heavy)
        self.heavyImpactGenerator = generator
        generator.prepare()
        generator.impactOccurred()
      case "success":
        let generator = self.notificationGenerator ?? UINotificationFeedbackGenerator()
        self.notificationGenerator = generator
        generator.prepare()
        generator.notificationOccurred(.success)
      case "warning":
        let generator = self.notificationGenerator ?? UINotificationFeedbackGenerator()
        self.notificationGenerator = generator
        generator.prepare()
        generator.notificationOccurred(.warning)
      case "error":
        let generator = self.notificationGenerator ?? UINotificationFeedbackGenerator()
        self.notificationGenerator = generator
        generator.prepare()
        generator.notificationOccurred(.error)
      default:
        break
      }
    }
  }

  /// Reads the current iOS accessibility, Dynamic Type, dark mode, and Liquid Glass availability
  /// snapshot. Must be invoked on the main thread.
  public func currentAppearance(viewController: UIViewController?) -> SystemAppearanceResponse {
    let reducedTransparency = UIAccessibility.isReduceTransparencyEnabled
    let reducedMotion = UIAccessibility.isReduceMotionEnabled
    let scaledPointSize = UIFontMetrics.default.scaledValue(
      for: 16.0,
      compatibleWith: viewController?.traitCollection
    )
    let dynamicTypeScale = clampDynamicTypeScale(Float(scaledPointSize / 16.0))
    let interfaceStyle =
      viewController?.traitCollection.userInterfaceStyle
      ?? UITraitCollection.current.userInterfaceStyle
    let darkMode = (interfaceStyle == .dark)
    let nativeGlassAvailable = Self.isNativeGlassAvailable()

    return SystemAppearanceResponse(
      materialYouSeedHex: nil,
      materialYouPrimaryHex: nil,
      materialYouSecondaryHex: nil,
      materialYouTertiaryHex: nil,
      dynamicTypeScale: dynamicTypeScale,
      reducedTransparency: reducedTransparency,
      reducedMotion: reducedMotion,
      nativeGlassAvailable: nativeGlassAvailable,
      darkMode: darkMode
    )
  }

  /// Safely reads the current appearance snapshot on the main thread and invokes `completion`.
  public func readAppearance(
    viewControllerProvider: @escaping () -> UIViewController?,
    completion: @escaping (SystemAppearanceResponse) -> Void
  ) {
    runOnMain { [weak self] in
      guard let self = self else { return }
      let snapshot = self.currentAppearance(viewController: viewControllerProvider())
      completion(snapshot)
    }
  }

  /// Subscribes to iOS Reduce Transparency, Reduce Motion, Dynamic Type content size, and
  /// foreground activation notifications, emitting `onAppearanceChanged` whenever settings update.
  public func startObserving(viewControllerProvider: @escaping () -> UIViewController?) {
    stopObserving()

    let observedNotifications: [(Notification.Name, Bool)] = [
      (UIAccessibility.reduceTransparencyStatusDidChangeNotification, false),
      (UIAccessibility.reduceMotionStatusDidChangeNotification, false),
      (UIContentSizeCategory.didChangeNotification, false),
      (UIApplication.didBecomeActiveNotification, true)
    ]

    var tokens: [NSObjectProtocol] = []
    tokens.reserveCapacity(observedNotifications.count)

    for (name, deduplicateOnly) in observedNotifications {
      let token = notificationCenter.addObserver(
        forName: name,
        object: nil,
        queue: .main
      ) { [weak self] _ in
        guard let self = self else { return }
        let snapshot = self.currentAppearance(viewController: viewControllerProvider())
        self.emitAppearanceIfNeeded(snapshot, deduplicateOnly: deduplicateOnly)
      }
      tokens.append(token)
    }

    lock.lock()
    observerTokens = tokens
    lock.unlock()
  }

  /// Unregisters all `NotificationCenter` observers cleanly. Safe to call from any thread.
  public func stopObserving() {
    lock.lock()
    let tokens = observerTokens
    observerTokens.removeAll()
    lastEmittedAppearance = nil
    lock.unlock()

    for token in tokens {
      notificationCenter.removeObserver(token)
    }
  }

  private func emitAppearanceIfNeeded(
    _ snapshot: SystemAppearanceResponse,
    deduplicateOnly: Bool
  ) {
    lock.lock()
    let shouldSkip = deduplicateOnly && lastEmittedAppearance == snapshot
    if !shouldSkip {
      lastEmittedAppearance = snapshot
    }
    let handler = appearanceChangedHandler
    lock.unlock()

    if !shouldSkip {
      handler?(snapshot)
    }
  }

  private func runOnMain(_ work: @escaping () -> Void) {
    if Thread.isMainThread {
      work()
    } else {
      DispatchQueue.main.async(execute: work)
    }
  }
}
