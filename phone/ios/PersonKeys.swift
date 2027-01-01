import CryptoKit
import Foundation
import LocalAuthentication

/// Whether whoever holds this device is its person, and keys its security chip makes, never lets out, and signs with only
/// once that is so. By a face or a finger, and by the device's passcode where its person lets that do too: what opens a key
/// is set in the chip as the key is made. The iPhone's app and the library a Mac's app loads (`packaging/widgets`, Shelf)
/// hold this file, and Rust calls the functions at its end (`crates/host/src/person_keys.rs`, which says what each number
/// below means).
enum PersonKeys {
  enum Scheme: UInt8 {
    case p256 = 2
    case mldsa65 = 5
  }

  /// What the device can check its person by now.
  struct Checks: OptionSet {
    let rawValue: UInt8
    static let finger = Checks(rawValue: 1)
    static let face = Checks(rawValue: 2)
    static let passcode = Checks(rawValue: 4)
    /// Nothing until it has a passcode.
    static let wantsPasscode = Checks(rawValue: 8)
  }

  /// What its person chose of it, and whether they were ever found: kept by this file, since the lock over the app asks
  /// before Rust runs.
  struct Choice: OptionSet {
    let rawValue: UInt8
    static let isMade = Choice(rawValue: 1)
    /// The passcode is asked for straight away, and no face or finger is looked at.
    static let byPasscode = Choice(rawValue: 2)
    /// The passcode opens no key made from now on.
    static let bodyAlone = Choice(rawValue: 4)
    /// The app opens without asking.
    static let opensUnasked = Choice(rawValue: 8)
    /// Somebody was found here once: whoever holds it from then on may be another.
    static let hasFound = Choice(rawValue: 16)
  }

  enum Ended: UInt8 {
    case refused = 1
    case lockedOut, gone, failed, cutShort, letBe
  }

  /// Why nobody was found, with the system's words.
  struct Unchecked: Error {
    let ended: Ended
    let why: Error
  }

  /// What is asked, and how.
  struct Question {
    /// The passcode straight away, where it does.
    let byPasscode: Bool
    /// A check no older than this answers it, and nobody is asked.
    let stands: TimeInterval
    let why: String
  }

  struct Key {
    let scheme: Scheme
    let sealed: Data
    /// Whether the passcode opens it, too.
    let byPasscode: Bool
  }

  /// Signs for as long as it is held, its person checked once.
  final class Checked {
    let sign: (Data) throws -> Data

    init(sign: @escaping (Data) throws -> Data) { self.sign = sign }
  }

  /// Whether the system asks for the person right now, by this file. Any thread.
  static var isAsking: Bool { lock.withLock { questions > 0 } }
  private static let lock = NSLock()
  private static var questions = 0
  /// The newest check its person passed, and when.
  private static var found: (person: LAContext, at: TimeInterval)?

