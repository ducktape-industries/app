import Foundation
import Security

/// What a push wakes this device with (`crates/wake`): Keychain items by name, the records the app's registrar writes
/// and each network's shown mark the `Wake` notification extension moves, and what opens a message said sealed, which
/// the app lends for each conversation it keeps, shared through the keychain group `WakeAccessGroup` names, readable
/// after the first unlock so a locked phone's extension opens them.
enum WakeStore {
  private static let service = "industries.ducktape.mobile.wake"

  private static func item(_ name: String?) -> [String: Any] {
    var item: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
    ]
    if let name { item[kSecAttrAccount as String] = name }
    #if os(macOS)
      item[kSecUseDataProtectionKeychain as String] = true
    #endif
    if let group = Bundle.main.object(forInfoDictionaryKey: "WakeAccessGroup") as? String {
      item[kSecAttrAccessGroup as String] = group
    }
    return item
  }

  static func read(_ name: String) throws -> Data? {
    var query = item(name)
    query[kSecReturnData as String] = true
    var found: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &found)
    if status == errSecItemNotFound { return nil }
    guard status == errSecSuccess, let bytes = found as? Data else { throw WakeStoreError(status, "read this device's \(name)") }
    return bytes
  }

  static func keep(_ name: String, _ value: Data) throws {
    let updated = SecItemUpdate(item(name) as CFDictionary, [kSecValueData as String: value] as CFDictionary)
    if updated == errSecSuccess { return }
    guard updated == errSecItemNotFound else { throw WakeStoreError(updated, "keep this device's \(name)") }
    var added = item(name)
    added[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    added[kSecValueData as String] = value
    let status = SecItemAdd(added as CFDictionary, nil)
    guard status == errSecSuccess else { throw WakeStoreError(status, "keep this device's \(name)") }
  }

  static func clear() throws {
    let status = SecItemDelete(item(nil) as CFDictionary)
    guard status == errSecSuccess || status == errSecItemNotFound else { throw WakeStoreError(status, "clear this device's wakes") }
  }
}

struct WakeStoreError: LocalizedError {
  let sentence: String
  var errorDescription: String? { sentence }

  init(_ status: OSStatus, _ doing: String) {
    let reason = SecCopyErrorMessageString(status, nil) as String? ?? "OSStatus \(status)"
    sentence = "Could not \(doing): \(reason)"
  }
}

@_cdecl("ducktape_wake_item_get")
public func ducktapeWakeItemGet(
  _ name: UnsafePointer<CChar>, _ value: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>,
  _ length: UnsafeMutablePointer<Int>
) -> UnsafeMutablePointer<CChar>? {
  do {
    value.pointee = nil
    length.pointee = 0
    guard let kept = try WakeStore.read(String(cString: name)) else { return nil }
    guard let raw = malloc(max(kept.count, 1)) else { return strdup("Could not copy this device's wakes out.") }
    let copy = raw.assumingMemoryBound(to: UInt8.self)
    kept.copyBytes(to: copy, count: kept.count)
    value.pointee = copy
    length.pointee = kept.count
    return nil
  } catch {
    return strdup(error.localizedDescription)
  }
}

@_cdecl("ducktape_wake_item_set")
public func ducktapeWakeItemSet(
  _ name: UnsafePointer<CChar>, _ value: UnsafePointer<UInt8>, _ length: Int
) -> UnsafeMutablePointer<CChar>? {
  do {
    try WakeStore.keep(String(cString: name), Data(bytes: value, count: length))
    return nil
  } catch {
    return strdup(error.localizedDescription)
  }
}
