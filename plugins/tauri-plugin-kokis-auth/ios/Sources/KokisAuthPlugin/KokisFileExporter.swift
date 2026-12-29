import Foundation
import Tauri
import UIKit
import UniformTypeIdentifiers

/// Errors raised while exporting an audio file to the iOS Files app sandbox.
public enum KokisFileExportError: LocalizedError, Equatable {
  case invalidSourcePath
  case sourceNotRegularFile
  case invalidSuggestedName
  case documentsDirectoryUnavailable
  case copyFailed(String)

  public var errorDescription: String? {
    switch self {
    case .invalidSourcePath:
      return "Invalid source file path for export"
    case .sourceNotRegularFile:
      return "Export source file does not exist or is not a regular file"
    case .invalidSuggestedName:
      return "Invalid export filename"
    case .documentsDirectoryUnavailable:
      return "App Documents directory is unavailable for export"
    case let .copyFailed(reason):
      return "Could not export file: \(reason)"
    }
  }
}

/// Exports downloaded audio files atomically into `Documents/Kokis Mobile/<unique_name>`
/// (exposed in the iOS **Files** app when `UIFileSharingEnabled` and
/// `LSSupportsOpeningDocumentsInPlace` are configured) and optionally presents the native iOS
/// `UIDocumentPickerViewController` export sheet when a top-most view controller is available.
public final class KokisFileExporter {
  public static let exportFolderName = "Kokis Mobile"

  private let fileManager: FileManager
  private let documentsDirectoryProvider: () -> URL?
  private let presentDocumentPicker: Bool

  public init(
    fileManager: FileManager = .default,
    documentsDirectoryProvider: @escaping () -> URL? = {
      FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first
    },
    presentDocumentPicker: Bool = true
  ) {
    self.fileManager = fileManager
    self.documentsDirectoryProvider = documentsDirectoryProvider
    self.presentDocumentPicker = presentDocumentPicker
  }

  /// Validates `sourcePath` and `suggestedName`, copies the file atomically into
  /// `Documents/Kokis Mobile/<unique_name>`, optionally presents `UIDocumentPickerViewController`,
  /// and returns `ExportFileResponse(exported: true, displayPath: "Files/Kokis Mobile/<unique_name>")`.
  public func exportFile(
    sourcePath: String,
    suggestedName: String,
    mimeType: String,
    presenterProvider: (() -> UIViewController?)? = nil
  ) throws -> ExportFileResponse {
    guard let sourceURL = KokisAuthValidation.validateLocalSourceFilePath(sourcePath) else {
      throw KokisFileExportError.invalidSourcePath
    }

    let resolvedSource = sourceURL.resolvingSymlinksInPath()
    let resourceValues = try? resolvedSource.resourceValues(forKeys: [.isRegularFileKey])
    guard fileManager.fileExists(atPath: resolvedSource.path),
      resourceValues?.isRegularFile == true
    else {
      throw KokisFileExportError.sourceNotRegularFile
    }

    guard let cleanName = KokisAuthValidation.sanitizeExportFilename(suggestedName) else {
      throw KokisFileExportError.invalidSuggestedName
    }

    guard let documentsDir = documentsDirectoryProvider() else {
      throw KokisFileExportError.documentsDirectoryUnavailable
    }

    let exportDir = documentsDir.appendingPathComponent(
      KokisFileExporter.exportFolderName,
      isDirectory: true
    )
    do {
      try fileManager.createDirectory(at: exportDir, withIntermediateDirectories: true)
    } catch {
      throw KokisFileExportError.copyFailed(error.localizedDescription)
    }

    let destinationName = resolveUniqueFilename(in: exportDir, preferredName: cleanName)
    let destinationURL = exportDir.appendingPathComponent(destinationName, isDirectory: false)
    let tempURL = exportDir.appendingPathComponent(
      ".kokis-export-\(UUID().uuidString).tmp",
      isDirectory: false
    )

    do {
      if fileManager.fileExists(atPath: tempURL.path) {
        try? fileManager.removeItem(at: tempURL)
      }
      try fileManager.copyItem(at: resolvedSource, to: tempURL)
      try fileManager.moveItem(at: tempURL, to: destinationURL)
    } catch {
      try? fileManager.removeItem(at: tempURL)
      throw KokisFileExportError.copyFailed(error.localizedDescription)
    }

    // Best-effort UTType hint validation keeps UniformTypeIdentifiers actively referenced.
    _ = UTType(mimeType: mimeType)

    if presentDocumentPicker, let presenterProvider = presenterProvider {
      presentExportPickerIfPossible(exportedURL: destinationURL, presenterProvider: presenterProvider)
    }

    let displayPath = "Files/\(KokisFileExporter.exportFolderName)/\(destinationName)"
    return ExportFileResponse(exported: true, displayPath: displayPath)
  }

  /// Generates a collision-safe filename inside `directory` bounded to `maxExportFilenameBytes`.
  internal func resolveUniqueFilename(in directory: URL, preferredName: String) -> String {
    let initialURL = directory.appendingPathComponent(preferredName, isDirectory: false)
    if !fileManager.fileExists(atPath: initialURL.path) {
      return preferredName
    }

    let nsName = preferredName as NSString
    let ext = nsName.pathExtension
    let stem = ext.isEmpty ? preferredName : nsName.deletingPathExtension
    let dotExt = ext.isEmpty ? "" : ".\(ext)"

    for index in 1...9_999 {
      let suffix = " (\(index))\(dotExt)"
      let candidate = boundedFilename(stem: stem, suffix: suffix)
      let candidateURL = directory.appendingPathComponent(candidate, isDirectory: false)
      if !fileManager.fileExists(atPath: candidateURL.path) {
        return candidate
      }
    }

    let uuidSuffix = "-\(UUID().uuidString.prefix(8))\(dotExt)"
    return boundedFilename(stem: stem, suffix: uuidSuffix)
  }

  private func boundedFilename(stem: String, suffix: String) -> String {
    let suffixBytes = suffix.utf8.count
    let maxStemBytes = max(1, maxExportFilenameBytes - suffixBytes)
    if stem.utf8.count <= maxStemBytes {
      return stem + suffix
    }
    var truncated = ""
    var byteCount = 0
    for character in stem {
      let charBytes = String(character).utf8.count
      if byteCount + charBytes > maxStemBytes {
        break
      }
      truncated.append(character)
      byteCount += charBytes
    }
    if truncated.isEmpty {
      truncated = "export"
    }
    return truncated + suffix
  }

  private func presentExportPickerIfPossible(
    exportedURL: URL,
    presenterProvider: @escaping () -> UIViewController?
  ) {
    DispatchQueue.main.async {
      guard let topVC = kokisResolveTopViewController(root: presenterProvider()),
        topVC.presentedViewController == nil,
        !topVC.isBeingDismissed
      else {
        return
      }
      let picker = UIDocumentPickerViewController(forExporting: [exportedURL], asCopy: true)
      picker.shouldShowFileExtensions = true
      UIUtils.centerPopover(rootViewController: topVC, popoverController: picker)
      topVC.present(picker, animated: true, completion: nil)
    }
  }
}
