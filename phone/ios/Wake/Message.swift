import Intents
import UIKit
import UniformTypeIdentifiers
import UserNotifications

/// What a push says, as iOS draws a message: the sender's face with the app's icon on it, their name, the room under it
/// and the picture they sent. A notice nobody said, or whose sender is not known yet, keeps its title and body.
struct Message {
  private struct Who: Decodable {
    let name: String
    let face: String
  }

  private let said: Woken?
  private var sender: Who?
  private var face: UIImage?
  private var picture: URL?

  init(_ said: Woken?) {
    self.said = said
  }

  mutating func readSender() {
    guard let said, !said.by.isEmpty, let text = ducktape_wake_who(said.chain, said.by) else { return }
    defer { ducktape_wake_free(text) }
    sender = try? JSONDecoder().decode(Who.self, from: Data(String(cString: text).utf8))
  }

  mutating func readFace() {
    guard let said, let sender, let name = Self.read(sender.face, said.chain) else { return }
    face = Pictured.image(name, side: 180)
  }

  mutating func readPicture() {
    guard let said, let name = Self.read(said.picture, said.chain),
      let jpeg = Pictured.image(name, side: 1200)?.jpegData(compressionQuality: 0.85)
    else { return }
    let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).jpg")
    picture = (try? jpeg.write(to: file)).map { file }
  }

  private static func read(_ spelled: String, _ chain: String) -> String? {
    guard !spelled.isEmpty, let name = ducktape_wake_picture(chain, spelled, Pictured.folder.path) else { return nil }
    defer { ducktape_wake_free(name) }
    return String(cString: name)
  }

  func saying(over pushed: UNNotificationContent) -> UNNotificationContent {
    guard let said, let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return pushed }
    said.dress(content)
    if let picture, let attached = Self.attached(picture) { content.attachments = [attached] }
    guard let sender else { return content }
    if !said.text.isEmpty { content.body = said.text }
    return (try? content.updating(from: intent(said, sender))) ?? content
  }

  func tellSystem() {
    guard let said, let sender else { return }
    let heard = INInteraction(intent: intent(said, sender), response: nil)
    heard.direction = .incoming
    heard.groupIdentifier = said.chain
    heard.donate(completion: nil)
  }

  private static func attached(_ picture: URL) -> UNNotificationAttachment? {
    try? UNNotificationAttachment(
      identifier: "picture", url: picture, options: [UNNotificationAttachmentOptionsTypeHintKey: UTType.jpeg.identifier])
  }

  private func intent(_ said: Woken, _ who: Who) -> INSendMessageIntent {
    let image = face?.pngData().map(INImage.init(imageData:))
    let sender = INPerson(
      personHandle: INPersonHandle(value: "\(said.chain)/\(said.by)", type: .unknown), nameComponents: nil,
      displayName: who.name, image: image, contactIdentifier: nil, customIdentifier: nil)
    let sent = INSendMessageIntent(
      recipients: nil, outgoingMessageType: .outgoingMessageText, content: nil,
      speakableGroupName: said.room.isEmpty ? nil : INSpeakableString(spokenPhrase: said.room),
      conversationIdentifier: said.stack, serviceName: nil, sender: sender, attachments: nil)
    if !said.room.isEmpty {
      let to = INSendMessageIntentDonationMetadata()
      to.recipientCount = 2
      sent.donationMetadata = to
    }
    return sent
  }
}
