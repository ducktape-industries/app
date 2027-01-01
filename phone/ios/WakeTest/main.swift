// `make -C phone ios-wake-test`: what iOS is told of a notice (`Wake/Message.swift`), over Mac Catalyst's Intents.
// The sender's face goes on a message. A network's logo is an attachment, not a sender. Check what file we hand over:
// a Mac's confined test process is refused every attachment, even a PNG. What iOS draws shows on a phone or simulator.
import Intents
import UIKit
import UserNotifications

func expect(_ holds: Bool, _ what: String) {
  if holds { return }
  FileHandle.standardError.write(Data("not so: \(what)\n".utf8))
  exit(1)
}

let face = "face-\(UUID().uuidString)"
let file = Pictured.folder.appendingPathComponent(face)
let side = CGSize(width: 8, height: 8)
let drawn = UIGraphicsImageRenderer(size: side).pngData { $0.fill(CGRect(origin: .zero, size: side)) }
try drawn.write(to: file)

func stood(network: String, room: String, who: [String: Any]?, picture: String = "", logo: String = "") -> [String: Any] {
  var said = [
    "kind": "notice", "id": "far-1/7", "chain": "far-1", "program": "chat", "tag": "chat/message/7", "group": "chat/dm",
    "title": "chief", "body": "chief: hello", "link": "", "by": "21", "room": "", "text": "hello", "picture": "",
    "answers": "", "network": "",
  ]
  if who == nil, !logo.isEmpty {
    said["by"] = ""
    said["text"] = ""
    said["title"] = "밤사이 백업"
    said["body"] = "어젯밤 백업이 끝났습니다."
  }
  said["network"] = network
  said["room"] = room
  return ["said": said, "who": who ?? NSNull(), "picture": picture, "logo": logo]
}

func message(network: String, room: String, who: [String: Any]?, picture: String = "", logo: String = "") throws -> Message {
  let stood = stood(network: network, room: room, who: who, picture: picture, logo: logo)
  let json = try JSONSerialization.data(withJSONObject: stood)
  var message = Message(nil, over: UNNotificationContent())
  message.stands(String(decoding: json, as: UTF8.self))
  return message
}

let chief: [String: Any] = ["name": "chief", "picture": face]
for (network, room, place) in [
  ("", "", ""), ("far", "", "far"), ("", "design", "design"), ("far", "design", "far · design"),
] {
  let message = try message(network: network, room: room, who: chief)
  expect(message.place == place, "\"\(place)\" stands under the sender")
  guard let sent = message.sent(in: message.place) else {
    expect(false, "a message somebody said is told as one")
    continue
  }
  expect(sent.sender?.displayName == "chief", "the sender is named")
  expect(sent.speakableGroupName?.spokenPhrase ?? "" == place, "\"\(place)\" is the group's name")
  let picture = place.isEmpty ? sent.sender?.image : sent.image(forParameterNamed: \.speakableGroupName)
  expect(picture != nil, "under \"\(place)\" the face is drawn")
}

let unpictured = try message(network: "far", room: "", who: ["name": "chief", "picture": ""])
expect(unpictured.sent(in: "far")?.image(forParameterNamed: \.speakableGroupName) == nil, "no face is made up")
let unsaid = try message(network: "far", room: "", who: nil)
expect(unsaid.sent(in: "far") == nil, "a notice nobody said is no message")
expect(unsaid.saying().body == "chief: hello", "and keeps its title and body")
expect(unsaid.saying().userInfo[Woken.replaces] == nil, "one no banner told rings")
let told = unsaid.saying(replaces: true)
expect(told.sound == nil && told.interruptionLevel == .passive, "one the app's own banner told makes no sound")
expect(told.userInfo[Woken.replaces] != nil && told.body == "chief: hello", "and stands in that banner's place with its words")

