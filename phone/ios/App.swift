import AVFoundation
import CallKit
import CryptoKit
import Foundation
import PhotosUI
import PushKit
import QuickLook
import ReplayKit
import UIKit
import UIKit.UIGestureRecognizerSubclass
import UserNotifications

/// The phone's entry. gpui (zed's `gpui_platform_ios`) runs UIKit itself with its own app and scene delegates, so this only
/// finds the app container's two folders and hands them to Rust (`crates/phone/src/os/ios/ffi.rs`), which never
/// returns. Documents is where the Expo build kept its keyrings (`remotes`): the same container, the same keys.
@main
enum App {
  static func main() {
    let files = FileManager.default
    let documents = files.urls(for: .documentDirectory, in: .userDomainMask)[0].path
    let caches = files.urls(for: .cachesDirectory, in: .userDomainMask)[0].path
    Swipe.shared.follow()
    Pinch.shared.follow()
    Ring.shared.follow()
    Battery.shared.follow()
    Lock.shared.follow()
    if #available(iOS 17.0, *) { PressIntent.sends = Ring.press }
    ducktape_phone_main(documents, caches)
  }
}

/// The battery and power saving, for what the app takes of this phone (`crates/phone/src/shell/spent.rs`): iOS says how
/// full the battery is only while the device is asked to watch it.
final class Battery {
  static let shared = Battery()
  private var observers: [NSObjectProtocol] = []

  func follow() {
    let moves: [NSNotification.Name] = [
      UIApplication.didFinishLaunchingNotification, UIDevice.batteryLevelDidChangeNotification,
      UIDevice.batteryStateDidChangeNotification, .NSProcessInfoPowerStateDidChange,
    ]
    observers = moves.map { move in
      NotificationCenter.default.addObserver(forName: move, object: nil, queue: .main) { _ in Battery.tells() }
    }
  }

  private static func tells() {
    let device = UIDevice.current
    device.isBatteryMonitoringEnabled = true
    guard device.batteryLevel >= 0 else { return }
    let charging = device.batteryState == .charging || device.batteryState == .full
    let saves = ProcessInfo.processInfo.isLowPowerModeEnabled
    ducktape_phone_battery(UInt8((device.batteryLevel * 100).rounded()), charging ? 1 : 0, saves ? 1 : 0)
  }
}

/// Back on iOS (SPEC §7.6): a swipe to the right, as iOS 26's own stacks take it: in from the left edge, over anything,
/// and from anywhere else on the screen when Rust says it begins there (`ducktape_phone_swipe_begins`: something to go
/// back to, nothing over the screen, nothing under the finger that takes a sideways drag itself, the move clearly
/// rightward). At a tab root the same swipe, either way, pages the tabs (Rust says so too). gpui_platform_ios hands the app raw
/// touches and no gesture of the system's, so the launcher puts both pans on gpui's window when it becomes key, the
/// edge's first: the other waits for it to fail, so the edge always wins. Either tells Rust where the finger is (its
/// way across, negative to the left) and how fast it moves while it moves (`ducktape_phone_swipe_drag`, the screen on
/// top follows it), then that it let go (`ducktape_phone_swipe_let_go`: Rust judges Back, or the tab it lands on) or
/// ended (`ducktape_phone_swipe_cancel`). The touches a swipe takes are cancelled for the view under it.
final class Swipe: NSObject, UIGestureRecognizerDelegate {
  static let shared = Swipe()
  private var observer: NSObjectProtocol?

  func follow() {
    observer = NotificationCenter.default.addObserver(
      forName: UIWindow.didBecomeKeyNotification, object: nil, queue: .main
    ) { [weak self] note in
      guard let self, let window = note.object as? UIWindow, window.isOfTheApp,
        !(window.gestureRecognizers ?? []).contains(where: { $0 is UIScreenEdgePanGestureRecognizer })
      else { return }
      let edge = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(self.swiped(_:)))
      edge.edges = .left
      window.addGestureRecognizer(edge)
      let anywhere = RestedPan(target: self, action: #selector(self.swiped(_:)))
      anywhere.maximumNumberOfTouches = 1
      anywhere.delegate = self
      anywhere.require(toFail: edge)
      window.addGestureRecognizer(anywhere)
    }
  }

  /// The swipe from anywhere, as UIKit is about to start it (at the finger's first move of a point or two): where its
  /// finger came down, how fast it moves, how long it rested first, for Rust to judge.
  func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    guard let pan = recognizer as? RestedPan, let view = pan.view, !Swipe.presented(view) else {
      return false
    }
    let at = pan.location(in: view)
    let moved = pan.translation(in: view)
    let moving = pan.velocity(in: view)
    return ducktape_phone_swipe_begins(
      Double(at.x - moved.x), Double(at.y - moved.y), Double(moving.x), Double(moving.y), pan.rested) != 0
  }

  /// A presented controller (a link's Safari view) takes its own swipe; the stack behind stays.
  static func presented(_ view: UIView) -> Bool {
    view.window?.rootViewController?.presentedViewController != nil
  }

  @objc private func swiped(_ pan: UIPanGestureRecognizer) {
    guard let view = pan.view else { return }
    let presented = Swipe.presented(view)
    let x = Double(pan.translation(in: view).x)
    let speed = Double(pan.velocity(in: view).x)
    switch pan.state {
    case .began, .changed:
      if !presented { ducktape_phone_swipe_drag(x, speed) }
    case .ended where !presented:
      ducktape_phone_swipe_drag(x, speed)
      ducktape_phone_swipe_let_go()
    case .ended, .cancelled, .failed:
      ducktape_phone_swipe_cancel()
    default:
      break
    }
  }
}

final class RestedPan: UIPanGestureRecognizer {
  private static let wanders = UILongPressGestureRecognizer().allowableMovement
  private var down: (at: CGPoint, time: TimeInterval)?
  private var left = false
  private(set) var rested: TimeInterval = 0

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    if down == nil, let touch = touches.first { down = (touch.location(in: nil), touch.timestamp) }
    super.touchesBegan(touches, with: event)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
    if let down, !left, let touch = touches.first {
      for made in event.coalescedTouches(for: touch) ?? [touch] where !left {
        let at = made.location(in: nil)
        rested = made.timestamp - down.time
        left = hypot(at.x - down.at.x, at.y - down.at.y) > RestedPan.wanders
      }
    }
    super.touchesMoved(touches, with: event)
  }

  override func reset() {
    super.reset()
    (down, left, rested) = (nil, false, 0)
  }
}

