import Foundation
import UserNotifications

/// Words a push on its way to the screen (`crates/wake-extension`, which opens its letter with what the app kept in
/// WakeStore and reads the notice from its own network). The words the letter alone gives stand first, then the notice's
/// own, then who said it and each picture as they come, so a network that does not answer before the system's time runs out costs the
/// notice only what it had not given.
final class NotificationService: UNNotificationServiceExtension {
  private let lock = NSLock()
  private var handler: ((UNNotificationContent) -> Void)?
  private var shown: UNNotificationContent?

  override func didReceive(
    _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    let wake = request.content.userInfo["wake"] as? String ?? ""
    let opened = Woken.answered(ducktape_wake_opened(wake, Woken.languages), free: ducktape_wake_free)
    lock.lock()
    handler = contentHandler
    shown = Message(opened).saying(over: request.content)
    lock.unlock()
    DispatchQueue.global(qos: .userInitiated).async {
      var message = Message(Woken.answered(ducktape_wake_woken(wake, Woken.languages), free: ducktape_wake_free))
      self.stands(message.saying(over: request.content))
      HomeScreen.reads()
      message.readSender()
      self.stands(message.saying(over: request.content))
      message.readFace()
      message.tellSystem()
      self.stands(message.saying(over: request.content))
      message.readPicture()
      self.finish(message.saying(over: request.content))
    }
  }

  override func serviceExtensionTimeWillExpire() {
    finish(nil)
  }

  private func stands(_ content: UNNotificationContent) {
    lock.lock()
    shown = content
    lock.unlock()
  }

  private func finish(_ content: UNNotificationContent?) {
    lock.lock()
    let handler = self.handler
    let shown = content ?? self.shown
    self.handler = nil
    lock.unlock()
    guard let handler, let shown else { return }
    handler(shown)
  }
}
