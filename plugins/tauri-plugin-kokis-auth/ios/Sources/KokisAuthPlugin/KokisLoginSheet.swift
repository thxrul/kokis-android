import Foundation
import UIKit
import WebKit

/// Errors raised while presenting or managing the isolated YouTube Music login sheet.
public enum KokisLoginSheetError: LocalizedError, Equatable {
  case invalidStartUrl
  case missingPresenter

  public var errorDescription: String? {
    switch self {
    case .invalidStartUrl:
      return "Login start URL must be an HTTPS music.youtube.com address"
    case .missingPresenter:
      return "No active iOS view controller is available to present the login sheet"
    }
  }
}

/// Finds the top-most presented `UIViewController` on the main thread, falling back to the active
/// foreground `UIWindowScene` key window if the supplied root controller is `nil`.
internal func kokisResolveTopViewController(root: UIViewController?) -> UIViewController? {
  var base = root
  if base == nil {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let activeScene =
      scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first
    let keyWindow =
      activeScene?.windows.first(where: { $0.isKeyWindow }) ?? activeScene?.windows.first
    base = keyWindow?.rootViewController
  }
  var current = base
  while let presented = current?.presentedViewController, !presented.isBeingDismissed {
    current = presented
  }
  return current
}

/// Isolated `UIViewController` hosting a non-persistent `WKWebView` for YouTube Music sign-in.
///
/// Security invariants:
/// - Uses an ephemeral `WKWebsiteDataStore.nonPersistent()` isolated from the main Tauri WebView.
/// - Registers zero native script message handlers and injects zero user scripts.
/// - Enforces `KokisAuthValidation.isAllowedLoginURL(...)` on all navigations and intercepts
///   `target="_blank"` / `window.open` to keep navigation inside the isolated WebView.
/// - Never forwards cookies or tokens in `onLoginReady`.
public final class KokisLoginViewController: UIViewController, WKNavigationDelegate, WKUIDelegate {
  private let startURL: URL
  private let dataStore: WKWebsiteDataStore
  private var webView: WKWebView?
  private var loginReadyNotified: Bool = false

  /// Invoked at most once per session when settled YouTube Music session cookies are detected.
  public var onLoginReady: (() -> Void)?

  /// Invoked when the user cancels or dismisses the modal login sheet.
  public var onDismissedByUser: (() -> Void)?

  public init(startURL: URL, dataStore: WKWebsiteDataStore) {
    self.startURL = startURL
    self.dataStore = dataStore
    super.init(nibName: nil, bundle: nil)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  public override func viewDidLoad() {
    super.viewDidLoad()

    title = "Sign in to YouTube Music"
    view.backgroundColor = .systemBackground
    navigationItem.leftBarButtonItem = UIBarButtonItem(
      barButtonSystemItem: .cancel,
      target: self,
      action: #selector(handleCancelTapped)
    )

    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = dataStore
    // Clean content controller with zero message handlers and zero injected user scripts.
    configuration.userContentController = WKUserContentController()
    configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
    configuration.defaultWebpagePreferences.allowsContentJavaScript = true

    let isolatedWebView = WKWebView(frame: .zero, configuration: configuration)
    isolatedWebView.translatesAutoresizingMaskIntoConstraints = false
    isolatedWebView.navigationDelegate = self
    isolatedWebView.uiDelegate = self
    isolatedWebView.allowsLinkPreview = false
    isolatedWebView.allowsBackForwardNavigationGestures = true

    view.addSubview(isolatedWebView)
    NSLayoutConstraint.activate([
      isolatedWebView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
      isolatedWebView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      isolatedWebView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      isolatedWebView.bottomAnchor.constraint(equalTo: view.bottomAnchor)
    ])

    self.webView = isolatedWebView
    isolatedWebView.load(URLRequest(url: startURL))
  }

  /// Stops navigation and detaches delegates before dismissal.
  public func tearDownWebView() {
    webView?.stopLoading()
    webView?.navigationDelegate = nil
    webView?.uiDelegate = nil
  }

  /// Loads a validated start URL inside the existing login WebView and resets ready tracking.
  public func reloadStartURL(_ url: URL) {
    loginReadyNotified = false
    webView?.load(URLRequest(url: url))
  }

  @objc private func handleCancelTapped() {
    tearDownWebView()
    dismiss(animated: true) { [weak self] in
      self?.onDismissedByUser?()
    }
  }

  // MARK: - WKNavigationDelegate

  public func webView(
    _ webView: WKWebView,
    decidePolicyFor navigationAction: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    guard let targetURL = navigationAction.request.url else {
      decisionHandler(.cancel)
      return
    }

    // Allow internal about:blank / about:srcdoc subframes used by Google sign-in widgets,
    // while enforcing the exact HTTPS allowlist on all network subframes and main-frame loads.
    if let targetFrame = navigationAction.targetFrame, !targetFrame.isMainFrame {
      let scheme = targetURL.scheme?.lowercased()
      if scheme == "about" {
        decisionHandler(.allow)
        return
      }
      if KokisAuthValidation.isAllowedLoginURL(targetURL.absoluteString) != nil {
        decisionHandler(.allow)
      } else {
        decisionHandler(.cancel)
      }
      return
    }

    guard let allowedURL = KokisAuthValidation.isAllowedLoginURL(targetURL.absoluteString) else {
      decisionHandler(.cancel)
      return
    }

    // Intercept target="_blank" links (`targetFrame == nil`) and load allowlisted URLs in-place.
    if navigationAction.targetFrame == nil {
      webView.load(URLRequest(url: allowedURL))
      decisionHandler(.cancel)
      return
    }

    decisionHandler(.allow)
  }

  public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard !loginReadyNotified else {
      return
    }
    guard let currentURL = webView.url,
      currentURL.host?.lowercased() == "music.youtube.com"
    else {
      return
    }
    probeSettledCookies(remainingRetries: 2)
  }

