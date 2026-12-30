// `make -C phone ios-wake-test`: a push as iOS is told of it (`Wake/Message.swift`), over Mac Catalyst's Intents. Whatever
// line stands under the sender, the one picture iOS draws the message with is the sender's face. A picture that was sent
// goes to iOS as the file it is, and no picture costs a notice its words. Whether iOS draws it shows in a simulator or on a
// phone: a Mac's confined test process is refused every picture, a png with its name too.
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

func message(network: String, room: String, who: [String: Any]?, picture: String = "") throws -> Message {
  var said = [
    "kind": "notice", "id": "far-1/7", "chain": "far-1", "program": "chat", "tag": "chat/message/7", "group": "chat/dm",
    "title": "chief", "body": "chief: hello", "link": "", "by": "21", "room": "", "text": "hello", "picture": "",
    "answers": "", "network": "",
  ]
  said["network"] = network
  said["room"] = room
  let stood: [String: Any] = ["said": said, "who": who ?? NSNull(), "picture": picture]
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

let sent = "sent-\(UUID().uuidString)"
let kept = Pictured.folder.appendingPathComponent(sent)
try drawn.write(to: kept)
for time in ["first", "second"] {
  guard let (copy, type) = Message.handed(sent) else {
    expect(false, "the \(time) notice with a picture hands iOS one")
    continue
  }
  let handed = try Data(contentsOf: copy)
  expect(handed == drawn && type as String == "public.png", "the \(time) notice hands iOS the file that was sent, as it is")
  try FileManager.default.removeItem(at: copy)
}
try Data("no picture".utf8).write(to: kept)
for lacking in [sent, "gone"] {
  expect(Message.handed(lacking) == nil, "what is no picture is not handed over")
  let words = try message(network: "far", room: "", who: nil, picture: lacking).saying()
  expect(words.body == "chief: hello" && words.attachments.isEmpty, "with no picture to draw its words stand")
}
try FileManager.default.removeItem(at: kept)
try FileManager.default.removeItem(at: file)
print("ok")