/// Two fingers that part or close: gpui_ios follows the first finger alone, so UIKit's own recognizer reads them, only
/// where Rust says something under them hears a pinch (`ducktape_phone_pinch_begins`). The touches it takes are cancelled
/// for the view under it, as a swipe's are.
final class Pinch: NSObject, UIGestureRecognizerDelegate {
  static let shared = Pinch()
  private var observer: NSObjectProtocol?

  func follow() {
    observer = NotificationCenter.default.addObserver(
      forName: UIWindow.didBecomeKeyNotification, object: nil, queue: .main
    ) { [weak self] note in
      guard let self, let window = note.object as? UIWindow, window.isOfTheApp,
        !(window.gestureRecognizers ?? []).contains(where: { $0 is UIPinchGestureRecognizer })
      else { return }
      let pinch = UIPinchGestureRecognizer(target: self, action: #selector(self.pinched(_:)))
      pinch.delegate = self
      window.addGestureRecognizer(pinch)
    }
  }

  func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    guard let view = recognizer.view, !Swipe.presented(view) else { return false }
    let at = recognizer.location(in: view)
    return ducktape_phone_pinch_begins(Double(at.x), Double(at.y)) != 0
  }

  @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
    guard let view = pinch.view else { return }
    let at = pinch.location(in: view)
    let delta = Double(pinch.scale) - 1
    pinch.scale = 1
    let phase: UInt8
    switch pinch.state {
    case .began: phase = 0
    case .changed: phase = 1
    case .ended: phase = 2
    default: phase = 3
    }
    ducktape_phone_pinch(Double(at.x), Double(at.y), delta, phase)
  }
}

/// What a push says, shown. A push carries one sealed letter, which Rust opens (`crates/wake`, `Woken`), and each ends
/// here as one of three things.
///
/// A ring comes by PushKit and becomes CallKit's incoming call, reported before anything else: iOS ends an app that
/// takes a VoIP push and reports no call, so who calls is in the letter and no network is asked first. It rings until it
/// is answered or declined here, or over: its own network says so, followed while it rings
/// (`ducktape_phone_ring_follow`), or, where that network cannot be followed, a push does. An answer opens what the
/// network gives as the ring's (`ducktape_phone_ring_answered`). Decline is this phone's alone (huddle SPEC D11):
/// nothing is sent. Made when UIKit finishes launching, which is also when a push that launched the app is delivered.
/// An answered call is CallKit's until the call's voice I/O goes (`ducktape_phone_call_voice`, the host's `av::voice`
/// made with the first call piece and gone with the last: Leave, or the call over), or until Rust says it did not open
/// (`ducktape_phone_call_failed`): then it is reported ended. The audio session is the host's own (it activates it for
/// the voice and lets it go after); CallKit's activation of the same session (`didActivate`) is only logged, and a voice
/// opened before CallKit's activation lands is retried by the host. A call with no voice (another program's video-only
/// call) never ends by this route: a CallKit ring is a voice call. Hanging up from CallKit's own screen leaves the ring
/// (`ducktape_phone_ring_left`): what that means is the program's, as an answer is; a decline opens nothing. A call that
/// comes while one answered here is CallKit's is reported and ended at once, missed (busy).
///
/// An end comes by a background push to the regular remote-notification token (kind `apns`), which gpui_platform_ios's app
/// delegate hands Rust, and Rust hands on (`ducktape_phone_over`): the ring it names stops, or the notice it names
/// leaves the list and the widgets. An app the person force-quit gets no background push.
///
/// A notice comes to the same token as an alert, worded by the `Wake` extension on its way, a message with its sender's
/// face and picture. A tap on it opens its `link`, and one that takes an answer takes it typed there (`reply`). Every
/// one the OS shows goes to Rust for the Notifications tab (`ducktape_phone_notice`, its payload as JSON
/// and when the OS showed it): those still in the OS's list at launch and each time the app comes to the front, one
/// opened from the list (before its link), and one that comes while the app is in front. One the person swiped away
/// before the app came to the front is not in the list: what the program's notifier here posts when it runs again is
/// what the tab gets of it.
///
/// While the app is in front a notice is the OS's own banner all the same, once: this phone runs the notifiers of the
/// chain in hand, and what they post Rust raises as a banner of this phone's own (`ducktape_phone_banner`, a push's
/// payload), drawn by what its push would say (`Message`); a push for that chain then shows nothing, and one for another
/// chain shows (Rust answers which). The notifiers leave alone what the person is looking at, which a push cannot know.
/// As the person leaves the app or comes back to it the push and the banner of one notice can both come, in either
/// order, and only the first rings: Rust raises no banner for a push that came (`Teller` in `crates/phone/src/os.rs`),
/// and a push that comes after a banner takes its place in the list without a sound (`Woken.replaces`, the `Wake`
/// extension's).
final class Ring: NSObject, PKPushRegistryDelegate, CXProviderDelegate, UNUserNotificationCenterDelegate {
  static let shared = Ring()
  private var observer: NSObjectProtocol?
  private var foreground: NSObjectProtocol?
  private var behind: NSObjectProtocol?
  private var registry: PKPushRegistry?
  /// Made on first use, which is `start`, after launch.
  private lazy var provider: CXProvider = {
    let configuration = CXProviderConfiguration()
    configuration.supportsVideo = true
    configuration.maximumCallGroups = 1
    configuration.maximumCallsPerCallGroup = 1
    configuration.supportedHandleTypes = [.generic]
    configuration.includesCallsInRecents = false
    return CXProvider(configuration: configuration)
  }()
  /// The rings (`Woken`'s ids) ringing, by CallKit's id.
  private var ringing: [UUID: String] = [:]
  /// The ring answered here, CallKit's until the call's voice goes (`voice`).
  private var answered: (call: UUID, id: String)?
  /// The debug entry's taps (`test`), made with the provider.
  private lazy var calls = CXCallController()
  private static var replies: [String: Reply] = [:]

  private struct Reply {
    let notice: UNNotificationContent
    let typed: String
    var awake: UIBackgroundTaskIdentifier
  }

  func follow() {
    // before launch ends: a tap that launched the app is handed to the delegate set by then
    UNUserNotificationCenter.current().delegate = self
    observer = NotificationCenter.default.addObserver(
      forName: UIApplication.didFinishLaunchingNotification, object: nil, queue: .main
    ) { [weak self] _ in self?.start() }
    foreground = NotificationCenter.default.addObserver(
      forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main
    ) { [weak self] _ in
      Ring.alerts()
      self?.delivered()
    }
    behind = NotificationCenter.default.addObserver(
      forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
    ) { _ in HomeScreen.reads() }
  }