  // MARK: - WKUIDelegate

  public func webView(
    _ webView: WKWebView,
    createWebViewWith configuration: WKWebViewConfiguration,
    for navigationAction: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    if let targetURL = navigationAction.request.url,
      let allowedURL = KokisAuthValidation.isAllowedLoginURL(targetURL.absoluteString)
    {
      webView.load(URLRequest(url: allowedURL))
    }
    return nil
  }

  // MARK: - Settled Cookie Detection

  private func probeSettledCookies(remainingRetries: Int) {
    guard !loginReadyNotified else {
      return
    }
    dataStore.httpCookieStore.getAllCookies { [weak self] cookies in
      guard let self = self, !self.loginReadyNotified else {
        return
      }
      guard self.webView?.url?.host?.lowercased() == "music.youtube.com" else {
        return
      }

      let musicCookies = KokisAuthValidation.extractCookies(
        from: cookies,
        forHost: "music.youtube.com",
        isHttps: true
      )
      let youtubeCookies = KokisAuthValidation.extractCookies(
        from: cookies,
        forHost: "www.youtube.com",
        isHttps: true
      )

      var combined = musicCookies
      var seenNames = Set(musicCookies.map { $0.name })
      for pair in youtubeCookies where !seenNames.contains(pair.name) {
        seenNames.insert(pair.name)
        combined.append(pair)
      }

      if KokisAuthValidation.hasSettledSessionCookies(combined) {
        self.loginReadyNotified = true
        self.onLoginReady?()
        return
      }

      if remainingRetries > 0 {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in
          self?.probeSettledCookies(remainingRetries: remainingRetries - 1)
        }
      }
    }
  }
}

/// Coordinates presentation, cookie extraction, and non-persistent data store cleanup for the
/// isolated iOS YouTube Music login sheet. All UIKit and WebKit interactions run on the main queue.
public final class KokisLoginSheetManager: NSObject, UIAdaptivePresentationControllerDelegate {
  private var activeDataStore: WKWebsiteDataStore?
  private weak var presentedNavController: UINavigationController?
  private weak var loginViewController: KokisLoginViewController?

  /// Invoked when settled YouTube Music session cookies are observed on `music.youtube.com`.
  public var onLoginReady: (() -> Void)?