  /// Seconds that go on while the device sleeps.
  static func now() -> TimeInterval { TimeInterval(clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW)) / 1e9 }

  /// `person` was found just now, by whoever asked for them.
  static func finds(_ person: LAContext) {
    lock.withLock { found = (person, now()) }
    UserDefaults.standard.set(true, forKey: everFound)
  }

  private static func foundSince(_ stands: TimeInterval) -> LAContext? {
    lock.withLock { found.flatMap { now() - $0.at <= stands ? $0.person : nil } }
  }

  // MARK: What its person chose

  static let chose = Notification.Name("industries.ducktape.check.chose")
  private static let kept = "industries.ducktape.check"
  /// Older than the rest: the name the lock kept it under when that was all there was to choose.
  private static let lockOff = "industries.ducktape.mobile.lock-off"
  private static let everFound = "industries.ducktape.check.found"

  static var choice: Choice {
    var choice = Choice(rawValue: UInt8(truncatingIfNeeded: UserDefaults.standard.integer(forKey: kept)))
    choice.subtract([.opensUnasked, .hasFound])
    if UserDefaults.standard.bool(forKey: lockOff) { choice.insert(.opensUnasked) }
    if UserDefaults.standard.bool(forKey: everFound) { choice.insert(.hasFound) }
    return choice
  }

  static func choose(_ chosen: Choice) {
    UserDefaults.standard.set(Int(chosen.subtracting([.opensUnasked, .hasFound]).rawValue), forKey: kept)
    UserDefaults.standard.set(chosen.contains(.opensUnasked), forKey: lockOff)
    NotificationCenter.default.post(name: chose, object: nil)
  }

  // MARK: The check

  static func checks() -> Checks {
    #if os(macOS)
      guard SecureEnclave.isAvailable else { return [] }
    #endif
    let person = LAContext()
    var why: NSError?
    guard person.canEvaluatePolicy(.deviceOwnerAuthentication, error: &why) else {
      return why?.code == LAError.Code.passcodeNotSet.rawValue ? .wantsPasscode : []
    }
    let asks = person.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &why)
    // one that looks at nobody for now is still what this device checks: whoever approves hears what unlocks it
    guard asks || why?.code == LAError.Code.biometryLockout.rawValue else { return .passcode }
    switch person.biometryType {
    case .faceID: return [.passcode, .face]
    case .touchID: return [.passcode, .finger]
    default: return .passcode
    }
  }

  typealias Made = (scheme: Scheme, key: Data, sealed: Data)

  static func make(byPasscode: Bool) throws -> Made {
    // a chip that makes no such key makes the other kind
    if let newer = try? made(.mldsa65, byPasscode: byPasscode) { return newer }
    return try made(.p256, byPasscode: byPasscode)
  }

  /// Waits for the person, so never on the main thread. Without a key it is the device's owner who is asked for, and
  /// nothing signs.
  static func checked(_ key: Key?, _ question: Question) throws -> Checked? {
    if let person = foundSince(question.stands) {
      person.interactionNotAllowed = true
      guard let key else { return nil }
      // one found by the passcode opens no key of a face alone: they are asked anew then
      if let signs = try? opened(key, by: person) { return signs }
    }
    let person = LAContext()
    try ask(person, for: key, question)
    defer { finds(person) }
    guard let key else { return nil }
    do {
      return try opened(key, by: person)
    } catch {
      throw Unchecked(ended: hasEnded(key, person) ? .gone : ended(by: error), why: error)
    }
  }

  private static func ask(_ person: LAContext, for key: Key?, _ question: Question) throws {
    let answered = DispatchSemaphore(value: 0)
    var refusal: Error?
    let hears: (Bool, Error?) -> Void = { passed, error in
      refusal = passed ? nil : error ?? LAError(.authenticationFailed)
      answered.signal()
    }
    let takesPasscode = key?.byPasscode ?? true
    lock.withLock { questions += 1 }
    defer { lock.withLock { questions -= 1 } }
    if question.byPasscode && takesPasscode {
      asksForPasscode(person, why: question.why, then: hears)
    } else if let key {
      // where the passcode opens no such key, it is not offered
      if !takesPasscode { person.localizedFallbackTitle = "" }
      let opens = try access(byPasscode: key.byPasscode)
      person.evaluateAccessControl(opens, operation: .useKeySign, localizedReason: question.why, reply: hears)
    } else {
      person.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: question.why, reply: hears)
    }
    answered.wait()
    if let refusal { throw Unchecked(ended: ended(by: refusal), why: refusal) }
  }

  /// Asks for the device's passcode with no look at a face or a finger, which no policy of the system's does. Where it
  /// doesn't ask so, it asks as ever.
  static func asksForPasscode(_ person: LAContext, why: String, then: @escaping (Bool, Error?) -> Void) {
    let asksAsEver = { person.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: why, reply: then) }
    guard let passcode = try? access([.privateKeyUsage, .devicePasscode]) else { return asksAsEver() }
    person.evaluateAccessControl(passcode, operation: .useKeySign, localizedReason: why) { passed, error in
      if !passed, let error, ended(by: error) == .failed { return asksAsEver() }
      then(passed, error)
    }
  }

  /// A key that ended with the faces it was made for says so only as it signs.
  private static func opened(_ key: Key, by person: LAContext) throws -> Checked {
    let signs = try Checked(sign: signer(key.scheme, key.sealed, person))
    _ = try signs.sign(probe)
    return signs
  }

  private static let probe = Data("ducktape".utf8)

  /// The chip has no error of its own for a key that ended, and a device that locked meanwhile fails too. So the key has
  /// ended where one of its kind made now signs after the same check and it still does not.
  private static func hasEnded(_ key: Key, _ person: LAContext) -> Bool {
    func signs(_ sealed: Data) -> Bool { (try? signer(key.scheme, sealed, person)(probe)) != nil }
    guard let another = try? made(key.scheme, byPasscode: key.byPasscode), signs(another.sealed) else { return false }
    return !signs(key.sealed)
  }

  private static func made(_ scheme: Scheme, byPasscode: Bool) throws -> Made {
    let person = try access(byPasscode: byPasscode)
    switch scheme {
    case .p256:
      let key = try SecureEnclave.P256.Signing.PrivateKey(accessControl: person)
      return (scheme, key.publicKey.x963Representation, key.dataRepresentation)
    case .mldsa65:
      #if compiler(>=6.2)
        if #available(iOS 26.0, macOS 26.0, *) {
          let key = try SecureEnclave.MLDSA65.PrivateKey(accessControl: person)
          return (scheme, key.publicKey.rawRepresentation, key.dataRepresentation)
        }
      #endif
      throw CocoaError(.featureUnsupported)
    }
  }

  /// What opens a key: a face or a finger enrolled by now and no other, or any the device knows and its passcode.
  private static func access(byPasscode: Bool) throws -> SecAccessControl {
    try access([.privateKeyUsage, byPasscode ? .userPresence : .biometryCurrentSet])
  }

  private static func access(_ flags: SecAccessControlCreateFlags) throws -> SecAccessControl {
    var error: Unmanaged<CFError>?
    let access = SecAccessControlCreateWithFlags(
      nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, flags, &error)
    guard let access else { throw error!.takeRetainedValue() }
    return access
  }

  private static func signer(_ scheme: Scheme, _ sealed: Data, _ person: LAContext) throws -> (Data) throws -> Data {
    switch scheme {
    case .p256:
      let key = try SecureEnclave.P256.Signing.PrivateKey(dataRepresentation: sealed, authenticationContext: person)
      return { try key.signature(for: $0).rawRepresentation }
    case .mldsa65:
      #if compiler(>=6.2)
        if #available(iOS 26.0, macOS 26.0, *) {
          let key = try SecureEnclave.MLDSA65.PrivateKey(dataRepresentation: sealed, authenticationContext: person)
          return { try key.signature(for: $0) }
        }
      #endif
      throw CocoaError(.featureUnsupported)
    }
  }

  static func ended(by error: Error) -> Ended {
    switch (error as? LAError)?.code {
    case .authenticationFailed: return .refused
    case .userCancel, .userFallback: return .letBe
    case .systemCancel, .appCancel: return .cutShort
    case .biometryLockout: return .lockedOut
    default: return .failed
    }
  }
}

