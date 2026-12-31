import SwiftUI
import WidgetKit

/// A look a program drew of a panel, a card or one thing (the store crate's `PanelDrawn`, as `crates/wake` reads it): a
/// tree of a few pieces, each drawn here as the system draws it, so a program changes what stands outside the app with
/// no build of it.
struct Drawn: Decodable {
  let ground: Ink?
  let piece: Piece

  struct Ink: Decodable {
    let tone: String
    let own: Own?

    struct Own: Decodable {
      let light: UInt32
      let dark: UInt32

      var color: Color { .both(light, dark) }
    }

    func color(_ highlight: Color) -> Color {
      if let own { return own.color }
      return switch tone {
      case "quiet": .secondary
      case "accent": highlight
      case "good": .done
      case "warning": .orange
      case "danger": .red
      default: .primary
      }
    }
  }

  struct Style: Decodable {
    let size: CGFloat
    let bold: Bool
    let ink: Ink
    /// None at 0.
    let lines: Int
  }

  indirect enum Piece: Decodable {
    case group(Group)
    case words(String, Style)
    case time(Double, how: String, Style)
    case face(Glance.Who, CGFloat)
    case picture(String, CGFloat, round: CGFloat)
    case bar(Double, Ink, thick: CGFloat)
    case ring(Double, Ink, thick: CGFloat, Piece?)
    case graph([Double], line: Bool, Ink)
    case space
    case fits([Piece])
    case press(Glance.Press, Piece)
    case opens(String, Piece)
  }

  struct Group: Decodable {
    let way: String
    let at: String
    let gap: CGFloat
    let inset: CGFloat
    let fills: Bool
    let round: CGFloat
    let ground: Ink?
    let of: [Piece]
  }
}

extension Drawn.Piece {
  private enum Key: CodingKey {
    case `is`, text, style, at, how, who, side, picture, round, part, ink, thick, of, values, line, press, link
  }

  init(from decoder: Decoder) throws {
    let said = try decoder.container(keyedBy: Key.self)
    func value<T: Decodable>(_ key: Key) throws -> T { try said.decode(T.self, forKey: key) }
    switch try value(.is) as String {
    case "group": self = .group(try Drawn.Group(from: decoder))
    case "words": self = .words(try value(.text), try value(.style))
    case "time": self = .time(try value(.at), how: try value(.how), try value(.style))
    case "face": self = .face(try value(.who), try value(.side))
    case "picture": self = .picture(try value(.picture), try value(.side), round: try value(.round))
    case "bar": self = .bar(try value(.part), try value(.ink), thick: try value(.thick))
    case "ring": self = .ring(try value(.part), try value(.ink), thick: try value(.thick), try value(.of))
    case "graph": self = .graph(try value(.values), line: try value(.line), try value(.ink))
    case "fits": self = .fits(try value(.of))
    case "press": self = .press(try value(.press), try value(.of))
    case "opens": self = .opens(try value(.link), try value(.of))
    default: self = .space
    }
  }
}

/// What a program drew, on the widget's whole room. Beside the lock screen's clock there is room for its words alone.
@available(iOS 17.0, *)
struct DrawnPanel: View {
  let drawn: Drawn
  let size: PanelSize
  let earlier: Bool

  var body: some View {
    if size == .line {
      Text(drawn.piece.words).privacySensitive()
    } else {
      PieceView(piece: drawn.piece, opens: size == .medium || size == .large)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .dynamicTypeSize(...(size.isLocked ? .large : .accessibility2))
        .overlay(alignment: .bottomTrailing) {
          if earlier {
            Image(systemName: "wifi.slash").grown(11).foregroundStyle(.secondary).accessibilityLabel(Text("Last read earlier"))
          }
        }
    }
  }
}

extension Drawn.Piece {
  var words: String {
    switch self {
    case .words(let text, _): text
    case .time(let at, _, _): Moment.said(at)
    case .group(let group): group.of.map(\.words).filter { !$0.isEmpty }.joined(separator: " ")
    case .fits(let of): of.first?.words ?? ""
    case .press(_, let of), .opens(_, let of), .ring(_, _, _, .some(let of)): of.words
    default: ""
    }
  }
}

/// One piece with all it holds. A small widget has one press in all beside its buttons, so nothing in it opens by itself.
struct PieceView: View {
  let piece: Drawn.Piece
  let opens: Bool
  @Environment(\.highlight) private var highlight

  var body: some View {
    switch piece {
    case .group(let group): GroupView(group: group, opens: opens)
    case .words(let text, let style): Text(text).styled(style, highlight).allowsTightening(true).privacySensitive()
    case .time(let at, how: "runs", let style): Clock(at, style)
    case .time(let at, how: "counts", let style): Text(Date(timeIntervalSince1970: at), style: .relative).styled(style, highlight).monospacedDigit()
    case .time(let at, _, let style): Text(Moment.said(at)).styled(style, highlight).widgetTime()
    case .face(let who, let side): Face(who: who, side: side)
    case .picture(let name, let side, let round):
      if let picture = Pictured.image(name, side: Int(side) * 3) {
        Image(uiImage: picture).resizable().scaledToFill().frame(width: side, height: side).clipShape(.rect(cornerRadius: round))
          .accessibilityHidden(true)
      }
    case .bar(let part, let ink, let thick): PartBar(part: part, color: ink.color(highlight), thick: thick)
    case .ring(let part, let ink, let thick, let of):
      PartRing(part: part, color: ink.color(highlight), thick: thick).overlay { if let of { PieceView(piece: of, opens: opens) } }
    case .graph(let values, let line, let ink): GraphView(values: values, line: line, color: ink.color(highlight))
    case .space: Spacer(minLength: 0)
    case .fits(let of):
      ViewThatFits(in: .vertical) { ForEach(Array(of.enumerated()), id: \.offset) { _, one in PieceView(piece: one, opens: opens) } }
    case .press(let press, let of):
      Pressed(press: press) { PieceView(piece: of, opens: false) }.accessibilityLabel(Text(press.says))
    case .opens(let link, let of):
      if opens, let link = URL(string: link) {
        Link(destination: link) { PieceView(piece: of, opens: false) }
      } else {
        PieceView(piece: of, opens: false)
      }
    }
  }
}

