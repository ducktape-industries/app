import UIKit
import UserNotifications
import UserNotificationsUI

/// A notice that needs the person, expanded (category `attention`): its own answers, the payload's `answers`, as the
/// notice's actions, a typed one with a field. A picked one goes on to the app in the background (`Ring.answer`),
/// which hands the answer to the view its link opens, with the app left where it is.
final class AskViewController: UIViewController, UNNotificationContentExtension {
  func didReceive(_ notification: UNNotification) {
    let answers = notification.request.content.userInfo["answers"] as? [[String: Any]] ?? []
    extensionContext?.notificationActions = answers.compactMap(action)
    preferredContentSize = CGSize(width: view.bounds.width, height: 1)
  }

  func didReceive(
    _ response: UNNotificationResponse,
    completionHandler completion: @escaping (UNNotificationContentExtensionResponseOption) -> Void
  ) {
    completion(.dismissAndForwardAction)
  }

  private func action(_ answer: [String: Any]) -> UNNotificationAction? {
    guard let key = answer["key"] as? String, let label = answer["label"] as? String else { return nil }
    let options: UNNotificationActionOptions = [.authenticationRequired]
    guard answer["typed"] as? Bool == true else {
      return UNNotificationAction(identifier: key, title: label, options: options)
    }
    return UNTextInputNotificationAction(
      identifier: key, title: label, options: options, textInputButtonTitle: "Send", textInputPlaceholder: label)
  }
}