  private func start() {
    provider.setDelegate(self, queue: nil)
    // the controller before any call, so its observer sees them all
    _ = calls
    // after the provider: a push waiting for the app is delivered as soon as the registry wants it
    let registry = PKPushRegistry(queue: .main)
    registry.delegate = self
    registry.desiredPushTypes = [.voIP]
    self.registry = registry
    // the regular token, which ends and notices are pushed to; an end (silent) needs no permission, a notice shows only
    // once the person allows alerts (iOS asks once)
    UIApplication.shared.registerForRemoteNotifications()
    Ring.alerts()
    Ring.categories()
    if #available(iOS 16.2, *) { Cards.follow() }
    if let mode = ProcessInfo.processInfo.environment["DUCKTAPE_RING_TEST"] { test(mode) }
    delivered()
  }

  static func categories() {
    let reply = Spoken.says("reply")
    UNUserNotificationCenter.current().setNotificationCategories([
      UNNotificationCategory(
        identifier: Woken.answerable,
        actions: [
          UNTextInputNotificationAction(
            identifier: Woken.reply, title: reply, options: [.authenticationRequired],
            textInputButtonTitle: Spoken.says("send"), textInputPlaceholder: reply)
        ], intentIdentifiers: ["INSendMessageIntent"], options: []),
    ])
  }

  /// iOS asks the person for this app's alerts, once ever and over whatever they look at, so when is Rust's to say
  /// (`allow`); what they said goes back to it.
  private static func ask() {
    UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { allowed, error in
      NSLog("ducktape ring: alerts \(allowed ? "allowed" : "not allowed")\(error.map { ": \($0)" } ?? "")")
      alerts()
    }
  }

  /// Whether the person lets this app's alerts show, to Rust (`ducktape_phone_alerts`).
  private static func alerts() {
    UNUserNotificationCenter.current().getNotificationSettings { settings in
      switch settings.authorizationStatus {
      case .notDetermined: ducktape_phone_alerts(0)
      case .denied: ducktape_phone_alerts(2)
      default: ducktape_phone_alerts(1)
      }
    }
  }

  /// The person has an account now, or pressed for this app's notices: asked, or, since iOS asks once, on to the app's page
  /// in Settings.
  static func allow() {
    UNUserNotificationCenter.current().getNotificationSettings { settings in
      if settings.authorizationStatus == .notDetermined { return ask() }
      DispatchQueue.main.async {
        guard let page = URL(string: UIApplication.openSettingsURLString) else { return }
        UIApplication.shared.open(page)
      }
    }
  }

  /// The notices still in the OS's list, each to Rust as the OS showed it, oldest first. One that was over before it
  /// could be read stands there only because iOS shows something for every push: it goes.
  private func delivered() {
    let center = UNUserNotificationCenter.current()
    center.getDeliveredNotifications { notices in
      let (over, standing) = notices.reduce(into: ([UNNotification](), [UNNotification]())) {
        if $1.request.content.userInfo["kind"] as? String == "over" { $0.0.append($1) } else { $0.1.append($1) }
      }
      center.removeDeliveredNotifications(withIdentifiers: over.map { $0.request.identifier })
      let oldest = standing.sorted { $0.date < $1.date }
      DispatchQueue.main.async { oldest.forEach { Ring.hand($0, front: false, opened: false) } }
    }
  }

  /// Every notice whose payload `gone` picks out of the OS's list, then `done`. Any thread.
  static func takeDown(_ gone: @escaping ([AnyHashable: Any]) -> Bool, done: @escaping () -> Void = {}) {
    let center = UNUserNotificationCenter.current()
    center.getDeliveredNotifications { delivered in
      let going = delivered.filter { gone($0.request.content.userInfo) }
      center.removeDeliveredNotifications(withIdentifiers: going.map { $0.request.identifier })
      done()
    }
  }

  /// `chain`'s notices under any of `tags`, or in a group any of them names: read or cleared in the app, or seen by
  /// their program there.
  static func withdraw(_ chain: String, _ tags: Set<String>) {
    let named = { (it: Any?) in (it as? String).map(tags.contains) ?? false }
    takeDown { $0["chain"] as? String == chain && (named($0["tag"]) || named($0["group"])) }
  }

  /// `notice` to Rust (`ducktape_phone_notice`), its payload as JSON; one that is no program's notice (no carrier's
  /// `kind: notice`) is let go there. Whether the OS shows one that came in front.
  @discardableResult
  static func hand(_ notice: UNNotification, front: Bool, opened: Bool) -> Bool {
    let payload = notice.request.content.userInfo
    guard JSONSerialization.isValidJSONObject(payload),
      let data = try? JSONSerialization.data(withJSONObject: payload),
      let json = String(data: data, encoding: .utf8)
    else { return false }
    return ducktape_phone_notice(json, notice.date.timeIntervalSince1970, front ? 1 : 0, opened ? 1 : 0) != 0
  }

  private static func reply(_ response: UNNotificationResponse) {
    let notice = response.notification.request.content
    let typed = (response as? UNTextInputNotificationResponse)?.userText ?? ""
    guard let id = notice.userInfo["id"] as? String, !typed.isEmpty else { return }
    replies[id] = Reply(notice: notice, typed: typed, awake: .invalid)
    replies[id]?.awake = UIApplication.shared.beginBackgroundTask(withName: "ducktape reply") { rests(id) }
    ducktape_phone_send(id, typed, Woken.languages)
  }

  private static func rests(_ id: String) {
    guard let awake = replies[id]?.awake else { return }
    replies[id]?.awake = .invalid
    UIApplication.shared.endBackgroundTask(awake)
  }

