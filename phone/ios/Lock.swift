import LocalAuthentication
import UIKit

/// The person's own lock over the app: nothing of it shows, is pressed or is typed into until iOS says that whoever holds
/// the phone is its owner, by Face ID or Touch ID, or by the passcode where iOS turns to that. It closes as iOS starts the
/// app and each time the app leaves the front, before iOS takes the app switcher's picture, once this phone holds a key to
/// guard. Opened from Ducktape itself, the switcher shows the app as it stands and leaves it in front, so the same cover
/// goes up as the app turns inactive, and goes again unasked; a question the app itself has iOS ask leaves in sight what
/// it is about. What goes on without a screen (a ring, a reply on a notice, a widget) neither waits for it nor opens it,
/// and what loads beneath it counts as unseen: Rust is told while it is closed.
/// `phone/README.md`, The lock.
final class Lock {
  static let shared = Lock()
  private static let turnedOff = "industries.ducktape.mobile.lock-off"

  /// A phone with no passcode has nobody to tell apart.
  private enum Stands: UInt8 { case noPasscode, on, off }

  private var observers: [NSObjectProtocol] = []
  private var stands = Stands.on
  /// What iOS asks the owner for first: 1 Touch ID, 2 Face ID, 0 the passcode.
  private var asksFor: UInt8 = 0
  private var cover: Cover?
  /// Whether the cover stays until the owner is known; one that only veils an inactive app goes as it is active again.
  private var isClosed = false
  private var asking: LAContext?
  private var isOwedAnAsk = false
  /// Whether iOS asks the owner about turning it off, over Settings.
  private var isTurningOff = false

  func follow() {
    observers = [
      hears(UIApplication.didFinishLaunchingNotification) { lock, _ in lock.look() },
      hears(UIScene.willConnectNotification) { lock, scene in if let scene { lock.close(over: scene) } },
      hears(UIScene.didEnterBackgroundNotification) { lock, scene in if let scene { lock.close(over: scene) } },
      hears(UIScene.willEnterForegroundNotification) { lock, scene in
        lock.look()
        guard lock.stands == .on else { return lock.open() }
        // the phone may have got its passcode while the app was behind
        if let scene { lock.close(over: scene) }
      },
      hears(UIScene.willDeactivateNotification) { lock, scene in if let scene { lock.veil(scene) } },
      hears(UIScene.didActivateNotification) { lock, _ in
        guard lock.isClosed else { return lock.open() }
        // iOS's own question makes the app active again too
        if lock.isOwedAnAsk { lock.ask() }
      },
    ]
  }

  /// Turned on at a word, and off by the phone's owner alone.
  func keep(_ on: Bool) {
    if on { return turned(on: true) }
    let owner = LAContext()
    isTurningOff = true
    owner.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: Spoken.says("turn_the_lock_off")) { isOwner, _ in
      // iOS takes its question back once nothing holds the context
      withExtendedLifetime(owner) {
        DispatchQueue.main.async {
          self.isTurningOff = false
          if isOwner { self.turned(on: false) }
        }
      }
    }
  }

  private func turned(on: Bool) {
    UserDefaults.standard.set(!on, forKey: Lock.turnedOff)
    look()
  }

  /// A passcode, a face and the leave to ask for one all change outside the app, or as iOS asks.
  private func look() {
    let owner = LAContext()
    var why: NSError?
    let asksOwner = owner.canEvaluatePolicy(.deviceOwnerAuthentication, error: &why)
    let hasNoPasscode = !asksOwner && why?.code == LAError.Code.passcodeNotSet.rawValue
    let isOff = UserDefaults.standard.bool(forKey: Lock.turnedOff)
    stands = hasNoPasscode ? .noPasscode : isOff ? .off : .on
    let asksBody = owner.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
    switch asksBody || hasNoPasscode ? owner.biometryType : .none {
    case .faceID: asksFor = 2
    case .touchID: asksFor = 1
    default: asksFor = 0
    }
    tell()
  }

  private func tell() {
    ducktape_phone_lock(stands.rawValue, asksFor, isClosed ? 1 : 0)
  }

  private func close(over scene: UIWindowScene) {
    // an answer that comes once the app is behind opens nothing
    asking?.invalidate()
    asking = nil
    guard guards else { return }
    isOwedAnAsk = true
    isClosed = true
    laid(over: scene).show(unlock: nil)
    tell()
  }

  private func veil(_ scene: UIWindowScene) {
    let isAsAsked = isTurningOff || PersonKeys.isAsking
    if !isClosed, !isAsAsked, guards { laid(over: scene).veil() }
  }

  private var guards: Bool { stands == .on && (cover != nil || DeviceKeyStore.holdsAKey()) }

  private func laid(over scene: UIWindowScene) -> Cover {
    let cover = self.cover ?? Cover(windowScene: scene)
    cover.windowScene = scene
    self.cover = cover
    return cover
  }

  private func open() {
    guard cover != nil else { return }
    isOwedAnAsk = false
    isClosed = false
    cover?.leave()
    cover = nil
    tell()
  }

  private func ask() {
    guard let cover, asking == nil else { return }
    isOwedAnAsk = false
    cover.show(unlock: nil)
    let owner = LAContext()
    asking = owner
    owner.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: Spoken.says("unlock_ducktape")) { [weak self] isOwner, _ in
      DispatchQueue.main.async {
        guard let self, self.asking === owner else { return }
        self.asking = nil
        self.look()
        if isOwner || self.stands != .on { return self.open() }
        self.cover?.show { [weak self] in self?.ask() }
      }
    }
  }

  private func hears(_ name: NSNotification.Name, _ then: @escaping (Lock, UIWindowScene?) -> Void) -> NSObjectProtocol {
    NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
      if let self { then(self, note.object as? UIWindowScene) }
    }
  }
}

