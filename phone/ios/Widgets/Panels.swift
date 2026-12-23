import AppIntents
import SwiftUI
import WidgetKit

/// The home screen's panel: which one it shows is picked in the widget's own settings, from those the networks make.
@available(iOS 17.0, *)
struct Panels: Widget {
  var body: some WidgetConfiguration {
    AppIntentConfiguration(kind: "panel", intent: PanelIntent.self, provider: PanelProvider()) { PanelView(entry: $0) }
      .configurationDisplayName("At a glance")
      .description("What is going on for you on your networks.")
      .supportedFamilies([.systemSmall, .systemMedium])
  }
}

@available(iOS 17.0, *)
struct PanelIntent: WidgetConfigurationIntent {
  static let title: LocalizedStringResource = "Panel"

  @Parameter(title: "Panel")
  var panel: PanelChoice?
}

@available(iOS 17.0, *)
struct PanelChoice: AppEntity {
  static let typeDisplayRepresentation: TypeDisplayRepresentation = "Panel"
  static let defaultQuery = PanelQuery()

  let id: String
  let title: String?
  let network: String

  init(_ panel: Glance.Panel) {
    id = panel.id
    title = panel.title
    network = panel.network
  }

  init(missing id: String) {
    self.id = id
    title = nil
    network = String(id.prefix { $0 != "#" })
  }

  var displayRepresentation: DisplayRepresentation {
    let name: LocalizedStringResource = title.map { "\($0)" } ?? "Panel"
    return DisplayRepresentation(title: name, subtitle: "\(network)")
  }
}

@available(iOS 17.0, *)
struct PanelQuery: EntityQuery {
  func entities(for picked: [String]) async -> [PanelChoice] {
    let held = Glance.kept.panels
    return picked.map { id in held.first { $0.id == id }.map(PanelChoice.init) ?? PanelChoice(missing: id) }
  }

  func suggestedEntities() async -> [PanelChoice] {
    await Glance.now().panels.map(PanelChoice.init)
  }
}

@available(iOS 17.0, *)
struct PanelEntry: TimelineEntry {
  let date: Date
  let panel: Glance.Panel?
  let joined: Glance.Joined
  let picked: Bool
  let many: Bool
  let small: Bool

  init(_ glance: Glance, _ picked: String?, room: String) {
    date = Date()
    panel = glance.panel(picked, room: room)
    joined = glance.joined
    self.picked = picked != nil
    many = glance.networks > 1
    small = room == "square"
  }
}

@available(iOS 17.0, *)
struct PanelProvider: AppIntentTimelineProvider {
  private static let again: TimeInterval = 60 * 60

  private static func room(_ context: Context) -> String { context.family == .systemSmall ? "square" : "wide" }

  func placeholder(in context: Context) -> PanelEntry { PanelEntry(Glance.kept, nil, room: Self.room(context)) }

  func snapshot(for intent: PanelIntent, in context: Context) async -> PanelEntry {
    let (picked, room) = (intent.panel?.id, Self.room(context))
    return PanelEntry(await Glance.now(for: picked, room: room), picked, room: room)
  }

  func timeline(for intent: PanelIntent, in context: Context) async -> Timeline<PanelEntry> {
    let entry = await snapshot(for: intent, in: context)
    return Timeline(entries: [entry], policy: .after(entry.date.addingTimeInterval(Self.again)))
  }
}