// A network is never a sender, even with a logo. Its notice keeps the words and priority it came with.
let logo = drawn.base64EncodedString()
func handed(_ message: Message) throws -> Data? {
  guard let (file, type) = message.handed() else { return nil }
  expect(type as String == "public.png", "the system is told the picture's type")
  let bytes = try Data(contentsOf: file)
  try FileManager.default.removeItem(at: file)
  return bytes
}
for network in ["", "far"] {
  let worn = try message(network: network, room: "", who: nil, logo: logo)
  expect(worn.sent(in: worn.place) == nil, "a network's notice is no communication notification")
  let shown = worn.saying()
  expect(shown.title == "밤사이 백업" && shown.subtitle == network, "title and network stand once each")
  expect(shown.body == "어젯밤 백업이 끝났습니다.", "the body stands")
  expect(shown.interruptionLevel == unsaid.saying().interruptionLevel, "the logo changes no priority")
  let quiet = worn.saying(replaces: true)
  expect(quiet.sound == nil && quiet.interruptionLevel == .passive, "a replacement stays quiet")
  expect(try handed(worn) == drawn, "the logo goes to iOS as a PNG")
}
for missing in ["", "no logo", Data("not a picture".utf8).base64EncodedString()] {
  let unread = try message(network: "far", room: "", who: nil, logo: missing)
  expect(unread.handed() == nil && !unread.saying().body.isEmpty, "a missing or bad logo costs nothing else")
}
let faceless = try message(network: "far", room: "", who: ["name": "chief", "picture": ""], logo: logo)
expect(faceless.handed() == nil, "a logo never stands in for a missing face")

// one notice, raised by the app itself and by its push
func looks(_ message: Message) -> [String] {
  let (shown, sent) = (message.saying(), message.sent(in: message.place))
  let face = sent?.image(forParameterNamed: \.speakableGroupName) != nil
  return [
    shown.title, shown.subtitle, shown.body, shown.threadIdentifier, shown.categoryIdentifier,
    sent?.sender?.displayName ?? "nobody", sent?.speakableGroupName?.spokenPhrase ?? "", face ? "a face" : "no face",
  ]
}

let filed: [String: Any] = [
  "kind": "notice", "id": "hashed", "chain": "far-1", "program": "chat", "tag": "chat/message/7", "group": "chat/dm",
  "title": "chief", "network": "far", "body": "chief: hello", "link": "", "until": 0, "change": 7, "attention": true,
]
for (who, logo) in [(chief, ""), (nil, ""), (nil, logo)] {
  let payload = stood(network: "far", room: "design", who: who, logo: logo)
  let banner = Message(banner: filed.merging(["drawn": payload]) { $1 })
  let pushed = try message(network: "far", room: "design", who: who, logo: logo)
  expect(looks(banner) == looks(pushed), "the app's own banner looks as its push does: \(looks(banner)), \(looks(pushed))")
  let shown = banner.saying()
  expect(shown.sound != nil && shown.interruptionLevel == .timeSensitive, "it rings, past Focus where it needs the person")
  let info = shown.userInfo
  expect(info["id"] as? String == "far-1/7" && info["change"] as? Int == 7, "it is found as its push is")
  expect(info["drawn"] == nil && JSONSerialization.isValidJSONObject(info), "and hands Rust its payload alone")
  let json = String(decoding: try JSONSerialization.data(withJSONObject: payload), as: UTF8.self)
  let again = Message(again: json)
  for notice in [banner, pushed, again] {
    expect(try handed(notice) == (logo.isEmpty ? nil : drawn), "the three give iOS the same picture")
  }
  expect(looks(again) == looks(pushed) && again.saying().sound == nil, "read again it looks the same and makes no sound")
}
let untold = Message(banner: filed)
expect(untold.sent(in: "far") == nil && untold.saying().body == "chief: hello", "one no network told keeps its words")

let sent = "sent-\(UUID().uuidString)"
let kept = Pictured.folder.appendingPathComponent(sent)
try drawn.write(to: kept)
let other = UIGraphicsImageRenderer(size: side).pngData { _ in }.base64EncodedString()
let withPicture = try message(network: "far", room: "", who: nil, picture: sent, logo: other)
for time in ["first", "second"] {
  expect(try handed(withPicture) == drawn, "the \(time) notice hands iOS the file sent, not the logo")
}
try Data("no picture".utf8).write(to: kept)
for lacking in [sent, "gone"] {
  let lacking = try message(network: "far", room: "", who: nil, picture: lacking)
  expect(lacking.handed() == nil, "what is no picture is not handed over")
  let words = lacking.saying()
  expect(words.body == "chief: hello" && words.attachments.isEmpty, "with no picture to draw its words stand")
}
try FileManager.default.removeItem(at: kept)
try FileManager.default.removeItem(at: file)
print("ok")