  static func sent(_ id: String, _ unsent: (title: String, why: String)?) {
    guard let reply = replies[id] else { return }
    let over = {
      rests(id)
      replies[id] = nil
    }
    guard let unsent else { return over() }
    let content = UNMutableNotificationContent()
    content.title = unsent.title
    content.body = "\(reply.typed)\n\(unsent.why)"
    content.userInfo = reply.notice.userInfo
    content.threadIdentifier = reply.notice.threadIdentifier
    content.categoryIdentifier = reply.notice.categoryIdentifier
    content.sound = Message.quack
    UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: id, content: content, trigger: nil)) {
      if let error = $0 { NSLog("ducktape ring: a reply not sent was not said: \(error)") }
      DispatchQueue.main.async(execute: over)
    }
  }

  /// Sends what a widget's button does, and has the widgets read again. Where it was not sent a notice says so, for there
  /// is no window to say it in.
  @available(iOS 17.0, *)
  static func press(_ press: PressIntent) async {
    let (says, chain, program, op) = (press.says, press.chain, press.program, press.op)
    let unsent: Data? = await withCheckedContinuation { heard in
      DispatchQueue.global(qos: .userInitiated).async {
        let said = ducktape_phone_press(chain, program, op, Woken.languages)
        defer { ducktape_phone_text_free(said) }
        heard.resume(returning: said.map { Data(String(cString: $0).utf8) })
      }
    }
    if let unsent, let said = try? JSONDecoder().decode([String: String].self, from: unsent) {
      let content = UNMutableNotificationContent()
      content.title = said["title"] ?? ""
      content.body = "\(says)\n\(said["why"] ?? "")"
      content.sound = Message.quack
      let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
      do { try await UNUserNotificationCenter.current().add(request) } catch { NSLog("ducktape widgets: a press not sent was not said: \(error)") }
    }
    HomeScreen.reads()
  }

  /// This phone's own banner of a program's notice (Rust's, the app in front), drawn as its push is (`Message`) and with
  /// a payload like that one's, so a tap on it is a pushed one's (`didReceive`) and it is taken down as one (`withdraw`,
  /// `over`); stacked with its group's and under the payload's id (`Notice::os_id`), so the same notice raised again
  /// replaces it.
  static func banner(_ payload: [String: Any]) {
    let message = Message(banner: payload)
    message.tellSystem()
    let id = payload["id"] as? String ?? UUID().uuidString
    let request = UNNotificationRequest(identifier: id, content: message.saying(), trigger: nil)
    UNUserNotificationCenter.current().add(request) {
      if let error = $0 { NSLog("ducktape ring: a banner did not go up: \(error)") }
    }
  }

  /// What a push that could not be read says now that it was (Rust's `os::show`), in the place of its first words and
  /// without a sound; nothing where the person has taken those out of the list.
  static func again(_ message: Message) {
    guard let id = message.id else { return }
    let center = UNUserNotificationCenter.current()
    center.getDeliveredNotifications { delivered in
      let standing = delivered.filter { $0.request.content.userInfo["id"] as? String == id }
      guard !standing.isEmpty else { return }
      center.removeDeliveredNotifications(withIdentifiers: standing.map { $0.request.identifier })
      if message.isOver { return }
      message.tellSystem()
      center.add(UNNotificationRequest(identifier: id, content: message.saying(), trigger: nil)) {
        if let error = $0 { NSLog("ducktape ring: a notice read again did not go up: \(error)") }
      }
    }
  }

  /// CallKit's id for the ring `id`: the same ring, the same call, whichever push names it.
  static func call(_ id: String) -> UUID {
    NSUUID(uuidBytes: Array(Insecure.MD5.hash(data: Data(id.utf8)))) as UUID
  }

  func pushRegistry(_ registry: PKPushRegistry, didUpdate credentials: PKPushCredentials, for type: PKPushType) {
    let token = credentials.token.map { String(format: "%02x", $0) }.joined()
    ducktape_phone_push_token("voip", token)
  }

  func pushRegistry(_ registry: PKPushRegistry, didInvalidatePushTokenFor type: PKPushType) {
    ducktape_phone_push_token("voip", "")
  }

  func pushRegistry(
    _ registry: PKPushRegistry, didReceiveIncomingPushWith payload: PKPushPayload, for type: PKPushType,
    completion: @escaping () -> Void
  ) {
    let carried = payload.dictionaryPayload["wake"] as? String ?? ""
    ring(Woken.answered(ducktape_phone_wake(carried, Woken.languages), free: ducktape_phone_text_free), completion: completion)
  }

  /// What a VoIP push `said` reported as an incoming call, then rung until it is over; one that is no ring (its end
  /// overtook it, or it does not open) is reported and ended at once, since every VoIP push must report a call.
  func ring(_ said: Woken?, completion: @escaping () -> Void = {}) {
    let id = said?.id ?? ""
    let call = Ring.call(id)
    let update = CXCallUpdate()
    update.remoteHandle = CXHandle(type: .generic, value: said?.title ?? "")
    // CallKit has no line for the network a call came from, so the caller's name carries it
    update.localizedCallerName = said.map { $0.network.isEmpty ? $0.title : "\($0.title) (\($0.network))" }
    update.hasVideo = true
    let rings = said?.kind == "ring"
    // kept before CallKit hears of it: an Answer may come before the report's answer does
    let fresh = ringing[call] == nil
    if rings { ringing[call] = id }
    provider.reportNewIncomingCall(with: call, update: update) { error in
      // CallKit answers on a queue of its own; the calls are kept on the main one
      DispatchQueue.main.async {
        defer { completion() }
        if let error {
          // a call under this id rings already, or the person's Do Not Disturb refused it
          NSLog("ducktape ring: CallKit did not take the call: \(error)")
          if fresh { self.ringing.removeValue(forKey: call) }
          return
        }
        guard rings else { return self.provider.reportCall(with: call, endedAt: nil, reason: .remoteEnded) }
        // one call at a time here, as the provider says: a second call taken with End & Accept would end the first
        // from CallKit's screen (left there, then its voice gone), and the voice's end names no call, so it would end
        // the new one in CallKit too; it is missed instead (busy)
        if self.answered != nil {
          self.ended(call, .unanswered)
          return
        }
        NSLog("ducktape ring: \(id) rings")
        ducktape_phone_ring_follow(id)
      }
    }
  }

  /// The ring or the notice `id` is over (Rust: its network said so, or a push did): a ring stops, if it still rings (one
  /// answered here is CallKit's until its voice goes); a notice leaves the list, and so does this phone's own banner of
  /// it, which `tag` names where that is what was shown. Main thread.
  func over(_ id: String, _ tag: String) {
    if ended(Ring.call(id), .remoteEnded) { return NSLog("ducktape ring: \(id) over") }
    HomeScreen.reads()
    // a push is answered as this returns and iOS may suspend the app then: held awake until the list is read
    var awake = UIBackgroundTaskIdentifier.invalid
    awake = UIApplication.shared.beginBackgroundTask(withName: "ducktape over") {
      UIApplication.shared.endBackgroundTask(awake)
    }
    let chain = String(id.prefix(upTo: id.lastIndex(of: "/") ?? id.startIndex))
    Ring.takeDown {
      $0["id"] as? String == id
        || (!tag.isEmpty && $0["chain"] as? String == chain && $0["tag"] as? String == tag)
    } done: {
      UIApplication.shared.endBackgroundTask(awake)
    }
  }

  /// The ring under `call` rings here no more, ended for `reason`; whether it rang.
  @discardableResult
  private func ended(_ call: UUID, _ reason: CXCallEndedReason) -> Bool {
    guard let id = ringing.removeValue(forKey: call) else { return false }
    ducktape_phone_ring_settled(id)
    provider.reportCall(with: call, endedAt: nil, reason: reason)
    return true
  }

  /// The ring `id`, answered here, did not open (Rust said why on the screen): CallKit's call ends.
  func failed(_ id: String) {
    guard let answered, answered.id == id else { return }
    self.answered = nil
    provider.reportCall(with: answered.call, endedAt: nil, reason: .failed)
  }

  /// A notice tapped: its row read, and what it leads to opened, both by Rust (a dismissal opens nothing).
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    switch response.actionIdentifier {
    case UNNotificationDefaultActionIdentifier:
      Ring.hand(response.notification, front: false, opened: true)
    case Woken.reply:
      Ring.reply(response)
    default:
      break
    }
    completionHandler()
  }

  /// A notice while the app is in front. This phone's own banner (no push's): shown. A push read again (`again`): in the
  /// list alone, its first words having shown, and to Rust as one standing there, and so is a push in the place of this
  /// phone's own banner. Any other push: to Rust, and shown unless this phone banners it itself (the app in front by
  /// Rust's lifecycle, on the push's chain: the notifiers it runs).
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    let shown: UNNotificationPresentationOptions = [.banner, .list, .sound]
    let content = notification.request.content
    let isPush = notification.request.trigger is UNPushNotificationTrigger
    let hasRung = isPush ? content.userInfo[Woken.replaces] != nil : content.sound == nil
    if hasRung {
      Ring.hand(notification, front: false, opened: false)
      return completionHandler([.list])
    }
    guard isPush else { return completionHandler(shown) }
    completionHandler(Ring.hand(notification, front: true, opened: false) ? shown : [])
  }

  /// The call's voice I/O made (`alive`) or gone: with it goes the call answered here, if one is CallKit's. An end
  /// the app makes is asked of CallKit as the person's own hang-up would be (`CXEndCallAction` through the
  /// controller), with `answered` cleared first, so the action's handler takes it as one made here; a call CallKit
  /// no longer has refuses the action, and is reported ended instead.
  func voice(_ alive: Bool) {
    guard !alive, let call = answered?.call else { return }
    answered = nil
    NSLog("ducktape ring: \(call) over, its voice gone")
    calls.request(CXTransaction(action: CXEndCallAction(call: call))) { error in
      guard error != nil else { return }
      DispatchQueue.main.async { self.provider.reportCall(with: call, endedAt: nil, reason: .remoteEnded) }
    }
  }

  func providerDidReset(_ provider: CXProvider) {
    NSLog("ducktape ring: CallKit reset, \(ringing.count) ringing calls dropped")
    ringing.values.forEach { ducktape_phone_ring_settled($0) }
    ringing.removeAll()
    answered = nil
  }

  /// Answered: what answers the ring opens, and it rings no more.
  func provider(_ provider: CXProvider, perform action: CXAnswerCallAction) {
    guard let id = ringing.removeValue(forKey: action.callUUID) else { return action.fail() }
    ducktape_phone_ring_settled(id)
    ducktape_phone_ring_answered(id)
    answered = (action.callUUID, id)
    action.fulfill()
  }

  /// Declined while ringing: this phone's alone (SPEC D11), nothing opens. Hung up in CallKit's own screen while
  /// answered: the ring is left, so its program hears the end (an end the app made itself cleared `answered` first,
  /// `voice`).
  func provider(_ provider: CXProvider, perform action: CXEndCallAction) {
    NSLog("ducktape ring: \(action.callUUID) ended here")
    if let id = ringing.removeValue(forKey: action.callUUID) { ducktape_phone_ring_settled(id) }
    if let answered, answered.call == action.callUUID {
      self.answered = nil
      ducktape_phone_ring_left(answered.id)
    }
    action.fulfill()
  }

  /// CallKit's audio session, up once a call is answered and down when it ends: the voice the host plays and records
  /// opens on it.
  func provider(_ provider: CXProvider, didActivate audioSession: AVAudioSession) {
    ducktape_phone_call_audio(1)
  }

  func provider(_ provider: CXProvider, didDeactivate audioSession: AVAudioSession) {
    ducktape_phone_call_audio(0)
  }

  /// A debug launch's `DUCKTAPE_RING_TEST` (`SIMCTL_CHILD_DUCKTAPE_RING_TEST=answer xcrun simctl launch ...`, or the
  /// scheme's environment): a sample call 2 s after launch through a push's own path once it is opened; `answer` or
  /// `decline` then act on it 3 s later through CallKit's own actions, as the person's tap does, so the flow runs without
  /// APNs and without a finger. No network rang it, so an answer is told to the person as one that did not open. Any
  /// other value only rings.
  private func test(_ mode: String) {
    let said = Woken(kind: "ring", id: "test/1", chain: "test", title: "Ring test")
    let call = Ring.call(said.id)
    let action: CXAction? =
      switch mode {
      case "answer": CXAnswerCallAction(call: call)
      case "decline": CXEndCallAction(call: call)
      default: nil
      }
    DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
      self.ring(said)
      guard let action else { return }
      DispatchQueue.main.asyncAfter(deadline: .now() + 3) {
        let known = self.calls.callObserver.calls.map { "\($0.uuid) answered \($0.hasConnected)" }
        NSLog("ducktape ring test: \(mode) \(call), CallKit has \(known)")
        self.calls.request(CXTransaction(action: action)) { error in
          NSLog("ducktape ring test: \(mode): \(error.map { "\($0)" } ?? "requested")")
        }
      }
    }
  }
}

