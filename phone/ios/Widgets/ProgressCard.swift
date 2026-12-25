import ActivityKit
import SwiftUI
import WidgetKit

/// How far along one thing is, on the lock screen and in the Dynamic Island: a card the person put up in the app
/// (`Cards.swift`), moved by pushes until the thing is over.
struct ProgressCard: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: CardAttributes.self) { context in
      LockedCard(card: DrawnCard(context)).widgetURL(DrawnCard(context).opens)
    } dynamicIsland: { context in
      let card = DrawnCard(context)
      return DynamicIsland {
        DynamicIslandExpandedRegion(.leading) { CardFace(card: card, side: 40).padding(.leading, 4) }
        DynamicIslandExpandedRegion(.center) { CardWords(card: card).frame(maxWidth: .infinity, alignment: .leading) }
        DynamicIslandExpandedRegion(.trailing) { CardEnd(card: card, side: 32).padding(.trailing, 4) }
        DynamicIslandExpandedRegion(.bottom) { if card.goes { CardWay(card: card) } }
      } compactLeading: {
        CardIcon(card: card)
      } compactTrailing: {
        CardEnd(card: card, side: 20).font(.system(size: 14, weight: .semibold)).foregroundStyle(card.tint)
      } minimal: {
        CardIcon(card: card)
      }
      .widgetURL(card.opens)
      .keylineTint(card.tint)
    }
  }
}

/// A card as `crates/wake` draws it (`Drawn`), from what the card carries alone: iOS opens no keychain while it draws one.
struct DrawnCard {
  struct Said: Decodable {
    let title, line, count, color, lit, icon, over, link: String
    let who: Who?
    let stages: [Stage]
    let share: Double
    let since: Double?
  }

  struct Who: Decodable {
    let name: String
    let agent: Bool
  }

  struct Stage: Decodable {
    let name, icon: String
    let reached: Bool

    var said: String { icon.isEmpty ? name : "\(icon) \(name)" }
  }

  let said: Said
  let face: UIImage?

  init(_ context: ActivityViewContext<CardAttributes>) {
    said = Self.read(context.attributes.card, context.state) ?? Self.unread
    face = said.who == nil ? nil : UIImage(data: context.attributes.face)
  }

  private static let unread = Said(
    title: "Ducktape", line: "", count: "", color: "", lit: "", icon: "", over: "", link: "", who: nil, stages: [], share: 0, since: nil)

  private static func read(_ card: String, _ shown: CardAttributes.ContentState) -> Said? {
    guard let text = ducktape_wake_card(card, shown.at, shown.wake) else { return nil }
    defer { ducktape_wake_free(text) }
    return try? JSONDecoder().decode(Said.self, from: Data(String(cString: text).utf8))
  }

  var opens: URL? { URL(string: said.link) }
  var since: Date? { said.since.map(Date.init(timeIntervalSince1970:)) }
  var isOver: Bool { !said.over.isEmpty }
  /// Whether it goes by stages, and not by how long it runs.
  var goes: Bool { !said.stages.isEmpty && said.since == nil }
  /// The place of the stage under way.
  var now: Int { said.stages.lastIndex(where: \.reached) ?? 0 }

  var tint: Color {
    switch said.over {
    case "":
      if let color = UInt32(said.color, radix: 16), let lit = UInt32(said.lit, radix: 16) { .both(color, lit) } else { .agent }
    case "good": .done
    case "warning": .orange
    case "danger": .red
    default: .secondary
    }
  }
}

private struct LockedCard: View {
  let card: DrawnCard

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      HStack(spacing: 12) {
        CardFace(card: card, side: 40)
        CardWords(card: card).frame(maxWidth: .infinity, alignment: .leading)
        CardEnd(card: card, side: 24).grown(14, .semibold)
      }
      if card.goes { CardWay(card: card) }
    }
    .padding(18)
    .dynamicTypeSize(...DynamicTypeSize.accessibility1)
  }
}

