// `make -C phone ios-store-test`: the device key store (`DeviceKeyStore.swift`, `WakeStore.swift`) on a Keychain, a
// Secure Enclave, app defaults and a container this file plays, by names that shadow the system's. What the store
// deletes for each answer iOS gives about the container's mark, one process a case, as a launch is.
import CryptoKit
import Foundation
import Security

enum SecureEnclave {
  static let isAvailable = false
}

final class UserDefaults {
  static let standard = UserDefaults()
  private var kept: [String: Bool] = [:]

  func bool(forKey key: String) -> Bool { kept[key] ?? false }
  func set(_ value: Bool, forKey key: String) { kept[key] = value }
}

let container = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent().appendingPathComponent(UUID().uuidString)

func NSHomeDirectory() -> String { container.path }

enum Keychain {
  static var items: [[String: Any]] = []
  private static let names = [kSecClass, kSecAttrService, kSecAttrAccount, kSecAttrApplicationTag].map { $0 as String }

  static func found(_ query: CFDictionary) -> [Int] {
    let query = query as! [String: Any]
    return items.indices.filter { index in
      names.allSatisfy { name in
        guard let asked = query[name] as? NSObject else { return true }
        return asked.isEqual(items[index][name])
      }
    }
  }
}

func SecItemCopyMatching(_ query: CFDictionary, _ result: UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus {
  guard let index = Keychain.found(query).first else { return errSecItemNotFound }
  result?.pointee = Keychain.items[index][kSecValueData as String] as? NSData
  return errSecSuccess
}

func SecItemAdd(_ attributes: CFDictionary, _ result: UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus {
  guard Keychain.found(attributes).isEmpty else { return errSecDuplicateItem }
  Keychain.items.append(attributes as! [String: Any])
  return errSecSuccess
}

func SecItemUpdate(_ query: CFDictionary, _ attributesToUpdate: CFDictionary) -> OSStatus {
  let found = Keychain.found(query)
  for index in found { Keychain.items[index].merge(attributesToUpdate as! [String: Any]) { $1 } }
  return found.isEmpty ? errSecItemNotFound : errSecSuccess
}

func SecItemDelete(_ query: CFDictionary) -> OSStatus {
  let found = Keychain.found(query)
  for index in found.reversed() { Keychain.items.remove(at: index) }
  return found.isEmpty ? errSecItemNotFound : errSecSuccess
}

let alias = "ducktape:device-key:testkit"
let movedAlias = "ducktape:device-key-mldsa65:testkit"
let markName = "industries.ducktape.mobile.device-key.container"
let preferences = container.appendingPathComponent("Library/Preferences/industries.ducktape.mobile.plist")
let keptKey = Curve25519.Signing.PrivateKey()

func expect(_ holds: Bool, _ what: String) {
  if holds { return }
  FileHandle.standardError.write(Data("  not so: \(what)\n".utf8))
  exit(1)
}

func keepAnInstallsItems() {
  for (service, account, value) in [
    ("industries.ducktape.mobile.device-key.seed", alias, keptKey.rawRepresentation),
    ("industries.ducktape.mobile.view-secret", "a view's secret", Data("secret".utf8)),
    ("industries.ducktape.mobile.wake", "records", Data("records".utf8)),
  ] {
    let item: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: account,
      kSecValueData as String: value,
    ]
    _ = SecItemAdd(item as CFDictionary, nil)
  }
}

func keepPreferences(_ values: [String: Any]) throws {
  try FileManager.default.createDirectory(at: preferences.deletingLastPathComponent(), withIntermediateDirectories: true)
  try PropertyListSerialization.data(fromPropertyList: values, format: .binary, options: 0).write(to: preferences)
}

func open(_ file: URL, _ readable: Bool) throws {
  try FileManager.default.setAttributes([.posixPermissions: readable ? 0o600 : 0o000], ofItemAtPath: file.path)
}

func expectRefusedWithNothingDeleted() {
  for (ask, asked) in [
    ("publicKey", { _ = try DeviceKeyStore.publicKey(alias) }),
    ("sign", { _ = try DeviceKeyStore.sign(alias, Data()) }),
    ("exists", { _ = try DeviceKeyStore.exists(alias) }),
    ("secret", { _ = try DeviceKeyStore.secret("a view's secret") }),
  ] as [(String, () throws -> Void)] {
    let refused = (try? asked()) == nil
    expect(Keychain.items.count == 3, "\(ask) deleted nothing")
    expect(refused, "\(ask) is refused")
  }
}

func expectKept() throws {
  let key = try DeviceKeyStore.publicKey(alias)
  expect(key == keptKey.publicKey.rawRepresentation, "the key is the one this install kept")
  expect(Keychain.items.count == 3, "nothing was deleted")
}

func expectCleared() throws {
  expect((try? DeviceKeyStore.publicKey(alias)) == nil, "a classical key that is not there is refused")
  expect(Keychain.items.isEmpty, "an earlier install's items are gone, and asking for its key made none")
  var seed = [UInt8](repeating: 0, count: 32)
  try DeviceKeyStore.seed(movedAlias, into: &seed)
  expect(Keychain.items.count == 1, "the one key a new install makes is the seed it was asked for")
  expect(FileManager.default.fileExists(atPath: markFile.path), "the container is marked")
}

let markFile = container.appendingPathComponent("Library/Application Support/\(markName)")

let cases: [(String, () throws -> Void)] = [
  ("started before the first unlock, then asked after it with defaults still empty", {
    try keepPreferences([markName: true])
    try open(preferences, false)
    expectRefusedWithNothingDeleted()
    try open(preferences, true)
    try expectKept()
    expect(FileManager.default.fileExists(atPath: markFile.path), "the container is marked")
  }),
  ("an earlier build marked this install in its defaults", {
    UserDefaults.standard.set(true, forKey: markName)
    try expectKept()
    expect(FileManager.default.fileExists(atPath: markFile.path), "the container is marked")
  }),
  ("the mark is there and iOS will not open it yet", {
    try FileManager.default.createDirectory(at: markFile.deletingLastPathComponent(), withIntermediateDirectories: true)
    try Data().write(to: markFile)
    try open(markFile, false)
    expectRefusedWithNothingDeleted()
    try open(markFile, true)
    try expectKept()
  }),
  ("preferences that do not read as preferences", {
    try keepPreferences([:])
    try Data("torn".utf8).write(to: preferences)
    expectRefusedWithNothingDeleted()
  }),
  ("a new install", {
    try expectCleared()
  }),
  ("a new install holds no key until it makes one, and an earlier install's is none of its own", {
    expect(!DeviceKeyStore.holdsAKey(), "nothing is held yet")
    var seed = [UInt8](repeating: 0, count: 32)
    try DeviceKeyStore.seed(movedAlias, into: &seed)
    expect(DeviceKeyStore.holdsAKey(), "the key it made is held")
  }),
  ("whether a key is held is not known before the first unlock", {
    try FileManager.default.createDirectory(at: markFile.deletingLastPathComponent(), withIntermediateDirectories: true)
    try Data().write(to: markFile)
    try open(markFile, false)
    expect(DeviceKeyStore.holdsAKey(), "one that is not known counts as held")
    try open(markFile, true)
  }),
  ("a new install with other preferences", {
    try keepPreferences(["AppleLanguages": ["ko"]])
    try expectCleared()
  }),
]

if let number = CommandLine.arguments.dropFirst().first.flatMap({ Int($0) }) {
  try FileManager.default.createDirectory(at: container, withIntermediateDirectories: true)
  keepAnInstallsItems()
  try cases[number].1()
  try FileManager.default.removeItem(at: container)
  exit(0)
}

var failed = 0
for (number, (name, _)) in cases.enumerated() {
  let launch = Process()
  launch.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
  launch.arguments = [String(number)]
  try launch.run()
  launch.waitUntilExit()
  let passed = launch.terminationStatus == 0
  failed += passed ? 0 : 1
  print("\(passed ? "ok" : "FAILED"): \(name)")
}
exit(failed == 0 ? 0 : 1)
