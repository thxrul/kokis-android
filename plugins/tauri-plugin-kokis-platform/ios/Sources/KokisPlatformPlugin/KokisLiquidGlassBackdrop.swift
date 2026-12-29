import Foundation
import ObjectiveC.runtime
import UIKit
import WebKit

/// Manages an optional native Liquid Glass (`UIGlassEffect` on iOS 26+, `UIBlurEffect` fallback
/// on iOS 15-18) `UIVisualEffectView` underlay pinned behind the Tauri `WKWebView` above the
/// bottom safe area.
public final class KokisLiquidGlassBackdrop {
  private static let cornerRadius: CGFloat = 28.0
  private static let horizontalInset: CGFloat = 12.0
  private static let bottomSafeAreaMargin: CGFloat = 8.0
  private static let minCapsuleHeight: CGFloat = 44.0
  private static let defaultCapsuleHeight: CGFloat = 64.0

  private var backdropView: UIVisualEffectView?
  private var backdropConstraints: [NSLayoutConstraint] = []
  private var heightConstraint: NSLayoutConstraint?
  private var hasSavedOriginalColors: Bool = false
  private var originalWebViewBackgroundColor: UIColor?
  private var originalScrollViewBackgroundColor: UIColor?
  private var preferredUserInterfaceStyle: UIUserInterfaceStyle = .unspecified
  private var lastRequest: (enabled: Bool, style: String, bottomInsetPx: Double)?

  public init() {}

  /// Runtime availability check for iOS 26+ `UIGlassEffect`.
  public static var isNativeGlassAvailable: Bool {
    return NSClassFromString("UIGlassEffect") != nil
  }

  /// Constructs a runtime `UIGlassEffect` when available (iOS 26+) or falls back cleanly to
  /// `UIBlurEffect` (`.systemThinMaterial` for `"clear"`, `.systemUltraThinMaterial` for `"regular"`)
  /// on iOS 15-18 without compile-time SDK coupling.
  internal static func createVisualEffect(style: String) -> (effect: UIVisualEffect, usedNativeGlass: Bool) {
    if let glassEffect = createRuntimeGlassEffect(style: style) {
      return (glassEffect, true)
    }
    let blurStyle: UIBlurEffect.Style =
      (style == "clear") ? .systemThinMaterial : .systemUltraThinMaterial
    return (UIBlurEffect(style: blurStyle), false)
  }

  /// Instantiates `UIGlassEffect` dynamically via Objective-C runtime dispatch so this module
  /// compiles cleanly against both Xcode 16 (iOS 18 SDK) and Xcode 26 (iOS 26 SDK).
  private static func createRuntimeGlassEffect(style: String) -> UIVisualEffect? {
    guard let glassClass: AnyClass = NSClassFromString("UIGlassEffect"),
      let metaClass: AnyClass = object_getClass(glassClass)
    else {
      return nil
    }
    let classObject: AnyObject = glassClass

    // Prefer `+[UIGlassEffect effectWithStyle:]` (0 = regular, 1 = clear).
    // Does not start with alloc/new/copy/mutableCopy, so return value is +0 autoreleased.
    let effectWithStyleSel = NSSelectorFromString("effectWithStyle:")
    if class_respondsToSelector(metaClass, effectWithStyleSel),
      let imp = class_getMethodImplementation(metaClass, effectWithStyleSel)
    {
      typealias EffectWithStyleFn =
        @convention(c) (AnyObject, Selector, Int) -> Unmanaged<AnyObject>?
      let fn = unsafeBitCast(imp, to: EffectWithStyleFn.self)
      let rawStyle = (style == "clear") ? 1 : 0
      if let visualEffect = fn(classObject, effectWithStyleSel, rawStyle)?
        .takeUnretainedValue() as? UIVisualEffect
      {
        return visualEffect
      }
    }

    // Fallback to `+[UIGlassEffect new]` (+1 retained return value).
    let newSel = NSSelectorFromString("new")
    if class_respondsToSelector(metaClass, newSel),
      let imp = class_getMethodImplementation(metaClass, newSel)
    {
      typealias NewFn = @convention(c) (AnyObject, Selector) -> Unmanaged<AnyObject>?
      let fn = unsafeBitCast(imp, to: NewFn.self)
      if let visualEffect = fn(classObject, newSel)?.takeRetainedValue() as? UIVisualEffect {
        return visualEffect
      }
    }

    return nil
  }

  /// Aligns only the native backdrop's light/dark tint with the app theme without mutating the
  /// host view controller's system `traitCollection`. Must be called on the main thread.
  public func setPreferredColorScheme(darkIcons: Bool) {
    let style: UIUserInterfaceStyle = darkIcons ? .light : .dark
    preferredUserInterfaceStyle = style
    backdropView?.overrideUserInterfaceStyle = style
  }

