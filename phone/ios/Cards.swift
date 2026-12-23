import ActivityKit
import UIKit

/// The cards of the lock screen and the Dynamic Island (`crates/phone/src/os/ios/cards.rs`). ActivityKit's own list is what is
/// up, over launches too, and each card carries all Rust needs of it again.
@available(iOS 16.2, *)
enum Cards {
  typealias Card = Activity<CardAttributes>
  typealias Shown = CardAttributes.ContentState

  private static var up: [Card] {
    Card.activities.filter { $0.activityState == .active || $0.activityState == .stale }
  }

  /// Hears the cards an earlier launch put up.
  static func follow() {
    for card in up {
      ends(card) {}
      Task { for await _ in card.pushTokenUpdates { ducktape_phone_cards_moved(1) } }
    }
  }

  static func listed() -> String {
    let cards = up.map { ["id": $0.id, "card": $0.attributes.card, "token": $0.pushToken.map(hex) ?? ""] }
    return (try? JSONEncoder().encode(cards)).map { String(decoding: $0, as: UTF8.self) } ?? "[]"
  }

  static func raise(_ card: String, face: String, _ shown: Shown, most: Int, ticket: UInt64) {
    let raised: Card
    do {
      let attributes = attributes(card, face: face, most: most)
      raised = try Card.request(attributes: attributes, content: content(shown), pushType: .token)
    } catch {
      return ducktape_phone_card_up(ticket, nil, nil, error.localizedDescription)
    }
    ducktape_phone_cards_moved(0)
    ends(raised) { ducktape_phone_card_up(ticket, nil, nil, nil) }
    Task {
      var known = false
      for await token in raised.pushTokenUpdates {
        if known { ducktape_phone_cards_moved(1) } else { ducktape_phone_card_up(ticket, raised.id, hex(token), nil) }
        known = true
      }
    }
  }

  static func show(_ id: String, _ shown: Shown) {
    guard let card = up.first(where: { $0.id == id }) else { return }
    Task { await card.update(content(shown)) }
  }

  /// Takes a card down, showing `last` for `stays` seconds first where it says something last.
  static func lower(_ id: String, _ last: Shown?, stays: UInt64) {
    guard let card = up.first(where: { $0.id == id }) else { return }
    Task {
      guard let last else { return await card.end(nil, dismissalPolicy: .immediate) }
      await card.end(content(last), dismissalPolicy: .after(Date(timeIntervalSinceNow: Double(stays))))
    }
  }

  private static func content(_ shown: Shown) -> ActivityContent<Shown> { ActivityContent(state: shown, staleDate: nil) }

  private static func hex(_ token: Data) -> String { token.map { String(format: "%02x", $0) }.joined() }

  /// Says once that `card` is down, by its own end or by the person's hand.
  private static func ends(_ card: Card, _ down: @escaping () -> Void) {
    Task {
      for await state in card.activityStateUpdates where state == .ended || state == .dismissed {
        down()
        return ducktape_phone_cards_moved(1)
      }
    }
  }

  /// The card with the face in the file at `path`, as good a JPEG as fits: ActivityKit takes 4 KB of what a card carries and
  /// what it shows together, and it shows `most` bytes of words at most.
  private static func attributes(_ card: String, face path: String, most: Int) -> CardAttributes {
    let bare = CardAttributes(card: card, face: Data())
    let room = 4096 - spelled(Shown(at: .max, wake: String(repeating: "A", count: most)))
    guard !path.isEmpty, let face = Pictured.image(at: URL(fileURLWithPath: path), side: 256) else { return bare }
    for side in [96.0, 72, 48] {
      for quality in [0.8, 0.6, 0.4] {
        guard let jpeg = square(face, side).jpegData(compressionQuality: quality) else { continue }
        let drawn = CardAttributes(card: card, face: jpeg)
        if spelled(drawn) <= room { return drawn }
      }
    }
    return bare
  }

  private static func spelled<Said: Encodable>(_ said: Said) -> Int { (try? JSONEncoder().encode(said))?.count ?? 4096 }

  /// `face` filling a square on white, for a JPEG has no clear part.
  private static func square(_ face: UIImage, _ side: Double) -> UIImage {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.opaque = true
    let whole = CGRect(x: 0, y: 0, width: side, height: side)
    return UIGraphicsImageRenderer(bounds: whole, format: format).image { drawing in
      UIColor.white.setFill()
      drawing.fill(whole)
      let grown = side / min(face.size.width, face.size.height)
      let (width, height) = (face.size.width * grown, face.size.height * grown)
      face.draw(in: CGRect(x: (side - width) / 2, y: (side - height) / 2, width: width, height: height))
    }
  }
}

/// Whether this phone's iOS keeps cards. Any thread, as each below.
@_cdecl("ducktape_phone_cards_kept")
public func ducktapePhoneCardsKept() -> UInt8 {
  guard #available(iOS 16.2, *) else { return 0 }
  return 1
}

/// Whether the person lets this app put cards up.
@_cdecl("ducktape_phone_cards_allowed")
public func ducktapePhoneCardsAllowed() -> UInt8 {
  guard #available(iOS 16.2, *) else { return 0 }
  return ActivityAuthorizationInfo().areActivitiesEnabled ? 1 : 0
}

/// The cards that are up, as JSON: each one's id, what Rust kept with it, and the token that reaches it, "" until iOS gives
/// one. Freed by the caller; null where this iOS keeps none.
@_cdecl("ducktape_phone_cards")
public func ducktapePhoneCards() -> UnsafeMutablePointer<CChar>? {
  guard #available(iOS 16.2, *) else { return nil }
  return strdup(Cards.listed())
}

/// Puts a card up, which shows `most` bytes of words at most; `ducktape_phone_card_up` answers `ticket`.
@_cdecl("ducktape_phone_card_raise")
public func ducktapePhoneCardRaise(
  _ card: UnsafePointer<CChar>, _ face: UnsafePointer<CChar>, _ at: UInt32, _ words: UnsafePointer<CChar>,
  _ most: Int, _ ticket: UInt64
) {
  guard #available(iOS 16.2, *) else { return ducktape_phone_card_up(ticket, nil, nil, nil) }
  let shown = CardAttributes.ContentState(at: at, wake: String(cString: words))
  Cards.raise(String(cString: card), face: String(cString: face), shown, most: most, ticket: ticket)
}

@_cdecl("ducktape_phone_card_show")
public func ducktapePhoneCardShow(_ id: UnsafePointer<CChar>, _ at: UInt32, _ words: UnsafePointer<CChar>) {
  guard #available(iOS 16.2, *) else { return }
  Cards.show(String(cString: id), CardAttributes.ContentState(at: at, wake: String(cString: words)))
}

/// Takes a card down, at once where `words` is null, else once it showed them for `stays` seconds.
@_cdecl("ducktape_phone_card_lower")
public func ducktapePhoneCardLower(
  _ id: UnsafePointer<CChar>, _ at: UInt32, _ words: UnsafePointer<CChar>?, _ stays: UInt64
) {
  guard #available(iOS 16.2, *) else { return }
  let last = words.map { CardAttributes.ContentState(at: at, wake: String(cString: $0)) }
  Cards.lower(String(cString: id), last, stays: stays)
}
