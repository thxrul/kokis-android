import Foundation
import UIKit

#if canImport(CarPlay)
import CarPlay

/// Enforces the exact 9-host HTTPS artwork allowlist across HTTP redirects for CarPlay thumbnails.
private final class CarPlayArtworkRedirectGuard: NSObject, URLSessionTaskDelegate {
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
#endif

/// Manages thread-safe sanitized automotive browse sections and live CarPlay `CPTabBarTemplate`
/// / `CPListTemplate` updates, forwarding item selections to `onPlayItem(id, kind)` and pushing
/// `CPNowPlayingTemplate.shared`.
public final class KokisCarPlayManager {
  /// Shared instance bridged between `KokisPlatformPlugin` and UIKit's `KokisCarPlaySceneDelegate`.
  public static let shared = KokisCarPlayManager()

  /// Maximum number of root CarPlay audio tabs populated from synced sections.
  public static let maxCarPlayTabs: Int = 4

  private static let maxArtworkBytes: Int = 4 * 1024 * 1024

  private let lock = NSLock()
  private var sections: [AutomotiveSection] = []
  private var playItemHandler: ((String, String) -> Void)?

  #if canImport(CarPlay)
  private weak var interfaceController: CPInterfaceController?
  private var rootTabBarTemplate: CPTabBarTemplate?
  private let artworkCache: NSCache<NSString, UIImage>
  private let sessionDelegate = CarPlayArtworkRedirectGuard()
  private var activeArtworkTasks: [URLSessionDataTask] = []
  private lazy var artworkSession: URLSession = {
    let config = URLSessionConfiguration.ephemeral
    config.timeoutIntervalForRequest = 10
    config.timeoutIntervalForResource = 15
    config.httpShouldSetCookies = false
    config.urlCache = nil
    return URLSession(configuration: config, delegate: sessionDelegate, delegateQueue: nil)
  }()
  #endif

  /// Thread-safe callback invoked with `(item.id, item.kind)` when the user selects a CarPlay item.
  public var onPlayItem: ((String, String) -> Void)? {
    get {
      lock.lock()
      defer { lock.unlock() }
      return playItemHandler
    }
    set {
      lock.lock()
      playItemHandler = newValue
      lock.unlock()
    }
  }

  public init() {
    #if canImport(CarPlay)
    artworkCache = NSCache<NSString, UIImage>()
    artworkCache.countLimit = 48
    artworkCache.totalCostLimit = 12 * 1024 * 1024
    #endif
  }

  deinit {
    #if canImport(CarPlay)
    cancelArtworkTasks()
    artworkSession.invalidateAndCancel()
    #endif
  }

  /// Registers or clears the callback invoked when a CarPlay item is selected for playback.
  public func setPlayItemHandler(_ handler: ((String, String) -> Void)?) {
    onPlayItem = handler
  }

  /// Returns a thread-safe snapshot of the currently stored sanitized automotive sections.
  public func currentSections() -> [AutomotiveSection] {
    lock.lock()
    defer { lock.unlock() }
    return sections
  }

  /// Sanitizes and replaces the automotive browse library, refreshing any live CarPlay templates.
  @discardableResult
  public func updateSections(_ rawSections: [AutomotiveSection]) -> [AutomotiveSection] {
    let sanitized = KokisPlatformValidation.sanitizeAutomotiveSections(rawSections)
    lock.lock()
    sections = sanitized
    lock.unlock()

    #if canImport(CarPlay)
    DispatchQueue.main.async { [weak self] in
      self?.refreshTemplatesOnMain()
    }
    #endif

    return sanitized
  }

  /// Validates `(id, kind)` and dispatches `onPlayItem`. Returns `true` when dispatched.
  @discardableResult
  public func triggerPlay(id: String, kind: String) -> Bool {
    guard KokisPlatformValidation.isValidAutomotiveId(id),
      KokisPlatformValidation.isValidAutomotiveKind(kind)
    else {
      return false
    }
    lock.lock()
    let handler = playItemHandler
    lock.unlock()

    guard let handler = handler else {
      return false
    }
    handler(id, kind)
    return true
  }

  #if canImport(CarPlay)
  /// Connects an active CarPlay `CPInterfaceController` and presents the root `CPTabBarTemplate`.
  public func connect(interfaceController: CPInterfaceController) {
    runOnMain { [weak self] in
      guard let self = self else { return }
      self.interfaceController = interfaceController
      let templates = self.buildRootTemplatesOnMain(from: self.currentSections())
      let tabBar = CPTabBarTemplate(templates: templates)
      self.rootTabBarTemplate = tabBar
      interfaceController.setRootTemplate(tabBar, animated: true, completion: nil)
    }
  }

  /// Disconnects a CarPlay `CPInterfaceController` and cancels in-flight artwork downloads.
  public func disconnect(interfaceController: CPInterfaceController) {
    runOnMain { [weak self] in
      guard let self = self else { return }
      if self.interfaceController === interfaceController {
        self.interfaceController = nil
        self.rootTabBarTemplate = nil
      }
      self.cancelArtworkTasks()
    }
  }

  private func refreshTemplatesOnMain() {
    guard let controller = interfaceController else {
      return
    }
    let templates = buildRootTemplatesOnMain(from: currentSections())
    if let tabBar = rootTabBarTemplate {
      tabBar.updateTemplates(templates)
    } else {
      let tabBar = CPTabBarTemplate(templates: templates)
      rootTabBarTemplate = tabBar
      controller.setRootTemplate(tabBar, animated: true, completion: nil)
    }
  }