  /// Enables, updates, or tears down the native Liquid Glass underlay behind `webView`.
  /// Must be called on the main thread.
  public func configure(
    webView: WKWebView?,
    enabled: Bool,
    style: String,
    bottomInsetPx: Double
  ) -> LiquidGlassResponse {
    let nativeGlassAvailable = Self.isNativeGlassAvailable
    lastRequest = (enabled: enabled, style: style, bottomInsetPx: bottomInsetPx)

    if !enabled || style == "off" || UIAccessibility.isReduceTransparencyEnabled {
      teardown(webView: webView)
      return LiquidGlassResponse(applied: false, nativeGlassAvailable: nativeGlassAvailable)
    }

    guard let webView = webView, let container = webView.superview else {
      return LiquidGlassResponse(applied: false, nativeGlassAvailable: nativeGlassAvailable)
    }

    if !hasSavedOriginalColors {
      originalWebViewBackgroundColor = webView.backgroundColor
      originalScrollViewBackgroundColor = webView.scrollView.backgroundColor
      hasSavedOriginalColors = true
    }

    webView.isOpaque = false
    webView.backgroundColor = .clear
    webView.scrollView.backgroundColor = .clear

    let (visualEffect, usedNativeGlass) = Self.createVisualEffect(style: style)
    let targetHeight = resolvedCapsuleHeight(bottomInsetPx: bottomInsetPx)
    let screenScale = max(1.0, webView.window?.screen.scale ?? 2.0)

    let effectView: UIVisualEffectView
    if let existing = backdropView {
      effectView = existing
      effectView.effect = visualEffect
    } else {
      effectView = UIVisualEffectView(effect: visualEffect)
      effectView.translatesAutoresizingMaskIntoConstraints = false
      effectView.isUserInteractionEnabled = false
      effectView.clipsToBounds = true
      effectView.layer.cornerRadius = Self.cornerRadius
      effectView.layer.cornerCurve = .continuous
      backdropView = effectView
    }

    effectView.overrideUserInterfaceStyle = preferredUserInterfaceStyle
    if usedNativeGlass {
      effectView.layer.borderWidth = 0.0
      effectView.layer.borderColor = nil
    } else {
      effectView.layer.borderWidth = 1.0 / screenScale
      effectView.layer.borderColor = UIColor.white.withAlphaComponent(0.16).cgColor
    }

    if effectView.superview !== container {
      NSLayoutConstraint.deactivate(backdropConstraints)
      backdropConstraints.removeAll()
      effectView.removeFromSuperview()
      container.insertSubview(effectView, belowSubview: webView)

      let height = effectView.heightAnchor.constraint(equalToConstant: targetHeight)
      let constraints = [
        effectView.leadingAnchor.constraint(
          equalTo: container.safeAreaLayoutGuide.leadingAnchor,
          constant: Self.horizontalInset
        ),
        effectView.trailingAnchor.constraint(
          equalTo: container.safeAreaLayoutGuide.trailingAnchor,
          constant: -Self.horizontalInset
        ),
        effectView.bottomAnchor.constraint(
          equalTo: container.safeAreaLayoutGuide.bottomAnchor,
          constant: -Self.bottomSafeAreaMargin
        ),
        height
      ]
      NSLayoutConstraint.activate(constraints)
      backdropConstraints = constraints
      heightConstraint = height
    } else {
      container.insertSubview(effectView, belowSubview: webView)
      heightConstraint?.constant = targetHeight
    }

    return LiquidGlassResponse(applied: true, nativeGlassAvailable: nativeGlassAvailable)
  }

  /// Synchronizes the native backdrop when the user toggles iOS Reduce Transparency at runtime.
  /// Must be called on the main thread.
  public func handleReduceTransparencyChanged(webView: WKWebView?) {
    if UIAccessibility.isReduceTransparencyEnabled {
      teardown(webView: webView)
      return
    }
    if let request = lastRequest, request.enabled, request.style != "off" {
      _ = configure(
        webView: webView,
        enabled: request.enabled,
        style: request.style,
        bottomInsetPx: request.bottomInsetPx
      )
    }
  }

  /// Removes any active underlay `UIVisualEffectView` and restores `webView.isOpaque = true`.
  /// Must be called on the main thread.
  public func teardown(webView: WKWebView?) {
    NSLayoutConstraint.deactivate(backdropConstraints)
    backdropConstraints.removeAll()
    heightConstraint = nil
    backdropView?.removeFromSuperview()
    backdropView = nil

    guard let webView = webView else {
      return
    }
    webView.isOpaque = true
    if hasSavedOriginalColors {
      webView.backgroundColor = originalWebViewBackgroundColor ?? .systemBackground
      webView.scrollView.backgroundColor = originalScrollViewBackgroundColor ?? .systemBackground
    }
  }

  private func resolvedCapsuleHeight(bottomInsetPx: Double) -> CGFloat {
    guard bottomInsetPx.isFinite, bottomInsetPx > 0.0 else {
      return Self.defaultCapsuleHeight
    }
    let clamped = min(maxLiquidGlassBottomInsetPx, max(Double(Self.minCapsuleHeight), bottomInsetPx))
    return CGFloat(clamped)
  }
}