/// The call's voice I/O made (1) or gone (0), from Rust (`crates/av`'s voice, any thread): the ring's answered call
/// follows it.
@_cdecl("ducktape_phone_call_voice")
public func ducktapePhoneCallVoice(_ active: UInt8) {
  DispatchQueue.main.async { Ring.shared.voice(active != 0) }
}

/// The launcher's own words, in the language the app speaks: Rust's (`crates/phone/src/os/launcher.rs`), by their names.
enum Spoken {
  static var words: [String: String] = [:]

  static func says(_ name: String) -> String { words[name] ?? name }
}

/// The launcher's words in the language the app speaks, from Rust (`OsServices::speaks`): a JSON object. Any thread; on
/// the main one, as `ducktape_phone_main` tells them first, they stand before this returns.
@_cdecl("ducktape_phone_speaks")
public func ducktapePhoneSpeaks(_ words: UnsafePointer<CChar>) {
  let words = (try? JSONDecoder().decode([String: String].self, from: Data(String(cString: words).utf8))) ?? [:]
  if Thread.isMainThread { Spoken.words = words }
  DispatchQueue.main.async {
    Spoken.words = words
    Ring.categories()
  }
}

/// `chain`'s notices under any of `tags` (a JSON array) out of the OS's list (Rust: their rows read or cleared, or their
/// programs saw them), this phone's own banners with them. Any thread.
@_cdecl("ducktape_phone_withdraw_notices")
public func ducktapePhoneWithdrawNotices(_ chain: UnsafePointer<CChar>, _ tags: UnsafePointer<CChar>) {
  guard let tags = try? JSONDecoder().decode(Set<String>.self, from: Data(String(cString: tags).utf8)) else { return }
  Ring.withdraw(String(cString: chain), tags)
}