/// What stands over the app while it is locked. It is the key window, so no key reaches the app beneath, whose dialogs and
/// pages go on opening over the app's own (`UIWindow.ofTheApp`).
private final class Cover: UIWindow {
  private let locked = Locked()
  private weak var hadTheKeys: UIWindow?

  override init(windowScene: UIWindowScene) {
    super.init(windowScene: windowScene)
    windowLevel = .alert + 1
    rootViewController = locked
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("made in code alone") }

  /// Over all of it while iOS has the app inactive, whose keyboard and focus stay as they are.
  func veil() {
    looksLikeTheApp()
    isHidden = false
  }

  /// Over all of it, with Unlock where a press has to ask, and without while iOS asks.
  func show(unlock: (() -> Void)?) {
    looksLikeTheApp()
    locked.unlock = unlock
    hush(true)
    if !isKeyWindow { hadTheKeys = UIWindow.ofTheApp }
    makeKeyAndVisible()
    UIAccessibility.post(notification: .screenChanged, argument: nil)
  }

  func leave() {
    hush(false)
    isHidden = true
    (hadTheKeys ?? UIWindow.ofTheApp)?.makeKey()
    windowScene = nil
    UIAccessibility.post(notification: .screenChanged, argument: nil)
  }

  override func resignKey() {
    super.resignKey()
    DispatchQueue.main.async { [weak self] in
      if let self, !self.isHidden { self.makeKey() }
    }
  }

  private func looksLikeTheApp() {
    overrideUserInterfaceStyle = UIWindow.ofTheApp?.overrideUserInterfaceStyle ?? .unspecified
  }

  /// Whether what is beneath is kept from whoever hears the screen.
  private func hush(_ beneath: Bool) {
    for window in windowScene?.windows ?? [] where window !== self { window.accessibilityElementsHidden = beneath }
  }
}

private final class Locked: UIViewController {
  var unlock: (() -> Void)? { didSet { if isViewLoaded { say() } } }
  private let said = UILabel()
  private let button = UIButton(configuration: .filled())

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground
    let side = 60.0
    let icon = UIImageView(image: Locked.icon())
    icon.layer.cornerRadius = side * 0.225
    icon.layer.cornerCurve = .continuous
    icon.clipsToBounds = true
    said.font = .preferredFont(forTextStyle: .headline)
    said.adjustsFontForContentSizeCategory = true
    said.numberOfLines = 0
    said.textAlignment = .center
    button.configuration?.baseBackgroundColor = .label
    button.configuration?.baseForegroundColor = .systemBackground
    button.configuration?.background.cornerRadius = 0
    button.configuration?.cornerStyle = .fixed
    button.addAction(UIAction { [weak self] _ in self?.unlock?() }, for: .primaryActionTriggered)
    for piece in [icon, said, button] {
      piece.translatesAutoresizingMaskIntoConstraints = false
      view.addSubview(piece)
    }
    let edges = view.safeAreaLayoutGuide
    NSLayoutConstraint.activate([
      icon.widthAnchor.constraint(equalToConstant: side),
      icon.heightAnchor.constraint(equalToConstant: side),
      icon.centerXAnchor.constraint(equalTo: view.centerXAnchor),
      // above the middle, where iOS puts its question
      NSLayoutConstraint(item: icon, attribute: .centerY, relatedBy: .equal, toItem: view, attribute: .centerY, multiplier: 0.63, constant: 0),
      said.topAnchor.constraint(equalTo: icon.bottomAnchor, constant: 16),
      said.leadingAnchor.constraint(equalTo: edges.leadingAnchor, constant: 16),
      said.trailingAnchor.constraint(equalTo: edges.trailingAnchor, constant: -16),
      button.leadingAnchor.constraint(equalTo: edges.leadingAnchor, constant: 16),
      button.trailingAnchor.constraint(equalTo: edges.trailingAnchor, constant: -16),
      button.bottomAnchor.constraint(equalTo: edges.bottomAnchor, constant: -16),
      button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
    ])
    say()
  }

  private func say() {
    said.text = Spoken.says("ducktape_is_locked")
    button.configuration?.title = Spoken.says("unlock")
    said.isHidden = unlock == nil
    button.isHidden = unlock == nil
  }

  /// The icon the home screen shows the app by.
  private static func icon() -> UIImage? {
    var length = 0
    guard let png = ducktape_phone_app_icon(UIApplication.shared.alternateIconName, &length) else { return nil }
    return UIImage(data: Data(bytes: png, count: length), scale: 3)
  }
}

extension UIWindow {
  /// Not one that stands above the app, as the lock's cover does, and takes the keys from it.
  var isOfTheApp: Bool { windowLevel == .normal }

  /// Where the app's dialogs and web pages go: its window with the keys, a page's own while that fills the screen.
  static var ofTheApp: UIWindow? {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let own = scenes.flatMap(\.windows).filter(\.isOfTheApp)
    return own.first(where: \.isKeyWindow) ?? own.first
  }
}

/// The person turned the lock on or off in Settings (`crates/phone/src/shell/lock.rs`); what came of it goes back by
/// `ducktape_phone_lock`. Any thread.
@_cdecl("ducktape_phone_lock_keep")
public func ducktapePhoneLockKeep(_ on: UInt8) {
  DispatchQueue.main.async { Lock.shared.keep(on != 0) }
}
