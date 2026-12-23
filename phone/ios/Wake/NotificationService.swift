import Foundation
import UserNotifications

/// Words a push on its way to the screen (`crates/wake-extension`, which opens its letter with what the app kept in
/// WakeStore and reads the notice from its own network). The words the letter alone gives stand first, so a notice whose
/// network does not answer before the system's time runs out still says which network it is of.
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
    shown = Self.saying(opened, over: request.content)
    lock.unlock()
    DispatchQueue.global(qos: .userInitiated).async {
      let woken = Woken.answered(ducktape_wake_woken(wake, Woken.languages), free: ducktape_wake_free)
      self.finish(Self.saying(woken, over: request.content))
    }
  }

  override func serviceExtensionTimeWillExpire() {
    finish(nil)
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

  private static func saying(_ said: Woken?, over pushed: UNNotificationContent) -> UNNotificationContent {
    guard let said, let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return pushed }
    said.dress(content)
    return content
  }
}
