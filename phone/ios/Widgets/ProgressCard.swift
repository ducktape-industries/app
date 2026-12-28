import ActivityKit
import SwiftUI
import WidgetKit

/// How far along one thing is, on the lock screen and in the Dynamic Island: a card the person put up in the app
/// (`Cards.swift`), moved by pushes until the thing is over. Its look is its program's.
struct ProgressCard: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: CardAttributes.self) { context in
      let card = DrawnCard(context)
      card.whole.padding(18).activityBackgroundTint(card.ground).widgetURL(card.opens)
    } dynamicIsland: { context in
      let card = DrawnCard(context)
      return DynamicIsland {
        DynamicIslandExpandedRegion(.bottom) { card.whole.padding(.horizontal, 4) }
      } compactLeading: {
        card.sign
      } compactTrailing: {
        card.tail
      } minimal: {
        card.sign
      }
      .widgetURL(card.opens)
    }
  }
}

/// A card as `crates/wake` draws it (`Drawn`), from what the card carries alone: iOS opens no keychain while it draws one,
/// and the one face in it is the picture the card was put up with.
struct DrawnCard {
  private struct Said: Decodable {
    let link: String
    /// By the frame each is for.
    let drawn: [String: Drawn]
    let highlight: Drawn.Ink.Own?
  }

  private let said: Said?
  private let face: UIImage?

  init(_ context: ActivityViewContext<CardAttributes>) {
    said = Self.read(context.attributes.card, context.state)
    face = UIImage(data: context.attributes.face)
  }

  private static func read(_ card: String, _ shown: CardAttributes.ContentState) -> Said? {
    guard let text = ducktape_wake_card(card, shown.at, shown.wake) else { return nil }
    defer { ducktape_wake_free(text) }
    return try? JSONDecoder().decode(Said.self, from: Data(String(cString: text).utf8))
  }

  private var card: Drawn? { said?.drawn["card"] }
  var opens: URL? { URL(string: said?.link ?? "") }
  private var highlight: Color { said?.highlight?.color ?? .highlight }
  var ground: Color? { card?.ground?.color(highlight) }

  @ViewBuilder var whole: some View {
    if let card { piece(card, opens: true).dynamicTypeSize(...DynamicTypeSize.accessibility1) } else { mark(40) }
  }

  /// What stands for it where there is room for one sign, said as the whole card's words.
  var sign: some View {
    Group { if let sign = said?.drawn["sign"] { piece(sign, opens: false) } else { mark(22) } }
      .dynamicTypeSize(.large)
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(Text(verbatim: card?.piece.words ?? "Ducktape"))
  }

  @ViewBuilder var tail: some View {
    if let tail = said?.drawn["tail"] { piece(tail, opens: false).dynamicTypeSize(.large) }
  }

  private func piece(_ drawn: Drawn, opens: Bool) -> some View {
    PieceView(piece: drawn.piece, opens: opens).environment(\.face, face).environment(\.highlight, highlight)
  }

  private func mark(_ side: CGFloat) -> some View {
    Image("Mark").resizable().frame(width: side, height: side).clipShape(RoundedRectangle(cornerRadius: side * 0.25))
  }
}
