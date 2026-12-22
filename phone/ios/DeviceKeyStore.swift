import CryptoKit
import Foundation
import Security

/// This device's Ed25519 keys, one per keyring alias. The Rust core calls these through the C ABI (the two
/// `@_cdecl` functions at the end, `key/ios.rs` in the core); no key ever reaches JS.
///
/// The Secure Enclave holds P-256 keys only, so the key is a software Ed25519 seed. Where this device has a Secure
/// Enclave, the seed is sealed by an Enclave P-256 key (ECIES, bound to its alias) and the sealed bytes are a
/// Keychain item, this device only; the seed is opened into this process's memory only to sign, and zeroed after.
/// With no Secure Enclave (the simulator: see `enclave`) the seed itself is the Keychain item, this device only.
///
/// A key lives as long as the app's container, as Android's does: Keychain items outlive the app, the keyring marks
/// that name a key's network (the app's Documents) do not. `phone/README.md`, Device keys, has the rule `claim` keeps.
enum DeviceKeyStore {
  /// The Enclave key that seals every seed: Android's seal alias.
  private static let sealTag = Data("ducktape:device-key-seal".utf8)
  /// A sealed seed's Keychain service, and a bare seed's (no Secure Enclave).
  private static let sealedService = "industries.ducktape.mobile.device-key.sealed"
  private static let seedService = "industries.ducktape.mobile.device-key.seed"
  private static let secretService = "industries.ducktape.mobile.view-secret"
  private static let ecies = SecKeyAlgorithm.eciesEncryptionCofactorVariableIVX963SHA256AESGCM
  /// One ask at a time: a first ask makes the key, and a second must not make another.
  private static let lock = NSLock()
  private static let containerMark = "industries.ducktape.mobile.device-key.container"
  private static let containerMarkFile = "Library/Application Support/\(containerMark)"
  private static let preferencesFile = "Library/Preferences/industries.ducktape.mobile.plist"
  /// `claim` ran in this process.
  private static var claimed = false

  /// Whether new seeds are sealed by the Secure Enclave: where this device has one. The simulator says it has one (an
  /// emulation on the Mac), which is no hardware this app can vouch for, so there seeds stay bare and say so.
  private static var enclave: Bool {
    #if targetEnvironment(simulator)
      return false
    #else
      return SecureEnclave.isAvailable
    #endif
  }

  /// The 32-byte Ed25519 public key under `alias`, made on first ask.
  static func publicKey(_ alias: String) throws -> Data {
    try lock.withLock {
      try claim()
      if let key = try opened(alias, { try Curve25519.Signing.PrivateKey(rawRepresentation: $0).publicKey }) {
        return key.rawRepresentation
      }
      return try make(alias)
    }
  }

  /// PureEdDSA over `message` (the caller has already applied the namespace). 64 bytes.
  static func sign(_ alias: String, _ message: Data) throws -> Data {
    try lock.withLock {
      try claim()
      guard let signature = try opened(alias, { try Curve25519.Signing.PrivateKey(rawRepresentation: $0).signature(for: message) })
      else { throw KeyError("There is no device key under \(alias).") }
      return signature
    }
  }

  /// Where the key under `alias` is kept, never a byte of it, as `enclave` decides for every key here: `sealed` by an
  /// Enclave key (`level` `secure-enclave`: the seal key the Keychain finds under the Secure Enclave's token), or a
  /// bare seed (`keychain`).
  static func storage(_ alias: String) throws -> [String: Any] {
    try lock.withLock {
      try claim()
      guard try item(service, alias) != nil else { throw KeyError("There is no device key under \(alias).") }
      guard enclave else { return ["sealed": false, "level": "keychain"] }
      guard try sealKey() != nil else { throw KeyError("The Secure Enclave key that seals \(alias) is gone.") }
      return ["sealed": true, "level": "secure-enclave"]
    }
  }

