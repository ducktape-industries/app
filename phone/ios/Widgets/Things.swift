import AppIntents
import SwiftUI
import WidgetKit

/// How far along one thing is (`crates/wake`'s `Followed`), as its program draws it for each size.
struct Followed: Decodable {
  let title, link: String
  let drawn: [String: Drawn]
  /// Its network did not answer, and this is what it said last.
  let earlier: Bool
  let highlight: Drawn.Ink.Own?

  /// The thing a row's `follows` names, as it stands now; none once there is nothing of it.
  static func now(_ thing: String) async -> Followed? {
    await Aside.run { ducktape_wake_followed(Pictured.folder.path, thing, Glance.languages).flatMap(Glance.said) }
  }
}

/// One thing a person keeps an eye on, such as a task: picked in the widget's own settings from the rows of any panel that
/// say how far along they are, and shown on after it left that panel.
@available(iOS 17.0, *)
struct ThingWidget: Widget {
  private static var families: [WidgetFamily] {
    var families: [WidgetFamily] = [.systemSmall, .systemMedium]
    #if os(iOS)
    families.append(.accessoryRectangular)
    #endif
    return families
  }

  var body: some WidgetConfiguration {
    AppIntentConfiguration(kind: "thing", intent: ThingIntent.self, provider: ThingProvider()) { ThingView(entry: $0) }
      .configurationDisplayName("One thing")
      .description("How far along one task is.")
      .supportedFamilies(Self.families)
  }
}

@available(iOS 17.0, *)
struct ThingIntent: WidgetConfigurationIntent {
  static let title: LocalizedStringResource = "One thing"

  @Parameter(title: "Task")
  var thing: ThingChoice?
}

@available(iOS 17.0, *)
struct ThingChoice: AppEntity {
  static let typeDisplayRepresentation: TypeDisplayRepresentation = "Task"
  static let defaultQuery = ThingQuery()

  /// A row's `follows`: all it is read by from then on.
  let id: String
  let title: String
  let network: String

  var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(title)", subtitle: "\(network)") }
}

@available(iOS 17.0, *)
struct ThingQuery: EntityQuery {
  func entities(for picked: [String]) async -> [ThingChoice] {
    var things: [ThingChoice] = []
    for id in picked {
      let title = await Followed.now(id)?.title ?? String(id.split(separator: " ").last ?? "")
      things.append(ThingChoice(id: id, title: title, network: String(id.prefix { $0 != "#" })))
    }
    return things
  }

  func suggestedEntities() async -> [ThingChoice] {
    await Glance.now().things.map { ThingChoice(id: $0.row.follows, title: $0.row.text, network: $0.network) }
  }
}

@available(iOS 17.0, *)
struct ThingEntry: TimelineEntry {
  let date: Date
  let followed: Followed?
  let joined: Glance.Joined
  let picked: Bool
  let size: PanelSize
}

@available(iOS 17.0, *)
struct ThingProvider: AppIntentTimelineProvider {
  func placeholder(in context: Context) -> ThingEntry {
    ThingEntry(date: Date(), followed: nil, joined: Glance.kept.joined, picked: false, size: PanelSize(context.family))
  }

  /// Until one is picked, the first there is.
  func snapshot(for intent: ThingIntent, in context: Context) async -> ThingEntry {
    let picked = intent.thing?.id
    let glance = picked == nil ? await Glance.now() : Glance.kept
    var followed: Followed?
    if let thing = picked ?? glance.things.first?.row.follows { followed = await Followed.now(thing) }
    return ThingEntry(date: Date(), followed: followed, joined: glance.joined, picked: picked != nil, size: PanelSize(context.family))
  }

  func timeline(for intent: ThingIntent, in context: Context) async -> Timeline<ThingEntry> {
    let entry = await snapshot(for: intent, in: context)
    return Timeline(entries: [entry], policy: .after(entry.date.addingTimeInterval(PanelEntry.again)))
  }
}

@available(iOS 17.0, *)
struct ThingView: View {
  let entry: ThingEntry

  var body: some View {
    if let followed = entry.followed, let drawn = followed.drawn[entry.size.rawValue] {
      let highlight = followed.highlight?.color ?? .highlight
      DrawnPanel(drawn: drawn, size: entry.size, earlier: followed.earlier)
        .environment(\.highlight, highlight)
        .containerBackground(drawn.ground?.color(highlight) ?? Color(.systemBackground), for: .widget)
        .widgetURL(URL(string: followed.link))
    } else {
      Nothing(joined: entry.joined, picked: entry.picked).containerBackground(Color(.systemBackground), for: .widget)
    }
  }
}
