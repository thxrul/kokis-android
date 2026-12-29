import Foundation
import Security

/// Errors raised by `KokisKeychainStore`. Never embeds secret material in messages.
public enum KokisKeychainError: LocalizedError, Equatable {
  case invalidKey
  case invalidValue
  case encodingFailed
  case decodingFailed
  case keychainStatus(OSStatus, operation: String)

  public var errorDescription: String? {
    switch self {
    case .invalidKey:
      return "Invalid Keychain secret key"
    case .invalidValue:
      return "Invalid Keychain secret value"
    case .encodingFailed:
      return "Could not encode secret as UTF-8"
    case .decodingFailed:
      return "Could not decode Keychain secret as UTF-8"
    case let .keychainStatus(status, operation):
      return "iOS Keychain \(operation) failed (OSStatus \(status))"
    }
  }
}

/// Device-bound iOS Keychain store (`kSecClassGenericPassword`) with
/// `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` so credentials are never synced to iCloud
/// and remain readable during background audio playback refresh once the device has been unlocked
/// after boot. No plaintext fallback is ever used.
public final class KokisKeychainStore {
  public static let defaultService = "com.thxrul.kokis.mobile.auth"

  private let service: String
  private let lock = NSLock()

  public init(service: String = KokisKeychainStore.defaultService) {
    self.service = service
  }

  private func baseQuery(forKey key: String) -> [CFString: Any] {
    return [
      kSecClass: kSecClassGenericPassword,
      kSecAttrService: service,
      kSecAttrAccount: key
    ]
  }

  /// Reads a UTF-8 secret from the iOS Keychain, returning `nil` when not present.
  public func read(key: String) throws -> String? {
    guard KokisAuthValidation.isValidSecretKey(key) else {
      throw KokisKeychainError.invalidKey
    }

    lock.lock()
    defer { lock.unlock() }

    var query = baseQuery(forKey: key)
    query[kSecReturnData] = true
    query[kSecMatchLimit] = kSecMatchLimitOne

    var result: AnyObject?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    if status == errSecItemNotFound {
      return nil
    }
    guard status == errSecSuccess else {
      throw KokisKeychainError.keychainStatus(status, operation: "read")
    }
    guard let data = result as? Data,
      let decoded = String(data: data, encoding: .utf8)
    else {
      throw KokisKeychainError.decodingFailed
    }
    return decoded
  }

  /// Atomically updates an existing Keychain item or inserts a new one bound to this device.
  public func write(key: String, value: String) throws {
    guard KokisAuthValidation.isValidSecretKey(key) else {
      throw KokisKeychainError.invalidKey
    }
    guard KokisAuthValidation.isValidSecretValue(value) else {
      throw KokisKeychainError.invalidValue
    }
    guard let encoded = value.data(using: .utf8) else {
      throw KokisKeychainError.encodingFailed
    }

    lock.lock()
    defer { lock.unlock() }

    let query = baseQuery(forKey: key)
    let updateAttributes: [CFString: Any] = [
      kSecValueData: encoded,
      kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    ]
    let updateStatus = SecItemUpdate(query as CFDictionary, updateAttributes as CFDictionary)
    if updateStatus == errSecSuccess {
      return
    }
    if updateStatus != errSecItemNotFound {
      throw KokisKeychainError.keychainStatus(updateStatus, operation: "update")
    }

    var addQuery = query
    addQuery[kSecValueData] = encoded
    addQuery[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    let addStatus = SecItemAdd(addQuery as CFDictionary, nil)
    guard addStatus == errSecSuccess else {
      throw KokisKeychainError.keychainStatus(addStatus, operation: "add")
    }
  }

  /// Deletes a secret from the iOS Keychain, treating `errSecItemNotFound` as success.
  public func delete(key: String) throws {
    guard KokisAuthValidation.isValidSecretKey(key) else {
      throw KokisKeychainError.invalidKey
    }

    lock.lock()
    defer { lock.unlock() }

    let status = SecItemDelete(baseQuery(forKey: key) as CFDictionary)
    if status == errSecSuccess || status == errSecItemNotFound {
      return
    }
    throw KokisKeychainError.keychainStatus(status, operation: "delete")
  }
}