  static func secret(_ name: String) throws -> Data? {
    try lock.withLock {
      try claim()
      let query: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: secretService,
        kSecAttrAccount as String: name,
        kSecReturnData as String: true,
      ]
      var found: CFTypeRef?
      let status = SecItemCopyMatching(query as CFDictionary, &found)
      if status == errSecItemNotFound { return nil }
      guard status == errSecSuccess, let bytes = found as? Data else { throw KeyError(status, "read this secret") }
      return bytes
    }
  }

  static func keepSecret(_ name: String, _ value: Data?) throws {
    try lock.withLock {
      try claim()
      let item: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: secretService,
        kSecAttrAccount as String: name,
      ]
      guard let value else {
        let status = SecItemDelete(item as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw KeyError(status, "remove this secret") }
        return
      }
      let updated = SecItemUpdate(item as CFDictionary, [kSecValueData as String: value] as CFDictionary)
      if updated == errSecSuccess { return }
      guard updated == errSecItemNotFound else { throw KeyError(updated, "keep this secret") }
      var added = item
      added[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
      added[kSecValueData as String] = value
      let status = SecItemAdd(added as CFDictionary, nil)
      guard status == errSecSuccess else { throw KeyError(status, "keep this secret") }
    }
  }

  /// The Keychain service of this device's keys: sealed ones where there is an Enclave, bare seeds where not.
  private static var service: String { enclave ? sealedService : seedService }

  private static func claim() throws {
    if claimed { return }
    if try !containerIsMarked() {
      for name in [sealedService, seedService, secretService] {
        try delete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: name])
      }
      try WakeStore.clear()
      try delete([
        kSecClass as String: kSecClassKey,
        kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
        kSecAttrApplicationTag as String: sealTag,
        kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
      ])
      try markContainer()
    }
    claimed = true
  }

  private static func containerIsMarked() throws -> Bool {
    if try bytesInContainer(containerMarkFile) != nil { return true }
    guard try earlierBuildMarkedPreferences() else { return false }
    try? markContainer()
    return true
  }

  private static func earlierBuildMarkedPreferences() throws -> Bool {
    if UserDefaults.standard.bool(forKey: containerMark) { return true }
    guard let bytes = try bytesInContainer(preferencesFile) else { return false }
    guard let preferences = try PropertyListSerialization.propertyList(from: bytes, format: nil) as? [String: Any]
    else { throw KeyError("This app's preferences do not read as preferences.") }
    return preferences[containerMark] as? Bool ?? false
  }

  private static func markContainer() throws {
    let file = inContainer(containerMarkFile)
    try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try Data().write(to: file)
  }

  private static func bytesInContainer(_ path: String) throws -> Data? {
    do {
      return try Data(contentsOf: inContainer(path))
    } catch CocoaError.fileReadNoSuchFile {
      return nil
    }
  }

  private static func inContainer(_ path: String) -> URL {
    URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(path)
  }

  private static func delete(_ query: [String: Any]) throws {
    let status = SecItemDelete(query as CFDictionary)
    guard status == errSecSuccess || status == errSecItemNotFound else { throw KeyError(status, "clear an earlier install's keys") }
  }

  /// `use` of the seed under `alias`, the seed zeroed after; nil when there is none yet.
  private static func opened<T>(_ alias: String, _ use: ([UInt8]) throws -> T) throws -> T? {
    guard let kept = try item(service, alias) else { return nil }
    var seed = try enclave ? unseal(alias, kept) : [UInt8](kept)
    defer { wipe(&seed) }
    return try use(seed)
  }

  private static func make(_ alias: String) throws -> Data {
    var seed = try keepNewSeed(alias)
    defer { wipe(&seed) }
    return try Curve25519.Signing.PrivateKey(rawRepresentation: seed).publicKey.rawRepresentation
  }

  static func seed(_ alias: String, into out: UnsafeMutablePointer<UInt8>) throws {
    try lock.withLock {
      try claim()
      let write = { (seed: [UInt8]) throws in
        guard seed.count == 32 else { throw KeyError("The seed under \(alias) is not 32 bytes.") }
        seed.withUnsafeBufferPointer { out.update(from: $0.baseAddress!, count: 32) }
      }
      if try opened(alias, write) != nil { return }
      var seed = try keepNewSeed(alias)
      defer { wipe(&seed) }
      try write(seed)
    }
  }

  static func exists(_ alias: String) throws -> Bool {
    try lock.withLock {
      try claim()
      return try item(service, alias) != nil
    }
  }

  private static func keepNewSeed(_ alias: String) throws -> [UInt8] {
    var seed = [UInt8](repeating: 0, count: 32)
    let status = SecRandomCopyBytes(kSecRandomDefault, seed.count, &seed)
    guard status == errSecSuccess else {
      wipe(&seed)
      throw KeyError(status, "make this device's key")
    }
    do {
      if enclave {
        try keep(service, alias, try seal(alias, seed))
      } else {
        var bare = Data(seed)
        defer { bare.resetBytes(in: 0..<bare.count) }
        try keep(service, alias, bare)
      }
    } catch {
      wipe(&seed)
      throw error
    }
    return seed
  }

  /// The alias, a zero byte and the seed, sealed to the Enclave key: a sealed seed opens only under its own alias.
  private static func seal(_ alias: String, _ seed: [UInt8]) throws -> Data {
    let key = try sealKey() ?? makeSealKey()
    guard let publicHalf = SecKeyCopyPublicKey(key) else { throw KeyError("The Secure Enclave key has no public half.") }
    var plain = Array(alias.utf8) + [0] + seed
    defer { wipe(&plain) }
    var error: Unmanaged<CFError>?
    guard let sealed = SecKeyCreateEncryptedData(publicHalf, ecies, Data(plain) as CFData, &error)
    else { throw KeyError(error, "seal this device's key") }
    return sealed as Data
  }

  private static func unseal(_ alias: String, _ sealed: Data) throws -> [UInt8] {
    guard let key = try sealKey() else { throw KeyError("The Secure Enclave key that seals \(alias) is gone.") }
    var error: Unmanaged<CFError>?
    guard let opened = SecKeyCreateDecryptedData(key, ecies, sealed as CFData, &error)
    else { throw KeyError(error, "open this device's key") }
    var plain = [UInt8](opened as Data)
    defer { wipe(&plain) }
    let bound = Array(alias.utf8) + [0]
    guard plain.count == bound.count + 32, plain.starts(with: bound)
    else { throw KeyError("The sealed key under \(alias) is not that alias's.") }
    return Array(plain[bound.count...])
  }

  /// The Enclave key that seals the seeds, or nil before the first is made.
  private static func sealKey() throws -> SecKey? {
    let query: [String: Any] = [
      kSecClass as String: kSecClassKey,
      kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
      kSecAttrApplicationTag as String: sealTag,
      kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
      kSecReturnRef as String: true,
    ]
    var found: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &found)
    if status == errSecItemNotFound { return nil }
    guard status == errSecSuccess, let found, CFGetTypeID(found) == SecKeyGetTypeID()
    else { throw KeyError(status, "find the Secure Enclave key") }
    return (found as! SecKey)
  }

  private static func makeSealKey() throws -> SecKey {
    var error: Unmanaged<CFError>?
    guard let access = SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, .privateKeyUsage, &error)
    else { throw KeyError(error, "make the Secure Enclave key") }
    let attributes: [String: Any] = [
      kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
      kSecAttrKeySizeInBits as String: 256,
      kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
      kSecPrivateKeyAttrs as String: [
        kSecAttrIsPermanent as String: true,
        kSecAttrApplicationTag as String: sealTag,
        kSecAttrAccessControl as String: access,
      ] as [String: Any],
    ]
    guard let key = SecKeyCreateRandomKey(attributes as CFDictionary, &error)
    else { throw KeyError(error, "make the Secure Enclave key") }
    return key
  }

  /// The Keychain item `service`/`alias`'s bytes, or nil when there is none.
  private static func item(_ service: String, _ alias: String) throws -> Data? {
    let query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: alias,
      kSecReturnData as String: true,
    ]
    var found: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &found)
    if status == errSecItemNotFound { return nil }
    guard status == errSecSuccess, let bytes = found as? Data else { throw KeyError(status, "read this device's key") }
    return bytes
  }

  /// A new Keychain item, this device only (never in a backup, never synced): whole or not at all.
  private static func keep(_ service: String, _ alias: String, _ bytes: Data) throws {
    let item: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: alias,
      kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
      kSecValueData as String: bytes,
    ]
    let status = SecItemAdd(item as CFDictionary, nil)
    guard status == errSecSuccess else { throw KeyError(status, "keep this device's key") }
  }
}

