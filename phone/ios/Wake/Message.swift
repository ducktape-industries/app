import ImageIO
import Intents
import UIKit
import UserNotifications

/// What a notice says, as iOS draws a message: the sender's face with the app's icon on it, their name, under it the
/// network it came from and the room, and the picture they sent. A notice nobody said, or whose sender is not known yet,
/// keeps its title and body. All that iOS shows of a notice goes by this, whichever side raises it, so that one notice
/// looks the same from both: a push (`NotificationService`), the app's own banner and a push read again (`App.swift`'s
/// `Ring`).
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
  private var picture = ""

  /// What is known before its network is asked, `over` what the push came with.
  init(_ said: Woken?, over pushed: UNNotificationContent) {
    self.said = said
    self.pushed = pushed
  }

  /// The app's own banner of a notice, `payload` as Rust hands it over (`crates/phone`'s `banner_payload`). What its push
  /// would say is under `drawn`, where Rust read that. The rest is the banner's `userInfo`, by which a press opens it and
  /// a read or an end takes it down as they do a push, and without `drawn` its words too.
  init(banner payload: [String: Any]) {
    var payload = payload
    let drawn = payload.removeValue(forKey: "drawn")
    let content = UNMutableNotificationContent()
    content.title = payload["title"] as? String ?? ""
    content.subtitle = payload["network"] as? String ?? ""
    content.body = payload["body"] as? String ?? ""
    content.threadIdentifier = Woken.thread(payload)
    if payload["attention"] as? Bool == true {
      content.interruptionLevel = .timeSensitive
      content.relevanceScore = 1
    }
    content.sound = Message.quack
    content.userInfo = payload
    self.init(nil, over: content)
    if let drawn, let json = try? JSONSerialization.data(withJSONObject: drawn) { stands(json) }
  }

  /// A push that no handler could read, read by the app since (`json` as `stands` takes it): without a sound.
  init(again json: String) {
    self.init(nil, over: UNMutableNotificationContent())
    stands(json)
  }

  static let quack = UNNotificationSound(named: UNNotificationSoundName(rawValue: "quack.wav"))

  /// Takes in the message as Rust says it stands now.
  mutating func stands(_ json: String) { stands(Data(json.utf8)) }

  private mutating func stands(_ json: Data) {
    guard let stood = try? JSONDecoder().decode(Stood.self, from: json) else { return }
    said = stood.said
    sender = stood.who
    if face == nil, let sender { face = Pictured.image(sender.picture, side: 180) }
    picture = stood.picture
  }

  /// `Woken`'s, once the push was opened.
  var id: String? { said?.id }
  var isOver: Bool { said?.kind == "over" }

  /// `replaces` the app's own banner of the same notice, which rang: it then stands in the list alone.
  func saying(replaces: Bool = false) -> UNNotificationContent {
    guard let said, let content = pushed.mutableCopy() as? UNMutableNotificationContent else { return pushed }
    said.dress(content)
    if replaces {
      Woken.quiets(content)
      content.userInfo[Woken.replaces] = true
    }
    if let attached = Self.attached(picture) { content.attachments = [attached] }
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

  /// The picture as iOS takes it, none of one iOS does not draw: a webp, say.
  private static func attached(_ name: String) -> UNNotificationAttachment? {
    guard let (file, type) = handed(name) else { return nil }
    let options = [UNNotificationAttachmentOptionsTypeHintKey: type]
    guard let attached = try? UNNotificationAttachment(identifier: "picture", url: file, options: options) else {
      try? FileManager.default.removeItem(at: file)
      return nil
    }
    return attached
  }

  /// The very file that was sent and what kind of picture it is, for iOS to read and draw. Never read here: iOS ends an
  /// extension that takes more than 24 MB and shows the push as it came, its words lost, and a screenshot read here takes
  /// most of that. iOS takes the file it is given away, so it is given a copy.
  static func handed(_ name: String) -> (file: URL, type: CFString)? {
    let kept = Pictured.folder.appendingPathComponent(name)
    guard !name.isEmpty, let source = CGImageSourceCreateWithURL(kept as CFURL, nil), let type = CGImageSourceGetType(source)
    else { return nil }
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    guard (try? FileManager.default.copyItem(at: kept, to: file)) != nil else { return nil }
    return (file, type)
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
