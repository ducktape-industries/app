import Intents
import UIKit
import UniformTypeIdentifiers
import UserNotifications

/// What a push says, as iOS draws a message: the sender's face with the app's icon on it, their name, under it the network
/// it came from and the room, and the picture they sent. A notice nobody said, or whose sender is not known yet, keeps its
/// title and body.
struct Message {
  /// `crates/wake`'s `Message`: each picture the name of a file in `Pictured.folder`, empty until it is read.
  private struct Stood: Decodable {
    let said: Woken
    let who: Who?
    let picture: String
  }

  private struct Who: Decodable {
    let name: String
    let picture: String
  }

  private let pushed: UNNotificationContent
  private var said: Woken?
  private var sender: Who?
  private var face: UIImage?
  private var picture: URL?

  /// What is known before its network is asked, `over` what the push came with.
  init(_ said: Woken?, over pushed: UNNotificationContent) {
    self.said = said
    self.pushed = pushed
  }

  /// Takes in the message as Rust says it stands now.
  mutating func stands(_ json: String) {
    guard let stood = try? JSONDecoder().decode(Stood.self, from: Data(json.utf8)) else { return }
    said = stood.said
    sender = stood.who
    if face == nil, let sender { face = Pictured.image(sender.picture, side: 180) }
    if picture == nil { picture = Self.sent(stood.picture) }
  }

  private static func sent(_ name: String) -> URL? {
    guard let jpeg = Pictured.image(name, side: 1200)?.jpegData(compressionQuality: 0.85) else { return nil }
    let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).jpg")
    return (try? jpeg.write(to: file)).map { file }
  }

  func saying() -> UNNotificationContent {
    guard let said, let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return pushed }
    said.dress(content)
    if let picture, let attached = Self.attached(picture) { content.attachments = [attached] }
    guard let sender else { return content }
    if !said.text.isEmpty { content.body = said.text }
    // the name of a message's group is the one line iOS draws under its sender: a subtitle is not shown there
    let place = [said.network, said.room].filter { !$0.isEmpty }.joined(separator: " · ")
    return (try? content.updating(from: intent(said, sender, place))) ?? content
  }

  func tellSystem() {
    guard let said, let sender else { return }
    let heard = INInteraction(intent: intent(said, sender, said.room), response: nil)
    heard.direction = .incoming
    heard.groupIdentifier = said.chain
    heard.donate(completion: nil)
  }

  private static func attached(_ picture: URL) -> UNNotificationAttachment? {
    try? UNNotificationAttachment(
      identifier: "picture", url: picture, options: [UNNotificationAttachmentOptionsTypeHintKey: UTType.jpeg.identifier])
  }

  private func intent(_ said: Woken, _ who: Who, _ group: String) -> INSendMessageIntent {
    let image = face?.pngData().map(INImage.init(imageData:))
    let sender = INPerson(
      personHandle: INPersonHandle(value: "\(said.chain)/\(said.by)", type: .unknown), nameComponents: nil,
      displayName: who.name, image: image, contactIdentifier: nil, customIdentifier: nil)
    let sent = INSendMessageIntent(
      recipients: nil, outgoingMessageType: .outgoingMessageText, content: nil,
      speakableGroupName: group.isEmpty ? nil : INSpeakableString(spokenPhrase: group),
      conversationIdentifier: said.stack, serviceName: nil, sender: sender, attachments: nil)
    if !group.isEmpty {
      let to = INSendMessageIntentDonationMetadata()
      to.recipientCount = 2
      sent.donationMetadata = to
    }
    return sent
  }
}