private func wipe(_ bytes: inout [UInt8]) {
  bytes.withUnsafeMutableBytes { buffer in
    if let base = buffer.baseAddress { _ = memset_s(base, buffer.count, 0, buffer.count) }
  }
}

/// What went wrong in the key store, as a sentence (what JS and the core show).
struct KeyError: LocalizedError {
  let sentence: String
  var errorDescription: String? { sentence }

  init(_ sentence: String) {
    self.sentence = sentence
  }

  init(_ status: OSStatus, _ doing: String) {
    let reason = SecCopyErrorMessageString(status, nil) as String? ?? "OSStatus \(status)"
    sentence = "Could not \(doing): \(reason)"
  }

  init(_ error: Unmanaged<CFError>?, _ doing: String) {
    let reason = error.map { CFErrorCopyDescription($0.takeRetainedValue()) as String } ?? "no reason given"
    sentence = "Could not \(doing): \(reason)"
  }
}

/// Writes the 32-byte public key under `alias` (made on first ask) to `out`. Null when it did; else what went wrong,
/// a C string from `strdup` the caller frees.
@_cdecl("ducktape_device_key_public_key")
public func ducktapeDeviceKeyPublicKey(_ alias: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>) -> UnsafeMutablePointer<CChar>? {
  answered {
    let key = try DeviceKeyStore.publicKey(String(cString: alias))
    guard key.count == 32 else { throw KeyError("The key store answered a \(key.count)-byte public key.") }
    key.copyBytes(to: out, count: 32)
  }
}

