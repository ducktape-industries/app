import LocalAuthentication
import UIKit

/// The person's own lock over the app: nothing of it shows, is pressed or is typed into until iOS says that whoever holds
/// the phone is its owner, by what they chose (`PersonKeys.Choice`): Face ID or Touch ID with the passcode behind it, or
/// the passcode alone. It closes as iOS starts the app and each time the app leaves the front, before iOS takes the app
/// switcher's picture, once this phone holds a key to guard. Somebody back within `stands` is not asked again. Opened from
/// Ducktape itself, the switcher shows the app as it stands and leaves it in front, so the same cover goes up as the app
/// turns inactive, and goes again unasked; a question the app itself has iOS ask leaves in sight what it is about. What
/// goes on without a screen (a ring, a reply on a notice, a widget) neither waits for it nor opens it, and what loads
/// beneath it counts as unseen: Rust is told while it is closed.
/// `phone/README.md`, The lock.
final class Lock {
  static let shared = Lock()
  /// As long as a check stands for what its person signs (`crates/host/src/backend/guard.rs`).
  private static let stands: TimeInterval = 5 * 60

  /// A phone with no passcode has nobody to tell apart.
  private enum Stands { case noPasscode, on, off }

  private var observers: [NSObjectProtocol] = []
  private var stands = Stands.on
  /// What iOS asks the owner for first: 1 Touch ID, 2 Face ID, 0 the passcode.
  private var asksFor: UInt8 = 0
  private var cover: Cover?
  /// Whether the cover stays until the owner is known; one that only veils an inactive app goes as it is active again.
  private var isClosed = false
  private var asking: LAContext?
  private var isOwedAnAsk = false
  /// When the app went behind while it was open.
  private var leftOpen: TimeInterval?

  func follow() {
    observers = [
      hears(PersonKeys.chose) { lock, _ in lock.look() },
      hears(UIApplication.didFinishLaunchingNotification) { lock, _ in lock.look() },
      hears(UIScene.willConnectNotification) { lock, scene in if let scene { lock.close(over: scene) } },
      hears(UIScene.didEnterBackgroundNotification) { lock, scene in
        lock.leftOpen = lock.isClosed ? nil : PersonKeys.now()
        if let scene { lock.close(over: scene) }
      },
      hears(UIScene.willEnterForegroundNotification) { lock, scene in
        lock.look()
        let isJustBack = lock.leftOpen.map { PersonKeys.now() - $0 <= Lock.stands } ?? false
        lock.leftOpen = nil
        guard lock.stands == .on, !isJustBack else { return lock.open() }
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

  /// A passcode, a face and the leave to ask for one all change outside the app, or as iOS asks.
  private func look() {
    let (checks, choice) = (PersonKeys.checks(), PersonKeys.choice)
    stands = checks.contains(.wantsPasscode) ? .noPasscode : choice.contains(.opensUnasked) ? .off : .on
    let looksAtBody = !choice.contains(.byPasscode)
    asksFor = looksAtBody && checks.contains(.face) ? 2 : looksAtBody && checks.contains(.finger) ? 1 : 0
  }

  private func tell() {
    ducktape_phone_lock(isClosed ? 1 : 0)
  }

  private func close(over scene: UIWindowScene) {
    // an answer that comes once the app is behind opens nothing
    asking?.invalidate()
    asking = nil
    guard guards else { return }
    isOwedAnAsk = true
    isClosed = true
    laid(over: scene).show([])
    tell()
  }

  private func veil(_ scene: UIWindowScene) {
    if !isClosed, !PersonKeys.isAsking, guards { laid(over: scene).veil() }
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

  private func ask(byPasscode: Bool = PersonKeys.choice.contains(.byPasscode)) {
    guard let cover, asking == nil else { return }
    isOwedAnAsk = false
    cover.show([])
    let owner = LAContext()
    asking = owner
    let hears: (Bool, Error?) -> Void = { [weak self] isOwner, why in
      DispatchQueue.main.async {
        guard let self, self.asking === owner else { return }
        self.asking = nil
        if isOwner { PersonKeys.finds(owner) }
        self.look()
        if isOwner || self.stands != .on { return self.open() }
        let isNobodyKnown = why.map { PersonKeys.ended(by: $0) == .refused } ?? false
        self.cover?.show(self.ways(), isNobodyKnown: isNobodyKnown)
      }
    }
    let why = Spoken.says("unlock_ducktape")
    if byPasscode { return PersonKeys.asksForPasscode(owner, why: why, then: hears) }
    owner.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: why, reply: hears)
  }

  /// What is left to press where nobody was found.
  private func ways() -> [Way] {
    guard asksFor != 0 else { return [Way(says: Spoken.says("unlock")) { [weak self] in self?.ask() }] }
    let again = asksFor == 2 ? Spoken.says("try_face_id_again") : Spoken.says("try_touch_id_again")
    return [
      Way(says: Spoken.says("open_with_the_passcode")) { [weak self] in self?.ask(byPasscode: true) },
      Way(says: again) { [weak self] in self?.ask() },
    ]
  }

  private func hears(_ name: NSNotification.Name, _ then: @escaping (Lock, UIWindowScene?) -> Void) -> NSObjectProtocol {
    NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
      if let self { then(self, note.object as? UIWindowScene) }
    }
  }
}

/// A press on the cover, by the words on its button.
private struct Way {
  let says: String
  let then: () -> Void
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

  /// Over all of it, with the ways to open it where a press has to ask, and without while iOS asks.
  func show(_ ways: [Way], isNobodyKnown: Bool = false) {
    looksLikeTheApp()
    locked.stands = (ways, isNobodyKnown)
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
  /// The ways to open it, and whether iOS looked and knew nobody.
  var stands: (ways: [Way], isNobodyKnown: Bool) = ([], false) { didSet { if isViewLoaded { say() } } }
  private let said = UILabel()
  private let buttons = UIStackView()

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
    buttons.axis = .vertical
    buttons.spacing = 12
    for piece in [icon, said, buttons] {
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
      buttons.leadingAnchor.constraint(equalTo: edges.leadingAnchor, constant: 16),
      buttons.trailingAnchor.constraint(equalTo: edges.trailingAnchor, constant: -16),
      buttons.bottomAnchor.constraint(equalTo: edges.bottomAnchor, constant: -16),
    ])
    say()
  }

  private func say() {
    said.text = stands.isNobodyKnown ? Spoken.says("nobody_was_recognized") : Spoken.says("ducktape_is_locked")
    said.isHidden = stands.ways.isEmpty
    buttons.arrangedSubviews.forEach { $0.removeFromSuperview() }
    for (place, way) in stands.ways.enumerated() {
      buttons.addArrangedSubview(Locked.button(way, isFirst: place == 0))
    }
  }

  private static func button(_ way: Way, isFirst: Bool) -> UIButton {
    var looks = isFirst ? UIButton.Configuration.filled() : .plain()
    looks.title = way.says
    looks.baseBackgroundColor = .label
    looks.baseForegroundColor = isFirst ? .systemBackground : .label
    looks.background.cornerRadius = 0
    looks.cornerStyle = .fixed
    if !isFirst {
      looks.background.strokeColor = .separator
      looks.background.strokeWidth = 1
    }
    let button = UIButton(configuration: looks, primaryAction: UIAction { _ in way.then() })
    button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
    return button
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