/// The ring or the notice `id` is over (Rust: its network said so, or a push did); `tag` this phone's own banner of it,
/// "" where it raised none. On the main thread it is done before this returns, so a push is not answered first.
@_cdecl("ducktape_phone_over")
public func ducktapePhoneOver(_ id: UnsafePointer<CChar>, _ tag: UnsafePointer<CChar>) {
  let (id, tag) = (String(cString: id), String(cString: tag))
  if Thread.isMainThread { return Ring.shared.over(id, tag) }
  DispatchQueue.main.async { Ring.shared.over(id, tag) }
}

/// The ring `id`, answered here, did not open. Any thread.
@_cdecl("ducktape_phone_call_failed")
public func ducktapePhoneCallFailed(_ id: UnsafePointer<CChar>) {
  let id = String(cString: id)
  DispatchQueue.main.async { Ring.shared.failed(id) }
}

/// A push no handler could read, read now (Rust's `os::show`), as `crates/wake`'s `Message` in JSON. Any thread.
@_cdecl("ducktape_phone_show")
public func ducktapePhoneShow(_ json: UnsafePointer<CChar>) {
  Ring.again(Message(again: String(cString: json)))
}

/// The folder a notice's pictures are drawn from (`Pictured.folder`), for Rust to keep them in. Freed by the caller. Any
/// thread.
@_cdecl("ducktape_phone_pictured")
public func ducktapePhonePictured() -> UnsafeMutablePointer<CChar>? { strdup(Pictured.folder.path) }

@_cdecl("ducktape_phone_sent")
public func ducktapePhoneSent(
  _ id: UnsafePointer<CChar>, _ title: UnsafePointer<CChar>?, _ why: UnsafePointer<CChar>?
) {
  let id = String(cString: id)
  let unsent = title.map { (String(cString: $0), why.map { String(cString: $0) } ?? "") }
  DispatchQueue.main.async { Ring.sent(id, unsent) }
}

/// The person has an account now, or pressed for this app's notices (Rust's `os::allow_notices`). Any thread.
@_cdecl("ducktape_phone_allow_notices")
public func ducktapePhoneAllowNotices() {
  Ring.allow()
}

/// This phone's own banner from Rust (`Banners::post`), its payload as JSON; 1 when it was handed to the OS. Any
/// thread.
@_cdecl("ducktape_phone_banner")
public func ducktapePhoneBanner(_ json: UnsafePointer<CChar>) -> UInt8 {
  let data = Data(bytes: json, count: strlen(json))
  guard let payload = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
    NSLog("ducktape ring: a banner's payload was not a JSON object")
    return 0
  }
  Ring.banner(payload)
  return 1
}

/// Where the key under `alias` is kept, for Rust (`crates/phone/src/key/ios.rs`): `sealed` set to 1 or 0, `level`
/// to the store's word as a C string from `strdup` the caller frees. Null when done; else what went wrong, from
/// `strdup`, which the caller frees. The Expo build answered this to JS (`DeviceKeyModule.storage`); the store
/// itself is its file as it is.
@_cdecl("ducktape_device_key_storage")
public func ducktapeDeviceKeyStorage(
  _ alias: UnsafePointer<CChar>, _ sealed: UnsafeMutablePointer<UInt8>,
  _ level: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>
) -> UnsafeMutablePointer<CChar>? {
  do {
    let kept = try DeviceKeyStore.storage(String(cString: alias))
    guard let isSealed = kept["sealed"] as? Bool, let word = kept["level"] as? String
    else { return strdup("The key store answered no storage for \(String(cString: alias)).") }
    sealed.pointee = isSealed ? 1 : 0
    level.pointee = strdup(word)
    return nil
  } catch {
    return strdup(error.localizedDescription)
  }
}


/// Says that what it is tied to was let go by all who held it.
private final class LetGo {
  private static var key = 0
  private let told: () -> Void

  private init(_ told: @escaping () -> Void) { self.told = told }

  deinit { told() }