/// Writes PureEdDSA over `message` (`length` bytes) with the key under `alias` to `out` (64 bytes). Answers as
/// `ducktape_device_key_public_key` does.
@_cdecl("ducktape_device_key_sign")
public func ducktapeDeviceKeySign(
  _ alias: UnsafePointer<CChar>, _ message: UnsafePointer<UInt8>, _ length: Int, _ out: UnsafeMutablePointer<UInt8>
) -> UnsafeMutablePointer<CChar>? {
  answered {
    let signature = try DeviceKeyStore.sign(String(cString: alias), Data(bytes: message, count: length))
    guard signature.count == 64 else { throw KeyError("The key store answered a \(signature.count)-byte signature.") }
    signature.copyBytes(to: out, count: 64)
  }
}

@_cdecl("ducktape_device_key_seed")
public func ducktapeDeviceKeySeed(_ alias: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>) -> UnsafeMutablePointer<CChar>? {
  answered {
    try DeviceKeyStore.seed(String(cString: alias), into: out)
  }
}

@_cdecl("ducktape_device_key_exists")
public func ducktapeDeviceKeyExists(_ alias: UnsafePointer<CChar>, _ out: UnsafeMutablePointer<UInt8>) -> UnsafeMutablePointer<CChar>? {
  answered {
    out.pointee = try DeviceKeyStore.exists(String(cString: alias)) ? 1 : 0
  }
}

@_cdecl("ducktape_view_secret_get")
public func ducktapeViewSecretGet(
  _ name: UnsafePointer<CChar>, _ value: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ length: UnsafeMutablePointer<Int>
) -> UnsafeMutablePointer<CChar>? {
  answered {
    value.pointee = nil
    length.pointee = 0
    guard let kept = try DeviceKeyStore.secret(String(cString: name)) else { return }
    guard let raw = malloc(max(kept.count, 1)) else { throw KeyError("Could not copy the secret out.") }
    let copy = raw.assumingMemoryBound(to: UInt8.self)
    kept.copyBytes(to: copy, count: kept.count)
    value.pointee = copy
    length.pointee = kept.count
  }
}

@_cdecl("ducktape_view_secret_set")
public func ducktapeViewSecretSet(_ name: UnsafePointer<CChar>, _ value: UnsafePointer<UInt8>?, _ length: Int) -> UnsafeMutablePointer<CChar>? {
  answered {
    try DeviceKeyStore.keepSecret(String(cString: name), value.map { Data(bytes: $0, count: length) })
  }
}

private func answered(_ body: () throws -> Void) -> UnsafeMutablePointer<CChar>? {
  do {
    try body()
    return nil
  } catch {
    return strdup(error.localizedDescription)
  }
}