private struct CardWords: View {
  let card: DrawnCard

  var body: some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(card.said.title).grown(16, .semibold)
      Group {
        if card.said.over == "good", let who = card.said.who {
          Text("\(who.name) finished it")
        } else if !card.said.line.isEmpty {
          Text(card.said.line).contentTransition(.opacity)
        }
      }
      .grown(14)
      .foregroundStyle(card.said.over == "good" ? AnyShapeStyle(Color.done) : AnyShapeStyle(.secondary))
    }
    .lineLimit(1)
  }
}

/// What a card says at its end: how long the thing runs, which stage it is at, or that it is over.
private struct CardEnd: View {
  let card: DrawnCard
  let side: CGFloat
  @ScaledMetric(relativeTo: .body) private var clock: CGFloat = 56

  var body: some View {
    if card.said.over == "good" {
      DoneMark(side: side).accessibilityLabel(Text("Done"))
    } else if card.isOver {
      Text("Over")
    } else if let since = card.since {
      // a timer asks for all the room there is
      Text(since, style: .timer).monospacedDigit().multilineTextAlignment(.trailing).frame(maxWidth: clock)
    } else if card.goes {
      Text(card.said.count).monospacedDigit().contentTransition(.numericText())
        .accessibilityLabel(Text("Stage \(card.now + 1) of \(card.said.stages.count)"))
    }
  }
}

/// The way there: a bar filled as far as the thing is, over the names of its stages, or where they do not all fit those next to
/// the one under way. It is said as the stage under way and those still to come.
private struct CardWay: View {
  let card: DrawnCard

  private var stages: [DrawnCard.Stage] { card.said.stages }
  private var now: Int { card.now }
  private var ahead: String { stages.dropFirst(now + 1).map(\.name).joined(separator: ", ") }

  var body: some View {
    VStack(spacing: 10) {
      GeometryReader { room in
        Capsule().fill(.quaternary)
        Capsule().fill(card.tint).frame(width: max(room.size.height, room.size.width * card.said.share))
      }
      .frame(height: 8)
      ViewThatFits(in: .horizontal) {
        names(0..<stages.count)
        names(max(0, now - 1)..<min(stages.count, now + 2))
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(Text(verbatim: stages[now].name))
    .accessibilityValue(ahead.isEmpty ? Text(verbatim: "") : Text("Then \(ahead)"))
  }

  private func names(_ places: Range<Int>) -> some View {
    HStack(spacing: 8) {
      ForEach(places, id: \.self) { place in
        Text(stages[place].said)
          .grown(12, place == now ? .medium : .regular)
          .foregroundStyle(stages[place].reached ? .primary : .secondary)
          .lineLimit(1)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
  }
}

/// What stands for a card where there is room for one sign: its stage's own icon, else who does it. It says what the card
/// is about.
private struct CardIcon: View {
  let card: DrawnCard

  var body: some View {
    Group {
      if card.said.icon.isEmpty || card.isOver { CardFace(card: card, side: 22) } else { Text(card.said.icon).font(.system(size: 15)) }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(Text(verbatim: card.said.title))
  }
}

private struct CardFace: View {
  let card: DrawnCard
  let side: CGFloat

  var body: some View {
    if let who = card.said.who {
      ZStack {
        if let face = card.face {
          Image(uiImage: face).resizable().scaledToFill()
        } else {
          who.agent ? Color.agentSoft : Color(.secondarySystemFill)
          Text(who.name.prefix(1).uppercased()).font(.system(size: side * 0.4, weight: .semibold))
            .foregroundStyle(who.agent ? Color.agent : .secondary)
        }
      }
      .frame(width: side, height: side)
      .clipShape(Circle())
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(Text(verbatim: who.name))
    } else {
      Image("Mark").resizable().frame(width: side, height: side).clipShape(RoundedRectangle(cornerRadius: side * 0.25))
        .accessibilityHidden(true)
    }
  }
}
