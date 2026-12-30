import Foundation
import UserNotifications
import WidgetKit

/// What a push says (`crates/wake`'s `Woken`: every field text, empty where there is none), as this app and its `Wake`
/// extension read it from Rust.
struct Woken: Decodable {
  let kind: String
  let id: String
  let chain: String
  let program: String
  let tag: String
  let group: String
  let title: String
  let body: String
  let link: String
  let by: String
  let room: String
  let text: String
  let picture: String
  let answers: String
  let network: String

  /// In a push's payload: it took the place of the app's own banner, which rang.
  static let replaces = "replaces"
  static let answerable = "answerable"
  static let reply = "reply"

  init(kind: String, id: String, chain: String, title: String) {
    self.kind = kind
    self.id = id
    self.chain = chain
    self.title = title
    program = ""
    tag = ""
    group = ""
    body = ""
    link = ""
    by = ""
    room = ""
    text = ""
    picture = ""
    answers = ""
    network = ""
  }

  init?(json: String) {
    guard let said = try? JSONDecoder().decode(Woken.self, from: Data(json.utf8)) else { return nil }
    self = said
  }

  /// Rust's answer `text`, let go with `free` once it is read.
  static func answered(_ text: UnsafeMutablePointer<CChar>?, free: (UnsafeMutablePointer<CChar>?) -> Void) -> Woken? {
    guard let text else { return nil }
    defer { free(text) }
    return Woken(json: String(cString: text))
  }

  /// The reader's languages as Rust takes them: tags, comma apart, the first choice first.
  static var languages: String { Locale.preferredLanguages.joined(separator: ",") }

  /// The stack a notice's payload stands in: its group's on its chain, else its own.
  static func thread(_ payload: [AnyHashable: Any]) -> String {
    let text = { (name: String) -> String in payload[name] as? String ?? "" }
    return "\(text("chain"))/\(text("group").isEmpty ? text("tag") : text("group"))"
  }

  var stack: String { Woken.thread(["chain": chain, "group": group, "tag": tag]) }

  /// `content` made to say this: its words, its stack, and what the app reads of it once it is opened, read or over.
  func dress(_ content: UNMutableNotificationContent) {
    content.title = title
    content.subtitle = network
    content.body = body
    let said = [
      "kind": kind, "id": id, "chain": chain, "program": program, "tag": tag, "group": group, "title": title,
      "body": body, "link": link,
    ]
    content.userInfo.merge(said) { $1 }
    content.threadIdentifier = stack
    if !answers.isEmpty { content.categoryIdentifier = Woken.answerable }
    // over before it could be read: iOS shows something for every push, so this one asks for nobody's attention
    if kind == "over" { Woken.quiets(content) }
  }

  static func quiets(_ content: UNMutableNotificationContent) {
    content.sound = nil
    content.interruptionLevel = .passive
  }
}

/// The panels on the home screen (`Widgets`), read again where what they show can have moved.
enum HomeScreen {
  static func reads() { WidgetCenter.shared.reloadAllTimelines() }
}