@_cdecl("ducktape_person_checks")
public func ducktapePersonChecks() -> UInt8 { PersonKeys.checks().rawValue }

@_cdecl("ducktape_person_choice")
public func ducktapePersonChoice() -> UInt8 { PersonKeys.choice.rawValue }

@_cdecl("ducktape_person_choose")
public func ducktapePersonChoose(_ choice: UInt8) { PersonKeys.choose(PersonKeys.Choice(rawValue: choice)) }

@_cdecl("ducktape_person_key_make")
public func ducktapePersonKeyMake(
  _ byPasscode: UInt8, _ scheme: UnsafeMutablePointer<UInt8>,
  _ key: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ keyLength: UnsafeMutablePointer<Int>,
  _ sealed: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ sealedLength: UnsafeMutablePointer<Int>
) -> UnsafeMutablePointer<CChar>? {
  do {
    let made = try PersonKeys.make(byPasscode: byPasscode != 0)
    scheme.pointee = made.scheme.rawValue
    hand(made.key, key, keyLength)
    hand(made.sealed, sealed, sealedLength)
    return nil
  } catch {
    return strdup(error.localizedDescription)
  }
}

@_cdecl("ducktape_person_key_checked")
public func ducktapePersonKeyChecked(
  _ scheme: UInt8, _ keyByPasscode: UInt8, _ sealed: UnsafePointer<UInt8>?, _ length: Int,
  _ byPasscode: UInt8, _ stands: Double, _ why: UnsafePointer<CChar>,
  _ signs: UnsafeMutablePointer<UnsafeMutableRawPointer?>, _ ended: UnsafeMutablePointer<UInt8>
) -> UnsafeMutablePointer<CChar>? {
  do {
    let key = try sealed.map { sealed in
      guard let scheme = PersonKeys.Scheme(rawValue: scheme) else { throw CocoaError(.featureUnsupported) }
      return PersonKeys.Key(scheme: scheme, sealed: Data(bytes: sealed, count: length), byPasscode: keyByPasscode != 0)
    }
    let question = PersonKeys.Question(byPasscode: byPasscode != 0, stands: stands, why: String(cString: why))
    let checked = try PersonKeys.checked(key, question)
    signs.pointee = checked.map { Unmanaged.passRetained($0).toOpaque() }
    return nil
  } catch let unchecked as PersonKeys.Unchecked {
    ended.pointee = unchecked.ended.rawValue
    return strdup(unchecked.why.localizedDescription)
  } catch {
    ended.pointee = PersonKeys.Ended.failed.rawValue
    return strdup(error.localizedDescription)
  }
}

@_cdecl("ducktape_person_key_sign")
public func ducktapePersonKeySign(
  _ signs: UnsafeMutableRawPointer, _ message: UnsafePointer<UInt8>, _ length: Int,
  _ signature: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ signatureLength: UnsafeMutablePointer<Int>
) -> UnsafeMutablePointer<CChar>? {
  do {
    let checked = Unmanaged<PersonKeys.Checked>.fromOpaque(signs).takeUnretainedValue()
    hand(try checked.sign(Data(bytes: message, count: length)), signature, signatureLength)
    return nil
  } catch {
    return strdup(error.localizedDescription)
  }
}

@_cdecl("ducktape_person_key_let_go")
public func ducktapePersonKeyLetGo(_ signs: UnsafeMutableRawPointer) {
  Unmanaged<PersonKeys.Checked>.fromOpaque(signs).release()
}

private func hand(
  _ bytes: Data, _ out: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ length: UnsafeMutablePointer<Int>
) {
  let copy = malloc(max(bytes.count, 1))!.assumingMemoryBound(to: UInt8.self)
  bytes.copyBytes(to: copy, count: bytes.count)
  out.pointee = copy
  length.pointee = bytes.count
}