  /// Presents (or reloads) the modal isolated `WKWebView` login sheet on the main thread.
  public func present(
    url: URL,
    presenterProvider: @escaping () -> UIViewController?,
    completion: @escaping (Result<Void, Error>) -> Void
  ) {
    guard KokisAuthValidation.isAllowedLoginStartURL(url.absoluteString) != nil else {
      completion(.failure(KokisLoginSheetError.invalidStartUrl))
      return
    }

    DispatchQueue.main.async { [weak self] in
      guard let self = self else {
        completion(.failure(KokisLoginSheetError.missingPresenter))
        return
      }

      if let existingVC = self.loginViewController,
        let existingNav = self.presentedNavController,
        existingNav.presentingViewController != nil,
        !existingNav.isBeingDismissed
      {
        existingVC.reloadStartURL(url)
        completion(.success(()))
        return
      }

      guard let presenter = kokisResolveTopViewController(root: presenterProvider()) else {
        completion(.failure(KokisLoginSheetError.missingPresenter))
        return
      }

      let dataStore = WKWebsiteDataStore.nonPersistent()
      self.activeDataStore = dataStore

      let loginVC = KokisLoginViewController(startURL: url, dataStore: dataStore)
      loginVC.onLoginReady = { [weak self] in
        self?.onLoginReady?()
      }
      loginVC.onDismissedByUser = { [weak self] in
        self?.presentedNavController = nil
        self?.loginViewController = nil
      }

      let navController = UINavigationController(rootViewController: loginVC)
      navController.modalPresentationStyle = .pageSheet
      navController.presentationController?.delegate = self

      self.loginViewController = loginVC
      self.presentedNavController = navController

      presenter.present(navController, animated: true) {
        completion(.success(()))
      }
    }
  }

  /// Extracts `music.youtube.com` and `www.youtube.com` cookies from the isolated login data store.
  /// Never logs cookie names or values.
  public func extractCookies(completion: @escaping (ExtractedCookiesResponse) -> Void) {
    DispatchQueue.main.async { [weak self] in
      guard let dataStore = self?.activeDataStore else {
        completion(ExtractedCookiesResponse(musicCookies: [], youtubeCookies: []))
        return
      }
      dataStore.httpCookieStore.getAllCookies { cookies in
        let now = Date()
        let musicCookies = KokisAuthValidation.extractCookies(
          from: cookies,
          forHost: "music.youtube.com",
          isHttps: true,
          now: now
        )
        let youtubeCookies = KokisAuthValidation.extractCookies(
          from: cookies,
          forHost: "www.youtube.com",
          isHttps: true,
          now: now
        )
        completion(
          ExtractedCookiesResponse(
            musicCookies: musicCookies,
            youtubeCookies: youtubeCookies
          )
        )
      }
    }
  }

  /// Dismisses the login modal sheet and optionally wipes all records from the isolated data store.
  public func close(clearCookies: Bool, completion: @escaping () -> Void) {
    DispatchQueue.main.async { [weak self] in
      guard let self = self else {
        completion()
        return
      }

      let finishCleanup: () -> Void = { [weak self] in
        guard let self = self else {
          completion()
          return
        }
        self.loginViewController = nil
        self.presentedNavController = nil
        if clearCookies {
          self.wipeActiveDataStore(completion: completion)
        } else {
          completion()
        }
      }

      self.loginViewController?.tearDownWebView()

      if let nav = self.presentedNavController, nav.presentingViewController != nil {
        nav.dismiss(animated: true, completion: finishCleanup)
      } else {
        finishCleanup()
      }
    }
  }

  /// Dismisses any open login sheet and wipes all data from the isolated login data store.
  public func clearAllData(completion: @escaping () -> Void) {
    close(clearCookies: true, completion: completion)
  }

  private func wipeActiveDataStore(completion: @escaping () -> Void) {
    guard let dataStore = activeDataStore else {
      completion()
      return
    }
    activeDataStore = nil
    let allTypes = WKWebsiteDataStore.allWebsiteDataTypes()
    dataStore.removeData(ofTypes: allTypes, modifiedSince: .distantPast) {
      completion()
    }
  }

  // MARK: - UIAdaptivePresentationControllerDelegate

  public func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
    loginViewController?.tearDownWebView()
    loginViewController = nil
    presentedNavController = nil
  }
}