/// A clock that runs, in the room it takes, for it would ask for all there is.
private struct Clock: View {
  private let since: Date
  private let style: Drawn.Style
  @ScaledMetric private var room: CGFloat
  @Environment(\.highlight) private var highlight

  init(_ at: Double, _ style: Drawn.Style) {
    since = Date(timeIntervalSince1970: at)
    self.style = style
    _room = ScaledMetric(wrappedValue: style.size * 4, relativeTo: .body)
  }

  var body: some View {
    Text(since, style: .timer).monospacedDigit().styled(style, highlight).multilineTextAlignment(.trailing).frame(maxWidth: room)
  }
}

private struct GroupView: View {
  let group: Drawn.Group
  let opens: Bool
  @Environment(\.highlight) private var highlight

  var body: some View {
    laid
      .padding(group.inset)
      .frame(maxWidth: group.fills ? .infinity : nil, alignment: Alignment(horizontal: across, vertical: .center))
      .background { if let ground = group.ground { RoundedRectangle(cornerRadius: group.round).fill(ground.color(highlight)) } }
  }

  @ViewBuilder private var laid: some View {
    switch group.way {
    case "across": HStack(alignment: down, spacing: group.gap) { of }
    case "over": ZStack(alignment: Alignment(horizontal: across, vertical: down)) { of }
    default: VStack(alignment: across, spacing: group.gap) { of }
    }
  }

  private var of: some View {
    ForEach(Array(group.of.enumerated()), id: \.offset) { _, piece in PieceView(piece: piece, opens: opens) }
  }

  private var across: HorizontalAlignment {
    switch group.at {
    case "middle": .center
    case "end": .trailing
    default: .leading
    }
  }

  private var down: VerticalAlignment {
    switch group.at {
    case "middle": .center
    case "end": .bottom
    default: .top
    }
  }
}

/// How much of something there is, along a line.
struct PartBar: View {
  let part: Double
  let color: Color
  let thick: CGFloat

  var body: some View {
    GeometryReader { room in
      Capsule().fill(.quaternary)
      if part > 0.005 { Capsule().fill(color).frame(width: max(thick, room.size.width * part)) }
    }
    .frame(height: thick)
    .frame(maxWidth: .infinity)
    .accessibilityElement()
    .accessibilityValue(Text(part, format: .percent.precision(.fractionLength(0))))
  }
}

/// How much of something there is, around a ring.
struct PartRing: View {
  let part: Double
  let color: Color
  let thick: CGFloat

  var body: some View {
    Circle().stroke(.quaternary, lineWidth: thick)
      .overlay {
        Circle().trim(from: 0, to: part).stroke(color, style: StrokeStyle(lineWidth: thick, lineCap: .round))
          .rotationEffect(.degrees(-90))
          .opacity(part > 0.005 ? 1 : 0)
      }
      .padding(thick / 2)
      .aspectRatio(1, contentMode: .fit)
      .accessibilityElement()
      .accessibilityValue(Text(part, format: .percent.precision(.fractionLength(0))))
  }
}

/// Values beside each other, the greatest of them as high as the room.
private struct GraphView: View {
  let values: [Double]
  let line: Bool
  let color: Color

  private var top: Double { max(values.max() ?? 0, 1) }

  var body: some View {
    GeometryReader { room in
      if line {
        Path { path in
          let step = room.size.width / Double(max(values.count - 1, 1))
          for (place, value) in values.enumerated() {
            let at = CGPoint(x: step * Double(place), y: room.size.height * (1 - value / top))
            if place == 0 { path.move(to: at) } else { path.addLine(to: at) }
          }
        }
        .stroke(color, style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
      } else {
        HStack(alignment: .bottom, spacing: room.size.width / Double(max(values.count, 1)) / 3) {
          ForEach(Array(values.enumerated()), id: \.offset) { _, value in
            Capsule().fill(value > 0 ? AnyShapeStyle(color) : AnyShapeStyle(.quaternary))
              .frame(height: max(3, room.size.height * value / top))
          }
        }
        .frame(maxHeight: .infinity, alignment: .bottom)
      }
    }
    .accessibilityHidden(true)
  }
}

extension Text {
  fileprivate func styled(_ style: Drawn.Style, _ highlight: Color) -> some View {
    grown(style.size, style.bold ? .semibold : .regular)
      .foregroundStyle(style.ink.color(highlight))
      .lineLimit(style.lines == 0 ? nil : style.lines)
  }
}
