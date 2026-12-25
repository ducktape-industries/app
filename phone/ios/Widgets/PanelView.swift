import SwiftUI
import WidgetKit

/// A panel as the home screen draws it: its title, its count, and a line for each row, a face with its name where the
/// row is about someone and a circle where it is about a thing to do.
@available(iOS 17.0, *)
struct PanelView: View {
  let entry: PanelEntry

  private var small: Bool { entry.small }

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      if let panel = entry.panel {
        head(panel)
        if small, !panel.count.isEmpty { count(panel).grown(30, .bold) }
        Spacer(minLength: 6)
        if panel.rows.isEmpty {
          Text("Nothing right now").grown(13).foregroundStyle(.secondary)
          Spacer(minLength: 0)
        } else {
          ViewThatFits(in: .vertical) {
            ForEach((1...panel.rows.count).reversed(), id: \.self) { many in rows(panel.rows.prefix(many)) }
          }
        }
      } else {
        mark
        Spacer(minLength: 6)
        Text(empty).grown(13).minimumScaleFactor(0.4).foregroundStyle(.secondary)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
    .containerBackground(Color(.systemBackground), for: .widget)
    .widgetURL(URL(string: entry.panel?.link ?? ""))
  }

  private var mark: some View {
    Image("Mark").resizable().frame(width: 24, height: 24).clipShape(.rect(cornerRadius: 6)).accessibilityHidden(true)
  }

  private var empty: LocalizedStringKey {
    switch (entry.joined, entry.picked) {
    case (.no, _): "Open Ducktape and join a network to see it here."
    case (.unread, _): "Not read yet. Open Ducktape to have it read."
    case (.yes, true): "Nothing right now"
    case (.yes, false): "Your networks have nothing to show here yet."
    }
  }

  private func head(_ panel: Glance.Panel) -> some View {
    HStack(spacing: 8) {
      if !small { mark }
      Text(panel.title).foregroundStyle(.secondary)
        .accessibilityValue(Text(panel.count))
        .accessibilityAddTraits(.isHeader)
      if entry.many { Text(panel.network).foregroundStyle(.secondary) }
      Spacer(minLength: 0)
      if panel.earlier {
        Image(systemName: "wifi.slash").foregroundStyle(.secondary).accessibilityLabel(Text("Last read earlier"))
      }
      if !small, !panel.count.isEmpty { count(panel).fontWeight(.bold) }
    }
    .grown(13)
    .lineLimit(1)
  }

  /// The panel's count, which its title says.
  private func count(_ panel: Glance.Panel) -> some View {
    Text(panel.count).monospacedDigit().contentTransition(.numericText()).accessibilityHidden(true)
  }

  private func rows(_ rows: ArraySlice<Glance.Row>) -> some View {
    Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: small ? 5 : 7) {
      ForEach(Array(rows.enumerated()), id: \.offset) { place, row in
        GridRow {
          PanelMark(row: row, place: place)
          if !small, let who = row.who { Text(who.name).fontWeight(.semibold).accessibilityHidden(true) }
          link(row)
          if !small, row.who != nil, row.mark == "done" { DoneMark(side: 18).accessibilityHidden(true) } else if !small { Color.clear.frame(width: 0, height: 0) }
        }
        .grown(small ? 12 : 14)
        .lineLimit(1)
      }
    }
  }

  /// The row's words, said with whom they are about and how it stands.
  private func link(_ row: Glance.Row) -> some View {
    let text = Text(row.text)
      .strikethrough(row.who == nil && row.mark == "done")
      .foregroundStyle(ink(row))
      .frame(maxWidth: .infinity, alignment: .leading)
    return Group {
      if !small, let opens = URL(string: row.link) { Link(destination: opens) { text } } else { text }
    }
    .accessibilityLabel(Text(verbatim: [row.who?.name, row.text].compactMap { $0 }.joined(separator: ", ")))
    .accessibilityValue(Text(PanelMark.said(row.mark)))
  }

  private func ink(_ row: Glance.Row) -> AnyShapeStyle {
    switch (row.who == nil, row.mark) {
    case (true, "done"), (_, "rests"), (_, "waits"): AnyShapeStyle(.secondary)
    case (false, "done"): AnyShapeStyle(Color.done)
    default: AnyShapeStyle(.primary)
    }
  }
}

extension Color {
  static let agent = both(0x6D3FD0, 0xB49EFA)
  static let agentSoft = both(0xEDE7FB, 0x2E2840)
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

/// How a row stands: a ring round the face of one at work, a circle for a thing to do.
@available(iOS 17.0, *)
struct PanelMark: View {
  let row: Glance.Row
  let place: Int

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
    ZStack {
      if let picture = Pictured.image(who.picture, side: 72) {
        Image(uiImage: picture).resizable().scaledToFill()
      } else {
        who.agent ? Color.agentSoft : Color(.secondarySystemFill)
        Text(who.name.prefix(1).uppercased()).font(.system(size: 11)).foregroundStyle(who.agent ? Color.agent : .secondary)
      }
    }
    .frame(width: 22, height: 22)
    .clipShape(.circle)
    .padding(2)
    .overlay {
      if row.mark == "works" {
        Circle().trim(from: 0, to: 0.35).stroke(Color.agent, style: StrokeStyle(lineWidth: 2, lineCap: .round))
          .rotationEffect(.degrees(Double(place) * 100 + 30))
      }
    }
    .accessibilityHidden(true)
  }

  private var circle: some View {
    Group {
      switch row.mark {
      case "done": DoneMark(side: 12)
      case "works": Circle().trim(from: 0, to: 0.7).stroke(Color.agent, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
      default: Circle().stroke(.secondary, lineWidth: 1.5)
      }
    }
    .frame(width: 12, height: 12)
    .accessibilityHidden(true)
  }
}
