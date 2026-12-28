import SwiftUI
import WidgetKit

/// The room a widget has, by the names a panel's own look calls it.
enum PanelSize: String {
  case small, medium, large, circle, strip, line

  init(_ family: WidgetFamily) {
    switch family {
    case .systemSmall: self = .small
    case .systemLarge, .systemExtraLarge: self = .large
    #if os(iOS)
    case .accessoryCircular: self = .circle
    case .accessoryRectangular: self = .strip
    case .accessoryInline: self = .line
    #endif
    default: self = .medium
    }
  }

  var isLocked: Bool { self == .circle || self == .strip || self == .line }
}

/// A panel as the home screen draws it: its title, its count, and as many of its rows as fit whole.
@available(iOS 17.0, *)
struct PanelView: View {
  let entry: PanelEntry

  private var drawn: Drawn? { entry.panel?.drawn[entry.size.rawValue] }

  var body: some View {
    Group {
      if let drawn {
        DrawnPanel(drawn: drawn, size: entry.size, earlier: entry.panel?.earlier ?? false)
      } else if entry.size.isLocked {
        LockedPanel(entry: entry)
      } else {
        home
      }
    }
    .environment(\.highlight, entry.highlight)
    .containerBackground(drawn?.ground?.color(entry.highlight) ?? Color(.systemBackground), for: .widget)
    .widgetURL(URL(string: opens))
  }

  /// A small one has one press in all, so it opens what it shows.
  private var opens: String {
    guard let panel = entry.panel else { return "" }
    let one = entry.size != .medium && entry.size != .large && panel.kind == .asks
    return one ? panel.rows.first?.link ?? panel.link : panel.link
  }

  private var home: some View {
    VStack(alignment: .leading, spacing: 0) {
      if let panel = entry.panel {
        PanelHead(panel: panel, many: entry.many).padding(.bottom, entry.size == .large ? 12 : 8)
        if panel.rows.isEmpty {
          Text("Nothing right now").grown(13).foregroundStyle(.secondary)
        } else {
          ViewThatFits(in: .vertical) {
            ForEach((1...panel.rows.count).reversed(), id: \.self) { many in rows(panel, many, presses: Glance.Press.isSent) }
            rows(panel, 1, presses: false)
          }
        }
      } else {
        Nothing(joined: entry.joined, picked: entry.picked)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
  }

  private func rows(_ panel: Glance.Panel, _ many: Int, presses: Bool) -> some View {
    VStack(alignment: .leading, spacing: entry.size == .large ? 12 : 6) {
      ForEach(Array(panel.rows.prefix(many).enumerated()), id: \.offset) { place, row in
        PanelRow(row: row, place: place, size: entry.size, kind: panel.kind, presses: presses)
      }
    }
  }
}

/// What a widget says where it has nothing to show.
@available(iOS 17.0, *)
struct Nothing: View {
  let joined: Glance.Joined
  let picked: Bool

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      Image("Mark").resizable().frame(width: 24, height: 24).clipShape(.rect(cornerRadius: 6)).accessibilityHidden(true)
      Spacer(minLength: 6)
      Text(says).grown(13).minimumScaleFactor(0.4).foregroundStyle(.secondary)
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
  }

  private var says: LocalizedStringKey {
    switch (joined, picked) {
    case (.no, _): "Open Ducktape and join a network to see it here."
    case (.unread, _): "Not read yet. Open Ducktape to have it read."
    case (.yes, true): "Nothing right now"
    case (.yes, false): "Your networks have nothing to show here yet."
    }
  }
}

@available(iOS 17.0, *)
struct PanelHead: View {
  let panel: Glance.Panel
  let many: Bool

  var body: some View {
    HStack(spacing: 6) {
      Text(panel.title).fontWeight(.semibold)
        .accessibilityValue(Text(panel.count))
        .accessibilityAddTraits(.isHeader)
      if many, !panel.network.isEmpty { Text(panel.network) }
      Spacer(minLength: 0)
      if panel.earlier {
        Image(systemName: "wifi.slash").accessibilityLabel(Text("Last read earlier"))
      }
      if !panel.count.isEmpty {
        Text(panel.count).fontWeight(.semibold).monospacedDigit().contentTransition(.numericText())
          .foregroundStyle(Color.primary).accessibilityHidden(true)
      }
    }
    .grown(13)
    .foregroundStyle(.secondary)
    .lineLimit(1)
  }
}

/// One row: whom it is about and since when over what it says, and under it the answer it takes in one press.
@available(iOS 17.0, *)
struct PanelRow: View {
  let row: Glance.Row
  let place: Int
  let size: PanelSize
  let kind: Glance.About?
  let presses: Bool