  static func of(_ held: AnyObject, _ told: @escaping () -> Void) {
    objc_setAssociatedObject(held, &key, LetGo(told), .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
}

/// Native file selection, sharing and serialized preview presentation.
final class Files: NSObject, PHPickerViewControllerDelegate, UIDocumentPickerDelegate, QLPreviewControllerDataSource,
  QLPreviewControllerDelegate
{
  static let shared = Files()
  /// Those that wait for what is on its way out.
  private static var waiting: [UIViewController] = []
  private static weak var toldToGoWhileComingUp: UIViewController?
  /// The pick out, until its files are chosen.
  private var picking: UInt64?
  private var keeping: (ticket: UInt64, urls: [URL])?
  private var pendingKeeps: [() -> Void] = []

  /// The controller on top of the app's own window: where a dialog is presented.
  static func top() -> UIViewController? {
    var top = UIWindow.ofTheApp?.rootViewController
    while let shown = top?.presentedViewController { top = shown }
    return top
  }

  /// Shows `controller` on top of the app. iOS holds what it shows, and nobody else may, so `gone` runs once it is off
  /// the screen, however it went, and also where iOS never showed it: who asked answers there what is still open.
  static func show(_ controller: UIViewController, centred: Bool = false, gone: @escaping () -> Void) {
    LetGo.of(controller) { DispatchQueue.main.async(execute: gone) }
    present(controller, centred: centred)
  }

  /// Once nothing on top is on its way out: until then iOS shows none, and tells only its log.
  private static func present(_ controller: UIViewController, centred: Bool) {
    guard let top = Files.top() else { return }
    let turn = { [weak controller] in
      guard let controller, takeBack(controller) else { return }
      present(controller, centred: centred)
    }
    let leaving = leaves(top) ? top.transitionCoordinator : nil
    if let leaving, leaving.animate(alongsideTransition: nil, completion: { _ in DispatchQueue.main.async(execute: turn) }) {
      waiting.append(controller)
      return
    }
    if centred { Files.centred(controller, over: top) }
    top.present(controller, animated: true)
  }

  /// Has one that still waits come up no more; whether it did wait.
  @discardableResult
  static func takeBack(_ controller: UIViewController) -> Bool {
    guard let at = waiting.firstIndex(of: controller) else { return false }
    waiting.remove(at: at)
    return true
  }

  static func takeOff(_ controller: UIViewController) {
    guard !takeBack(controller) else { return }
    let dismissedAgainItTakesDownWhatItStoodOver = leaves(controller)
    guard !dismissedAgainItTakesDownWhatItStoodOver else { return }
    if controller.isBeingPresented { toldToGoWhileComingUp = controller }
    controller.presentingViewController?.dismiss(animated: false)
  }

  static func leaves(_ controller: UIViewController) -> Bool {
    controller.isBeingDismissed || controller === toldToGoWhileComingUp
  }

  /// An iPad shows a sheet as a popover: from the middle of the screen, with no arrow.
  private static func centred(_ controller: UIViewController, over top: UIViewController) {
    guard let popover = controller.popoverPresentationController else { return }
    popover.sourceView = top.view
    popover.sourceRect = CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 0, height: 0)
    popover.permittedArrowDirections = []
  }

  /// A copy of `url` in a folder of its own under Caches/picked, named `name` (with `url`'s extension when `name` has
  /// none), else as `url` is.
  private static func copy(_ url: URL, named name: String?) throws -> String {
    let files = FileManager.default
    let folder = files.urls(for: .cachesDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("picked").appendingPathComponent(UUID().uuidString)
    try files.createDirectory(at: folder, withIntermediateDirectories: true)
    var file = name.map { ($0 as NSString).lastPathComponent } ?? url.lastPathComponent
    if file.isEmpty { file = url.lastPathComponent }
    if (file as NSString).pathExtension.isEmpty && !url.pathExtension.isEmpty { file += "." + url.pathExtension }
    let copy = folder.appendingPathComponent(file)
    try files.copyItem(at: url, to: copy)
    return copy.path
  }

  func pick(multiple: Bool, ticket: UInt64) {
    answer(nil)
    guard Files.top() != nil else {
      return Files.failed(ticket, Spoken.says("no_window_to_pick_files_in"))
    }
    picking = ticket
    let gone = { if self.picking == ticket { self.answer(nil) } }
    var chose = false
    let choose = { (picker: UIViewController) in
      chose = true
      Files.show(picker, gone: gone)
    }
    let sheet = UIAlertController(title: nil, message: nil, preferredStyle: .actionSheet)
    sheet.addAction(
      UIAlertAction(title: Spoken.says("photo_library"), style: .default) { _ in
        var config = PHPickerConfiguration()
        config.selectionLimit = multiple ? 0 : 1
        let picker = PHPickerViewController(configuration: config)
        picker.delegate = self
        choose(picker)
      })
    sheet.addAction(
      UIAlertAction(title: Spoken.says("files"), style: .default) { _ in
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
        picker.allowsMultipleSelection = multiple
        picker.delegate = self
        choose(picker)
      })
    sheet.addAction(UIAlertAction(title: Spoken.says("cancel"), style: .cancel))
    // iOS 27 shows an action sheet with no Cancel row, and a tap outside it runs no action
    Files.show(sheet, centred: true) { if !chose { gone() } }
  }

  /// The pick out answered: the copies' paths, or nil for cancelled.
  private func answer(_ paths: [String]?) {
    guard let ticket = picking else { return }
    picking = nil
    Files.picked(ticket, paths)
  }

  private static func picked(_ ticket: UInt64, _ paths: [String]?) {
    guard let paths else {
      ducktape_phone_picked(ticket, nil, nil)
      return
    }
    let data = (try? JSONSerialization.data(withJSONObject: paths)) ?? Data("[]".utf8)
    (String(data: data, encoding: .utf8) ?? "[]").withCString { ducktape_phone_picked(ticket, $0, nil) }
  }

  /// The pick failed: `why`, in the OS's words.
  private static func failed(_ ticket: UInt64, _ why: String) {
    why.withCString { ducktape_phone_picked(ticket, nil, $0) }
  }

  func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
    picker.dismiss(animated: true)
    if results.isEmpty { return answer(nil) }
    guard let ticket = picking else { return }
    // chosen: the picker goes while its files are still copied
    picking = nil
    let group = DispatchGroup()
    let lock = NSLock()
    var paths = [String?](repeating: nil, count: results.count)
    var failed: String?
    for (at, result) in results.enumerated() {
      let provider = result.itemProvider
      guard let type = provider.registeredTypeIdentifiers.first else { continue }
      group.enter()
      provider.loadFileRepresentation(forTypeIdentifier: type) { url, error in
        defer { group.leave() }
        // the URL lives only in this callback: copied here
        let copied = Result { () throws -> String in
          guard let url else { throw error ?? CocoaError(.fileReadUnknown) }
          return try Files.copy(url, named: provider.suggestedName)
        }
        lock.lock()
        switch copied {
        case .success(let path): paths[at] = path
        case .failure(let error): failed = error.localizedDescription
        }
        lock.unlock()
      }
    }
    group.notify(queue: .main) {
      if let failed { Files.failed(ticket, failed) } else { Files.picked(ticket, paths.compactMap { $0 }) }
    }
  }

  func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
    guard let ticket = picking else { return }
    picking = nil
    do { Files.picked(ticket, try urls.map { try Files.copy($0, named: nil) }) } catch {
      Files.failed(ticket, error.localizedDescription)
    }
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { answer(nil) }

  func preview(paths: [String], selected: Int, ticket: UInt64) {
    guard paths.indices.contains(selected) else {
      Spoken.says("selected_preview_file_is_absent").withCString { ducktape_phone_kept(ticket, 0, $0) }
      return
    }
    if keeping != nil {
      pendingKeeps.append { self.preview(paths: paths, selected: selected, ticket: ticket) }
      return
    }
    guard ducktape_phone_keep_shows(ticket) != 0 else { return }
    keeping = (ticket, paths.map { URL(fileURLWithPath: $0) })
    let preview = QLPreviewController()
    preview.dataSource = self
    preview.delegate = self
    preview.currentPreviewItemIndex = selected
    preview.modalPresentationStyle = .fullScreen
    Files.show(preview) { self.unshown(ticket, Spoken.says("no_window_to_show_the_files_in")) }
  }

  func keep(path: String, ticket: UInt64) {
    if keeping != nil {
      pendingKeeps.append { self.keep(path: path, ticket: ticket) }
      return
    }
    let url = URL(fileURLWithPath: path)
    guard ducktape_phone_keep_shows(ticket) != 0 else { return }
    keeping = (ticket, [url])
    let share = UIActivityViewController(activityItems: [url], applicationActivities: nil)
    share.completionWithItemsHandler = { _, completed, _, error in self.kept(completed, error?.localizedDescription) }
    Files.show(share, centred: true) { self.unshown(ticket, Spoken.says("no_window_to_show_the_file_in")) }
  }

  /// The keep out went with no answer, as one does that never came up. Left unsaid, it would hold every file asked for
  /// after it.
  private func unshown(_ ticket: UInt64, _ why: String) {
    if keeping?.ticket == ticket { kept(false, why) }
  }

  func share(item: Any) {
    let share = UIActivityViewController(activityItems: [item], applicationActivities: nil)
    // nobody waits to hear what became of it
    Files.show(share, centred: true) {}
  }

  /// The keep out answered: kept, cancelled, or what went wrong.
  private func kept(_ done: Bool, _ error: String?) {
    guard let ticket = keeping?.ticket else { return }
    keeping = nil
    defer {
      while keeping == nil {
        guard !pendingKeeps.isEmpty else { break }
        pendingKeeps.removeFirst()()
      }
    }
    guard let error else { return ducktape_phone_kept(ticket, done ? 1 : 0, nil) }
    error.withCString { ducktape_phone_kept(ticket, 0, $0) }
  }

  func numberOfPreviewItems(in controller: QLPreviewController) -> Int { keeping?.urls.count ?? 0 }

  func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem {
    (keeping?.urls[index] ?? URL(fileURLWithPath: "/")) as NSURL
  }

  /// Quick Look says nothing of what its share button did: shown is kept.
  func previewControllerDidDismiss(_ controller: QLPreviewController) { kept(true, nil) }
}

/// Rust's screen share (`crates/phone/src/os/ios/ffi.rs` `broadcast`, `crates/av/src/broadcast.rs`): a fresh token,
/// written to `token`, and `port`, left for the broadcast extension (`Broadcast/SampleHandler.swift`) on the named
/// pasteboard only this team's apps read; then the system's picker of the extension, opened as its own button would.
/// 0 when no token could be made. Any thread but the main one.
@_cdecl("ducktape_phone_broadcast")
public func ducktapePhoneBroadcast(_ port: UInt16, _ token: UnsafeMutablePointer<UInt8>) -> UInt8 {
  var secret = [UInt8](repeating: 0, count: 16)
  guard SecRandomCopyBytes(kSecRandomDefault, secret.count, &secret) == errSecSuccess else { return 0 }
  let left = DispatchQueue.main.sync {
    Broadcast.pick(secret + [UInt8(port & 0xff), UInt8(port >> 8)])
  }
  guard left else { return 0 }
  for (at, byte) in secret.enumerated() { token[at] = byte }
  return 1
}

enum Broadcast {
  static let board = UIPasteboard.Name("industries.ducktape.mobile.broadcast")
  static let kind = "industries.ducktape.mobile.broadcast.share"
  static var picker: RPSystemBroadcastPickerView?

