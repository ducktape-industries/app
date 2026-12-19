import Foundation
import UserNotifications

/// Words a push's wake as the notice it names (`crates/wake-extension`, which reads the records and moves that network's
/// shown mark in WakeStore itself); the push's own placeholder stays when nothing can be worded or the system's time runs out.
final class NotificationService: UNNotificationServiceExtension {
  private let lock = NSLock()
  private var handler: ((UNNotificationContent) -> Void)?
  private var placeholder: UNNotificationContent?

  override func didReceive(
    _ request: UNNotificationRequest, withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    lock.lock()
    handler = contentHandler
    placeholder = request.content
    lock.unlock()
    guard let wake = request.content.userInfo["wake"] as? String else { return finish(nil) }
    DispatchQueue.global(qos: .userInitiated).async {
      self.finish(Self.worded(request.content, wake))
    }
  }

  override func serviceExtensionTimeWillExpire() {
    finish(nil)
  }

  private func finish(_ content: UNNotificationContent?) {
    lock.lock()
    let handler = self.handler
    let shown = content ?? placeholder
    self.handler = nil
    lock.unlock()
    guard let handler, let shown else { return }
    handler(shown)
  }

  private static func worded(_ pushed: UNNotificationContent, _ wake: String) -> UNNotificationContent? {
    guard let text = ducktape_wake_compose(wake) else { return nil }
    defer { ducktape_wake_free(text) }
    guard let shown = try? JSONDecoder().decode(Shown.self, from: Data(String(cString: text).utf8)) else { return nil }
    guard let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return nil }
    content.title = shown.title
    content.body = shown.body
    if let thread = shown.thread { content.threadIdentifier = thread }
    var info = content.userInfo
    if let link = shown.link { info["link"] = link }
    if let tag = shown.tag { info["tag"] = tag }
    content.userInfo = info
    return content
  }
}

/// What `ducktape_wake_compose` answers as JSON: the notice worded.
private struct Shown: Decodable {
  let title: String
  let body: String
  let link: String?
  let tag: String?
  let thread: String?
}