  private func buildRootTemplatesOnMain(from sections: [AutomotiveSection]) -> [CPTemplate] {
    cancelArtworkTasks()

    let maxTabs = min(Self.maxCarPlayTabs, max(1, CPTabBarTemplate.maximumTabCount))
    let boundedSections = Array(sections.prefix(maxTabs))

    if boundedSections.isEmpty {
      let emptyTemplate = CPListTemplate(title: "Kokis Mobile", sections: [])
      emptyTemplate.tabTitle = "Library"
      emptyTemplate.tabImage = UIImage(systemName: "music.note")
      emptyTemplate.emptyViewTitleVariants = ["Kokis Mobile"]
      emptyTemplate.emptyViewSubtitleVariants = ["Open Kokis Mobile on iPhone to load your library."]
      return [emptyTemplate]
    }

    let maxItems = max(1, min(maxAutomotiveItemsPerSection, CPListTemplate.maximumItemCount))
    var templates: [CPTemplate] = []
    templates.reserveCapacity(boundedSections.count)

    for section in boundedSections {
      let listItems: [CPListItem] = section.items.prefix(maxItems).map { item in
        let cachedImage: UIImage?
        if let artworkUrl = isAllowedArtworkURL(item.artworkUrl) {
          cachedImage = artworkCache.object(forKey: artworkUrl.absoluteString as NSString)
        } else {
          cachedImage = nil
        }

        let detailText = item.subtitle.isEmpty ? nil : item.subtitle
        let listItem = CPListItem(text: item.title, detailText: detailText, image: cachedImage)
        let itemId = item.id
        let itemKind = item.kind

        listItem.handler = { [weak self] _, completion in
          guard let self = self else {
            completion()
            return
          }
          _ = self.triggerPlay(id: itemId, kind: itemKind)
          DispatchQueue.main.async { [weak self] in
            if let controller = self?.interfaceController {
              let nowPlaying = CPNowPlayingTemplate.shared
              if controller.topTemplate !== nowPlaying {
                controller.pushTemplate(nowPlaying, animated: true, completion: nil)
              }
            }
            completion()
          }
        }

        if cachedImage == nil, let artworkUrl = isAllowedArtworkURL(item.artworkUrl) {
          loadArtwork(url: artworkUrl, into: listItem)
        }

        return listItem
      }

      let cpSections: [CPListSection] =
        listItems.isEmpty
        ? []
        : [CPListSection(items: listItems, header: nil, sectionIndexTitle: nil)]
      let listTemplate = CPListTemplate(title: section.title, sections: cpSections)
      listTemplate.tabTitle = section.title
      listTemplate.tabImage = UIImage(systemName: Self.tabSymbolName(forSectionId: section.id))
      listTemplate.emptyViewTitleVariants = [section.title]
      listTemplate.emptyViewSubtitleVariants = ["No items available yet."]
      templates.append(listTemplate)
    }

    return templates
  }

  private func loadArtwork(url: URL, into listItem: CPListItem) {
    let cacheKey = url.absoluteString as NSString
    var request = URLRequest(url: url)
    request.cachePolicy = .reloadIgnoringLocalCacheData
    request.httpMethod = "GET"

    let task = artworkSession.dataTask(with: request) { [weak self, weak listItem] data, response, error in
      guard let self = self, error == nil, let data = data else { return }
      guard data.count > 0, data.count <= Self.maxArtworkBytes else { return }
      if let http = response as? HTTPURLResponse, !(200...299).contains(http.statusCode) {
        return
      }
      guard let image = UIImage(data: data) else { return }
      let pixelCost = Int(image.size.width * image.size.height * image.scale * image.scale * 4)
      self.artworkCache.setObject(image, forKey: cacheKey, cost: max(data.count, pixelCost))

      DispatchQueue.main.async {
        listItem?.setImage(image)
      }
    }

    lock.lock()
    activeArtworkTasks.append(task)
    lock.unlock()
    task.resume()
  }

  private func cancelArtworkTasks() {
    lock.lock()
    let tasks = activeArtworkTasks
    activeArtworkTasks.removeAll()
    lock.unlock()

    for task in tasks {
      task.cancel()
    }
  }

  private static func tabSymbolName(forSectionId sectionId: String) -> String {
    switch sectionId {
    case "up_next":
      return "list.bullet"
    case "playlists":
      return "music.note.list"
    case "downloads":
      return "arrow.down.circle"
    default:
      return "music.note"
    }
  }

  private func runOnMain(_ work: @escaping () -> Void) {
    if Thread.isMainThread {
      work()
    } else {
      DispatchQueue.main.async(execute: work)
    }
  }
  #endif
}

#if canImport(CarPlay)
/// CarPlay scene delegate configured under `CPTemplateApplicationSceneSessionRoleApplication`
/// in `Info.plist`. Bridges CarPlay lifecycle events to `KokisCarPlayManager.shared`.
@objc(KokisCarPlaySceneDelegate)
public final class KokisCarPlaySceneDelegate: UIResponder, CPTemplateApplicationSceneDelegate {
  public func templateApplicationScene(
    _ templateApplicationScene: CPTemplateApplicationScene,
    didConnect interfaceController: CPInterfaceController
  ) {
    KokisCarPlayManager.shared.connect(interfaceController: interfaceController)
  }

  public func templateApplicationScene(
    _ templateApplicationScene: CPTemplateApplicationScene,
    didDisconnectInterfaceController interfaceController: CPInterfaceController
  ) {
    KokisCarPlayManager.shared.disconnect(interfaceController: interfaceController)
  }
}
#endif