  private var small: Bool { size == .small }
  private var asks: Bool { kind == .asks }

  var body: some View {
    HStack(alignment: .top, spacing: 8) {
      if !small { PanelMark(row: row, place: place) }
      VStack(alignment: .leading, spacing: 0) {
        if row.who != nil { above }
        if !small, let opens = URL(string: row.link) { Link(destination: opens) { words } } else { words }
        if presses, !small, let press = row.press { PressButton(press: press).padding(.top, 6) }
      }
    }
  }

  private var above: some View {
    HStack(spacing: 5) {
      Text(row.who?.name ?? "").fontWeight(.semibold)
      if !small, !row.aside.isEmpty { Text(row.aside).foregroundStyle(.secondary).layoutPriority(-1) }
      Spacer(minLength: 0)
      if row.who != nil, row.mark == "done" {
        DoneMark(side: 14)
      } else if let at = row.at {
        Text(Moment.said(at)).foregroundStyle(.secondary).monospacedDigit().layoutPriority(1)
      }
    }
    .grown(12)
    .lineLimit(1)
    .accessibilityElement(children: .combine)
  }

  private var words: some View {
    VStack(alignment: .leading, spacing: 2) {
      HStack(alignment: .firstTextBaseline, spacing: 6) {
        Text(row.text)
          .strikethrough(row.who == nil && row.mark == "done")
          .grown(size == .large || asks && !small ? 14 : 13, asks ? .medium : .regular)
          .foregroundStyle(ink)
          .lineLimit(lines)
        if kind == .levels {
          Spacer(minLength: 0)
          Text(row.line).grown(13, .semibold).monospacedDigit().lineLimit(1).layoutPriority(1)
        }
      }
      if size == .large, kind != .levels, !row.line.isEmpty, row.press == nil || !presses {
        Text(row.line).grown(12).foregroundStyle(.secondary).lineLimit(2)
      }
    }
    .privacySensitive()
    .multilineTextAlignment(.leading)
    .frame(maxWidth: .infinity, alignment: .leading)
    .accessibilityElement(children: .combine)
    .accessibilityValue(Text(PanelMark.said(row.mark)))
  }

  private var lines: Int {
    switch (size, asks) {
    case (.small, true): 5
    case (.small, false), (_, true): 2
    case (.large, false): row.line.isEmpty ? 2 : 1
    default: 1
    }
  }

  private var ink: AnyShapeStyle {
    switch (row.who == nil, row.mark) {
    case (true, "done"), (_, "rests"), (_, "waits"): AnyShapeStyle(.secondary)
    case (false, "done"): AnyShapeStyle(Color.done)
    default: AnyShapeStyle(.primary)
    }
  }
}

/// A moment as a widget says it: one that stays true however long the widget stands undrawn.
enum Moment {
  static func said(_ at: Double) -> String {
    let date = Date(timeIntervalSince1970: at)
    let apart = abs(date.timeIntervalSinceNow)
    if Calendar.current.isDateInToday(date) { return date.formatted(date: .omitted, time: .shortened) }
    if apart < 6 * 24 * 60 * 60 { return date.formatted(.dateTime.weekday(.abbreviated).hour()) }
    return date.formatted(.dateTime.day().month(.abbreviated))
  }
}

extension Glance.Press {
  /// Whether a press is sent from here. iOS runs one in the app with no window open (`PressIntent`). macOS does not, and
  /// a widget holds no key that signs, so on a Mac no row has a button and a press opens the app at what is asked.
  static var isSent: Bool {
    #if os(iOS)
      true
    #else
      false
    #endif
  }
}

/// A button that looks like what it holds; what it holds alone where no press is sent, as before iOS 17.
struct Pressed<Label: View>: View {
  let press: Glance.Press
  @ViewBuilder let label: () -> Label

  var body: some View {
    #if os(iOS)
      if #available(iOS 17.0, *) {
        Button(intent: PressIntent(says: press.says, chain: press.chain, program: press.program, op: press.op), label: label)
          .buttonStyle(.plain)
      } else {
        label()
      }
    #else
      label()
    #endif
  }
}

/// The answer a row takes, whole in its button, since a press says exactly that.
@available(iOS 17.0, *)
struct PressButton: View {
  let press: Glance.Press
  @Environment(\.highlight) private var highlight

