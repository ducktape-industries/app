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

  /// What a press on a row does: an op its own program takes, in the words its button says.
  struct Press: Decodable, Hashable {
    let says: String
    let chain: String
    let program: String
    let op: String
  }

  struct Row: Decodable {
    let who: Who?
    /// Said beside their name: the room they wrote in, or how many more of theirs there are.
    let aside: String
    let text: String
    let line: String
    let at: Double?
    let mark: String
    let link: String
    let press: Press?
    /// What a widget of this row alone is read by (`Followed`), "" where it says nothing of how far along it is.
    let follows: String
  }

  /// What a panel is for, as `crates/wake` says it; "" for one that says none.
  enum About: String {
    case asks, unread, work, levels
  }

  struct Panel: Decodable {
    let id: String
    let network: String
    let title: String
    let room: String
    let about: String
    let count: String
    let link: String
    let rows: [Row]
    /// Its program's own look, by the size it is for.
    let drawn: [String: Drawn]
    let earlier: Bool

    var kind: About? { About(rawValue: about) }
  }

  /// As many as the largest widget has room for, so one read serves every size.
  private static let rows: UInt8 = 8

  let joined: Joined
  let panels: [Panel]
  /// What all the networks have for one use, as one panel, its `id` the use's name.
  let uses: [Panel]
  let highlight: Drawn.Ink.Own?

  /// The reader's, as Rust takes them: tags, comma apart, the first choice first.
  static var languages: String { Locale.preferredLanguages.joined(separator: ",") }

  static var kept: Glance { read(asking: nil) }

  /// With the network `chain` asked now, or every one.
  static func now(asking chain: String = "") async -> Glance { await Reads.shared.glance(chain) }

  fileprivate static func read(asking chain: String?) -> Glance {
    let unread = Glance(joined: .unread, panels: [], uses: [], highlight: nil)
    guard let text = ducktape_wake_glance(Pictured.folder.path, chain, rows, languages) else { return unread }
    return said(text) ?? unread
  }

  /// `text` as `crates/wake-extension` answered it, let go here.
  static func said<T: Decodable>(_ text: UnsafeMutablePointer<CChar>) -> T? {
    defer { ducktape_wake_free(text) }
    return try? JSONDecoder().decode(T.self, from: Data(String(cString: text).utf8))
  }

  var networks: Int { Set(panels.map(\.network)).count }

  /// The rows a widget may keep to, each once.
  var things: [(row: Row, network: String)] {
    var had: Set<String> = []
    let all = panels.flatMap { panel in panel.rows.map { (row: $0, network: panel.network) } }
    return all.filter { !$0.row.follows.isEmpty && had.insert($0.row.follows).inserted }
  }
}

/// Every widget is read again at once after each push, so those that ask the same share a read: the next one, for one
/// under way may have begun before what they are read again for.
private actor Reads {
  static let shared = Reads()

  private var last: [String: Task<Glance, Never>] = [:]
  private var next: [String: Task<Glance, Never>] = [:]

  func glance(_ chain: String) async -> Glance {
    if let next = next[chain] { return await next.value }
    let before = last[chain]
    let read = Task {
      _ = await before?.value
      begins(chain)
      return await Aside.run { Glance.read(asking: chain) }
    }
    next[chain] = read
    return await read.value
  }

  private func begins(_ chain: String) { last[chain] = next.removeValue(forKey: chain) }
}

/// Work that waits for a network, on a thread of its own.
enum Aside {
  static func run<T>(_ work: @escaping () -> T) async -> T {
    await withCheckedContinuation { answered in
      DispatchQueue.global(qos: .userInitiated).async { answered.resume(returning: work()) }
    }
  }
}
