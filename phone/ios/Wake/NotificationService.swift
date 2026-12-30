import Foundation
import UserNotifications

/// Words a push on its way to the screen (`crates/wake-extension`, which opens its letter with what the app kept in
/// WakeStore). What the letter alone says stands first: the notice's words, but where it had none. Those then come from
/// the notice's own network, as a face not seen here before and a picture do, whichever comes first, so a network that
/// does not answer before the system's time runs out costs the notice only what it had not given.
final class NotificationService: UNNotificationServiceExtension {
  private let lock = NSLock()
  private var handler: ((UNNotificationContent) -> Void)?
  private var message: Message?

  override func didReceive(
    _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    let wake = request.content.userInfo["wake"] as? String ?? ""
    lock.lock()
    handler = contentHandler
    message = Message(nil, over: request.content)
    lock.unlock()
    DispatchQueue.global(qos: .userInitiated).async {
      let opened = Woken.answered(ducktape_wake_opened(wake, Woken.languages), free: ducktape_wake_free)
      self.lock.lock()
      self.message = Message(opened, over: request.content)
      self.lock.unlock()
      let service = Unmanaged.passUnretained(self).toOpaque()
      ducktape_wake_message(
        wake, Woken.languages, Pictured.folder.path,
        { message, service in
          guard let message, let service else { return }
          Unmanaged<NotificationService>.fromOpaque(service).takeUnretainedValue().stands(String(cString: message))
        }, service)
      self.finish()
    }
  }

  override func serviceExtensionTimeWillExpire() {
    finish()
  }

  private func stands(_ json: String) {
    lock.lock()
    var message = self.message
    lock.unlock()
    message?.stands(json)
    lock.lock()
    self.message = message
    lock.unlock()
  }

  private func finish() {
    lock.lock()
    let (handler, message) = (self.handler, self.message)
    self.handler = nil
    lock.unlock()
    guard let handler, let message else { return }
    message.tellSystem()
    HomeScreen.reads()
    let banner = message.id.flatMap(Self.bannered)
    if let banner { Self.takeDown(banner) }
    handler(message.saying(replaces: banner != nil))
  }

  /// The app's own banner of the notice `id`, which rang before the person left the app (`crates/wake`'s `once.rs`).
  private static func bannered(_ id: String) -> String? {
    guard let banner = ducktape_wake_bannered(id) else { return nil }
    defer { ducktape_wake_free(banner) }
    return String(cString: banner)
  }

  /// Waits until iOS has taken it down, which it says nothing of but has done by the next list it answers: iOS may stop
  /// this process as soon as the push is handed over.
  private static func takeDown(_ banner: String) {
    let center = UNUserNotificationCenter.current()
    center.removeDeliveredNotifications(withIdentifiers: [banner])
    let done = DispatchSemaphore(value: 0)
    center.getDeliveredNotifications { _ in done.signal() }
    done.wait()
  }
}