  var body: some View {
    Pressed(press: press) {
      Text(press.says)
        .grown(14, .semibold)
        .privacySensitive()
        .lineLimit(nil)
        .fixedSize(horizontal: false, vertical: true)
        .multilineTextAlignment(.leading)
        .foregroundStyle(highlight)
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(highlight.opacity(Color.soft), in: .rect(cornerRadius: 12))
    }
  }
}

extension Color {
  static let highlight = both(0x285BF5, 0x86A4FF)
  static let soft = 0.12
  static let done = both(0x2E7D32, 0x70C593)

  static func both(_ light: UInt32, _ dark: UInt32) -> Color {
    Color(
      uiColor: UIColor { look in
        let hex = look.userInterfaceStyle == .dark ? dark : light
        let part = { (shift: UInt32) in CGFloat((hex >> shift) & 0xFF) / 255 }
        return UIColor(red: part(16), green: part(8), blue: part(0), alpha: 1)
      })
  }
}

/// Words of a widget at `size` where the phone's text is at its usual one, and as much larger as the person's is.
private struct Grown: ViewModifier {
  @ScaledMetric private var size: CGFloat
  let weight: Font.Weight

  init(_ size: CGFloat, _ weight: Font.Weight) {
    _size = ScaledMetric(wrappedValue: size, relativeTo: .body)
    self.weight = weight
  }

  func body(content: Content) -> some View { content.font(.system(size: size, weight: weight)) }
}

extension View {
  func grown(_ size: CGFloat, _ weight: Font.Weight = .regular) -> some View { modifier(Grown(size, weight)) }
}

struct DoneMark: View {
  let side: CGFloat

  var body: some View {
    Image(systemName: "checkmark.circle.fill").resizable().frame(width: side, height: side)
      .foregroundStyle(Color(.systemBackground), Color.done)
  }
}

private struct FaceKey: EnvironmentKey {
  static let defaultValue: UIImage? = nil
}

private struct HighlightKey: EnvironmentKey {
  static let defaultValue = Color.highlight
}

extension EnvironmentValues {
  var highlight: Color {
    get { self[HighlightKey.self] }
    set { self[HighlightKey.self] = newValue }
  }

  /// The picture of the one face shown, where it comes with what is drawn and not as a file.
  var face: UIImage? {
    get { self[FaceKey.self] }
    set { self[FaceKey.self] = newValue }
  }
}

/// Someone's face, or the first letter of their name where the phone keeps no picture of them.
struct Face: View {
  let who: Glance.Who
  let side: CGFloat
  @Environment(\.face) private var face
  @Environment(\.highlight) private var highlight

  var body: some View {
    ZStack {
      if let picture = face ?? Pictured.image(who.picture, side: Int(side) * 3) {
        Image(uiImage: picture).resizable().scaledToFill()
      } else {
        who.agent ? highlight.opacity(Color.soft) : Color(.secondarySystemFill)
        Text(who.name.prefix(1).uppercased()).font(.system(size: side * 0.45, weight: .medium))
          .foregroundStyle(who.agent ? highlight : .secondary)
      }
    }
    .frame(width: side, height: side)
    .clipShape(.circle)
    .accessibilityHidden(true)
  }
}

/// How a row stands: a ring round the face of one at work, a circle for a thing to do.
@available(iOS 17.0, *)
struct PanelMark: View {
  let row: Glance.Row
  let place: Int
  @Environment(\.highlight) private var highlight

  static func said(_ mark: String) -> LocalizedStringKey {
    switch mark {
    case "works": "Working"
    case "waits": "Waiting"
    case "due": "Yours to do"
    case "done": "Done"
    default: "Not under way"
    }
  }

  var body: some View {
    if let who = row.who { face(who) } else { circle }
  }

  private func face(_ who: Glance.Who) -> some View {
    Face(who: who, side: 27)
      .padding(2)
      .overlay {
        if row.mark == "works" {
          Circle().trim(from: 0, to: 0.35).stroke(highlight, style: StrokeStyle(lineWidth: 2, lineCap: .round))
            .rotationEffect(.degrees(Double(place) * 100 + 30))
        }
      }
  }

  private var circle: some View {
    Group {
      switch row.mark {
      case "done": DoneMark(side: 14)
      case "works": Circle().trim(from: 0, to: 0.7).stroke(highlight, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
      default: Circle().stroke(.secondary, lineWidth: 1.5)
      }
    }
    .frame(width: 14, height: 14)
    .padding(.top, 2)
    .accessibilityHidden(true)
  }
}
