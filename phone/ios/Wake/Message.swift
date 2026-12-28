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
    if picture == nil { picture = Self.kept(stood.picture) }
  }

  private static func kept(_ name: String) -> URL? {
    guard let jpeg = Pictured.image(name, side: 1200)?.jpegData(compressionQuality: 0.85) else { return nil }
    let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).jpg")
    return (try? jpeg.write(to: file)).map { file }
  }

  func saying() -> UNNotificationContent {
    guard let said, let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return pushed }
    said.dress(content)
    if let picture, let attached = Self.attached(picture) { content.attachments = [attached] }
    guard let sent = self.sent(in: place) else { return content }
    if !said.text.isEmpty { content.body = said.text }
    return (try? content.updating(from: sent)) ?? content
  }

  func tellSystem() {
    guard let said, let sent = self.sent(in: said.room) else { return }
    let heard = INInteraction(intent: sent, response: nil)
    heard.direction = .incoming
    heard.groupIdentifier = said.chain
    heard.donate(completion: nil)
  }

  private static func attached(_ picture: URL) -> UNNotificationAttachment? {
    try? UNNotificationAttachment(
      identifier: "picture", url: picture, options: [UNNotificationAttachmentOptionsTypeHintKey: UTType.jpeg.identifier])
  }

  /// The line under the sender. iOS draws one there alone, the name of a message's group: a subtitle is not shown.
  var place: String {
    [said?.network, said?.room].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
  }

  /// The message as iOS is told of it, none while nobody is known to have said it. One in a `group` is drawn with the
  /// group's picture and never with its sender's, so the face is handed as both.
  func sent(in group: String) -> INSendMessageIntent? {
    guard let said, let who = self.sender else { return nil }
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
      if let image { sent.setImage(image, forParameterNamed: \.speakableGroupName) }
    }
    return sent
  }
}