  static func pick(_ share: [UInt8]) -> Bool {
    guard let window = UIWindow.ofTheApp, window.isKeyWindow,
          window.windowScene?.activationState == .foregroundActive,
          let pasteboard = UIPasteboard(name: board, create: true) else { return false }
    picker?.removeFromSuperview()
    let shown = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
    shown.preferredExtension = "industries.ducktape.mobile.Broadcast"
    shown.showsMicrophoneButton = false
    shown.alpha = 0.01
    window.addSubview(shown)
    picker = shown
    guard let button = shown.subviews.compactMap({ $0 as? UIButton }).first else { return false }
    pasteboard.setData(Data(share), forPasteboardType: kind)
    button.sendActions(for: .allTouchEvents)
    return true
  }
}

/// Rust's pick (`crates/phone/src/os/ios/ffi.rs` `pick`), answered on `ducktape_phone_picked`. Any thread.
@_cdecl("ducktape_phone_pick")
public func ducktapePhonePick(_ multiple: UInt8, _ ticket: UInt64) {
  DispatchQueue.main.async { Files.shared.pick(multiple: multiple != 0, ticket: ticket) }
}

/// Rust's keep of the file at `path` (`ffi.rs` `keep`), answered on `ducktape_phone_kept`. Any thread.
@_cdecl("ducktape_phone_keep")
public func ducktapePhoneKeep(_ path: UnsafePointer<CChar>, _ ticket: UInt64) {
  let path = String(cString: path)
  DispatchQueue.main.async { Files.shared.keep(path: path, ticket: ticket) }
}

/// Rust's `link` to send (`ffi.rs` `share`). Any thread.
@_cdecl("ducktape_phone_share")
public func ducktapePhoneShare(_ link: UnsafePointer<CChar>) {
  let link = String(cString: link)
  DispatchQueue.main.async {
    let item: Any = URL(string: link).map { $0 as Any } ?? link
    Files.shared.share(item: item)
  }
}

@_cdecl("ducktape_phone_share_text")
public func ducktapePhoneShareText(_ bytes: UnsafePointer<UInt8>, _ count: Int) {
  let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
  DispatchQueue.main.async { Files.shared.share(item: text) }
}

@_cdecl("ducktape_phone_preview")
public func ducktapePhonePreview(_ paths: UnsafePointer<CChar>, _ selected: UInt32, _ ticket: UInt64) {
  let json = String(cString: paths)
  DispatchQueue.main.async {
    guard let data = json.data(using: .utf8), let paths = try? JSONDecoder().decode([String].self, from: data) else {
      "The preview paths are not text.".withCString { ducktape_phone_kept(ticket, 0, $0) }
      return
    }
    Files.shared.preview(paths: paths, selected: Int(selected), ticket: ticket)
  }
}
