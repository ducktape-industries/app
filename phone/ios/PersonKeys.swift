import CryptoKit
import Foundation
import LocalAuthentication

/// Keys this device's security chip makes, never lets out, and signs with only once the face or the finger of its person
/// passed: the passcode opens none of them, nor does a face or a finger enrolled later. The iPhone's app and the library
/// a Mac's app loads (`packaging/widgets`, Shelf) hold this file, and Rust calls the functions at its end
/// (`crates/host/src/person_keys.rs`, which says what each number below means).
enum PersonKeys {
  enum Scheme: UInt8 {
    case p256 = 2
    case mldsa65 = 5
  }

  enum Checks: UInt8 { case nothing, finger, face }

  enum Ended: UInt8 {
    case refused = 1
    case lockedOut, gone, failed, cutShort
  }

  /// Why nothing was signed, with the system's words.
  struct Unchecked: Error {
    let ended: Ended
    let why: Error
  }

  /// Signs for as long as it is held, its person checked once.
  final class Checked {
    let sign: (Data) throws -> Data

    init(sign: @escaping (Data) throws -> Data) { self.sign = sign }
  }

  /// Whether the system asks for the person right now, for a key of these. Any thread.
  static var isAsking: Bool { lock.withLock { questions > 0 } }
  private static let lock = NSLock()
  private static var questions = 0

  private static func asks(_ more: Int) { lock.withLock { questions += more } }

  static func checks() -> Checks {
    guard SecureEnclave.isAvailable else { return .nothing }
    let person = LAContext()
    var why: NSError?
    let asks = person.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &why)
    // one that asks nobody for now is still what this device checks: whoever approves hears what unlocks it
    guard asks || why?.code == LAError.Code.biometryLockout.rawValue else { return .nothing }
    switch person.biometryType {
    case .faceID: return .face
    case .touchID: return .finger
    default: return .nothing
    }
  }

  typealias Made = (scheme: Scheme, key: Data, sealed: Data)

  static func make() throws -> Made {
    // a chip that makes no such key makes the other kind
    if let newer = try? made(.mldsa65) { return newer }
    return try made(.p256)
  }

  /// Waits for the person, so never on the main thread.
  static func checked(_ scheme: Scheme, _ sealed: Data, why: String) throws -> Checked {
    let person = LAContext()
    // the passcode opens no such key, so it is not offered
    person.localizedFallbackTitle = ""
    let access = try onlyThePerson()
    let answered = DispatchSemaphore(value: 0)
    var refusal: Error?
    asks(1)
    person.evaluateAccessControl(access, operation: .useKeySign, localizedReason: why) { passed, error in
      refusal = passed ? nil : error ?? LAError(.authenticationFailed)
      answered.signal()
    }
    answered.wait()
    asks(-1)
    if let refusal { throw Unchecked(ended: ended(by: refusal), why: refusal) }
    do {
      let signs = try Checked(sign: signer(scheme, sealed, person))
      // a key that ended with the faces it was made for says so only as it signs
      _ = try signs.sign(probe)
      return signs
    } catch {
      let ended = hasEnded(scheme, sealed, person) ? .gone : ended(by: error)
      throw Unchecked(ended: ended, why: error)
    }
  }

  private static let probe = Data("ducktape".utf8)

  /// The chip has no error of its own for a key that ended, and a device that locked meanwhile fails too. So the key has
  /// ended where one of its kind made now signs after the same check and it still does not.
  private static func hasEnded(_ scheme: Scheme, _ sealed: Data, _ person: LAContext) -> Bool {
    func signs(_ sealed: Data) -> Bool { (try? signer(scheme, sealed, person)(probe)) != nil }
    guard let another = try? made(scheme), signs(another.sealed) else { return false }
    return !signs(sealed)
  }

  private static func made(_ scheme: Scheme) throws -> Made {
    let person = try onlyThePerson()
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

  private static func onlyThePerson() throws -> SecAccessControl {
    var error: Unmanaged<CFError>?
    let access = SecAccessControlCreateWithFlags(
      nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, [.privateKeyUsage, .biometryCurrentSet], &error)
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

  private static func ended(by error: Error) -> Ended {
    switch (error as? LAError)?.code {
    case .authenticationFailed, .userCancel, .userFallback: return .refused
    case .systemCancel, .appCancel: return .cutShort
    case .biometryLockout: return .lockedOut
    default: return .failed
    }
  }
}

@_cdecl("ducktape_person_checks")
public func ducktapePersonChecks() -> UInt8 { PersonKeys.checks().rawValue }

@_cdecl("ducktape_person_key_make")
public func ducktapePersonKeyMake(
  _ scheme: UnsafeMutablePointer<UInt8>,
  _ key: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ keyLength: UnsafeMutablePointer<Int>,
  _ sealed: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ sealedLength: UnsafeMutablePointer<Int>
) -> UnsafeMutablePointer<CChar>? {
  do {
    let made = try PersonKeys.make()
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
  _ scheme: UInt8, _ sealed: UnsafePointer<UInt8>, _ length: Int, _ why: UnsafePointer<CChar>,
  _ signs: UnsafeMutablePointer<UnsafeMutableRawPointer?>, _ ended: UnsafeMutablePointer<UInt8>
) -> UnsafeMutablePointer<CChar>? {
  do {
    guard let scheme = PersonKeys.Scheme(rawValue: scheme) else { throw CocoaError(.featureUnsupported) }
    let checked = try PersonKeys.checked(scheme, Data(bytes: sealed, count: length), why: String(cString: why))
    signs.pointee = Unmanaged.passRetained(checked).toOpaque()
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
