import Foundation

/// What stands for this phone's accounts at a glance (`crates/wake`'s `Glance`): panels each network's own programs
/// make, read from it with the key this phone reads its notices with, so they are news with the app closed.
struct Glance: Decodable {
  /// Whether this phone is on a network, or could not read which.
  enum Joined: String, Decodable {
    case yes, no, unread
  }

  struct Who: Decodable {
    let name: String
    let picture: String
    let agent: Bool
  }

  struct Row: Decodable {
    let who: Who?
    let text: String
    let mark: String
    let link: String
  }

  struct Panel: Decodable {
    let id: String
    let network: String
    let title: String
    let room: String
    let count: String
    let link: String
    let rows: [Row]
    let earlier: Bool
  }

  static let rows: UInt8 = 3

  let joined: Joined
  let panels: [Panel]

  static var kept: Glance { read(asking: nil) }

  static func now() async -> Glance { await now(asking: "") }

  static func now(for picked: String?, room: String) async -> Glance {
    let shown = picked ?? kept.panel(nil, room: room)?.id
    return await now(asking: shown.map { String($0.prefix { $0 != "/" }) } ?? "")
  }

  private static func now(asking chain: String) async -> Glance {
    await withCheckedContinuation { answered in
      DispatchQueue.global(qos: .userInitiated).async { answered.resume(returning: read(asking: chain)) }
    }
  }

  private static func read(asking chain: String?) -> Glance {
    let unread = Glance(joined: .unread, panels: [])
    guard let text = ducktape_wake_glance(Pictured.folder.path, chain, rows) else { return unread }
    defer { ducktape_wake_free(text) }
    return (try? JSONDecoder().decode(Glance.self, from: Data(String(cString: text).utf8))) ?? unread
  }

  func panel(_ picked: String?, room: String) -> Panel? {
    if let picked { return panels.first { $0.id == picked } }
    return panels.first { $0.room == room } ?? panels.first
  }

  var networks: Int { Set(panels.map(\.network)).count }
}
