import ActivityKit
import Foundation

/// The Live Activity of what waits on you: one per account and network, started, updated and ended by pushd's pushes
/// (`WaitingOnYou` in crates/pushd/src/push.rs), showing the network, how many asks wait, and the oldest one's words,
/// link and picks.
@available(iOS 16.1, *)
struct DeskAttributes: ActivityAttributes {
  var network: String
  var chain: String

  init(from decoder: Decoder) throws {
    let attributes = try decoder.container(keyedBy: CodingKeys.self)
    network = try attributes.decodeIfPresent(String.self, forKey: .network) ?? ""
    chain = try attributes.decodeIfPresent(String.self, forKey: .chain) ?? ""
  }

  struct ContentState: Codable, Hashable {
    var count: Int
    var title: String
    var body: String
    var link: String
    var program: String
    var tag: String
    var picks: [Pick]

    init(from decoder: Decoder) throws {
      let state = try decoder.container(keyedBy: CodingKeys.self)
      count = try state.decode(Int.self, forKey: .count)
      title = try state.decode(String.self, forKey: .title)
      body = try state.decode(String.self, forKey: .body)
      link = try state.decode(String.self, forKey: .link)
      program = try state.decodeIfPresent(String.self, forKey: .program) ?? ""
      tag = try state.decodeIfPresent(String.self, forKey: .tag) ?? ""
      picks = try state.decodeIfPresent([Pick].self, forKey: .picks) ?? []
    }
  }

  /// An answer of the oldest notice that takes no words: a button.
  struct Pick: Codable, Hashable {
    var key: String
    var label: String
  }
}

@available(iOS 16.1, *)
extension DeskAttributes {
  func notice(_ state: ContentState) -> String {
    let payload: [String: Any] = [
      "kind": "notice", "chain": chain, "program": state.program, "tag": state.tag, "title": state.title,
      "body": state.body, "link": state.link,
    ]
    guard let data = try? JSONSerialization.data(withJSONObject: payload) else { return "" }
    return String(data: data, encoding: .utf8) ?? ""
  }
}
