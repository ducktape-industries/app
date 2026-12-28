import AppIntents
import SwiftUI
import WidgetKit

extension PanelSize {
  /// Every room a panel is drawn for.
  static var families: [WidgetFamily] {
    var families: [WidgetFamily] = [.systemSmall, .systemMedium, .systemLarge]
    #if os(iOS)
    families += [.accessoryCircular, .accessoryRectangular, .accessoryInline]
    #endif
    return families
  }

  /// The way a panel its program laid out for this room is laid out.
  fileprivate var room: String { self == .medium || self == .large ? "wide" : "square" }
}

/// What everything on every network has for one use, as one panel.
@available(iOS 17.0, *)
private func use(_ about: Glance.About, _ name: LocalizedStringKey, _ says: LocalizedStringKey) -> some WidgetConfiguration {
  StaticConfiguration(kind: about.rawValue, provider: UseProvider(about: about)) { PanelView(entry: $0) }
    .configurationDisplayName(name)
    .description(says)
    .supportedFamilies(PanelSize.families)
}

@available(iOS 17.0, *)
struct AsksWidget: Widget {
  private static let says: LocalizedStringKey =
    Glance.Press.isSent ? "What waits for your answer, with a button for the one recommended." : "What waits for your answer."

  var body: some WidgetConfiguration { use(.asks, "Waiting for you", Self.says) }
}

@available(iOS 17.0, *)
struct UnreadWidget: Widget {
  var body: some WidgetConfiguration {
    use(.unread, "Unread", "Who wrote to you, where, and what they said.")
  }
}

@available(iOS 17.0, *)
struct WorkWidget: Widget {
  var body: some WidgetConfiguration {
    use(.work, "Agents", "What each agent is doing for you.")
  }
}

/// A panel of what is left of something: one of them at a time, for each network has things of its own.
@available(iOS 17.0, *)
struct LevelsWidget: Widget {
  var body: some WidgetConfiguration {
    AppIntentConfiguration(kind: "levels", intent: LevelsIntent.self, provider: PanelProvider<LevelsIntent>()) { PanelView(entry: $0) }
      .configurationDisplayName("What's left")
      .description("How much is left of what runs out, such as AI accounts, and when it is full again.")
      .supportedFamilies(PanelSize.families)
  }
}

/// Any one panel: which one is picked in the widget's own settings, from those the networks make.
@available(iOS 17.0, *)
struct Panels: Widget {
  var body: some WidgetConfiguration {
    AppIntentConfiguration(kind: "panel", intent: PanelIntent.self, provider: PanelProvider<PanelIntent>()) { PanelView(entry: $0) }
      .configurationDisplayName("At a glance")
      .description("Any one thing your networks show, some in a look of its own.")
      .supportedFamilies(PanelSize.families)
  }
}

@available(iOS 17.0, *)
struct PanelEntry: TimelineEntry {
  let date: Date
  let panel: Glance.Panel?
  let joined: Glance.Joined
  let picked: Bool
  let many: Bool
  let size: PanelSize
  let highlight: Color

  init(_ glance: Glance, _ panel: Glance.Panel?, picked: Bool = false, size: PanelSize) {
    date = Date()
    self.panel = panel
    joined = glance.joined
    self.picked = picked
    many = glance.networks > 1
    self.size = size
    highlight = glance.highlight?.color ?? .highlight
  }

  /// A widget is read again with each push, and where none comes, after this long.
  static let again: TimeInterval = 60 * 60
}

@available(iOS 17.0, *)
private struct UseProvider: TimelineProvider {
  let about: Glance.About

  private func entry(_ glance: Glance, _ context: Context) -> PanelEntry {
    PanelEntry(glance, glance.uses.first { $0.kind == about }, size: PanelSize(context.family))
  }

  func placeholder(in context: Context) -> PanelEntry { entry(Glance.kept, context) }

  func getSnapshot(in context: Context, completion: @escaping (PanelEntry) -> Void) {
    Task { completion(entry(await Glance.now(), context)) }
  }

  func getTimeline(in context: Context, completion: @escaping (Timeline<PanelEntry>) -> Void) {
    getSnapshot(in: context) { completion(Timeline(entries: [$0], policy: .after($0.date.addingTimeInterval(PanelEntry.again)))) }
  }
}

/// A widget whose panel is picked, from those for the use it is of, or of any.
@available(iOS 17.0, *)
protocol PicksPanel: WidgetConfigurationIntent {
  static var about: Glance.About? { get }
  var panel: PanelChoice? { get }
}

@available(iOS 17.0, *)
struct PanelIntent: PicksPanel {
  static let title: LocalizedStringResource = "Panel"
  static let about: Glance.About? = nil

  @Parameter(title: "Panel")
  var panel: PanelChoice?
}

@available(iOS 17.0, *)
struct LevelsIntent: PicksPanel {
  static let title: LocalizedStringResource = "What's left"
  static let about: Glance.About? = .levels

  @Parameter(title: "Panel", optionsProvider: LevelsOptions())
  var panel: PanelChoice?
}

@available(iOS 17.0, *)
struct LevelsOptions: DynamicOptionsProvider {
  func results() async throws -> [PanelChoice] {
    await Glance.now().panels.filter { $0.kind == .levels }.map(PanelChoice.init)
  }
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
struct PanelProvider<Intent: PicksPanel>: AppIntentTimelineProvider {
  /// The panel picked, or the first there is that suits the room.
  private static func shown(_ glance: Glance, _ picked: String?, _ size: PanelSize) -> Glance.Panel? {
    if let picked { return glance.panels.first { $0.id == picked } }
    let some = glance.panels.filter { Intent.about == nil || $0.kind == Intent.about }
    return some.first { $0.room == size.room } ?? some.first
  }

  private static func entry(_ glance: Glance, _ picked: String?, _ size: PanelSize) -> PanelEntry {
    PanelEntry(glance, shown(glance, picked, size), picked: picked != nil, size: size)
  }

  func placeholder(in context: Context) -> PanelEntry { Self.entry(Glance.kept, nil, PanelSize(context.family)) }

  /// Asks the network of the panel it shows alone, so another that does not answer holds it up no longer.
  func snapshot(for intent: Intent, in context: Context) async -> PanelEntry {
    let (picked, size) = (intent.panel?.id, PanelSize(context.family))
    let shown = picked ?? Self.shown(Glance.kept, nil, size)?.id
    let chain = shown.map { String($0.prefix { $0 != "/" }) } ?? ""
    return Self.entry(await Glance.now(asking: chain), picked, size)
  }

  func timeline(for intent: Intent, in context: Context) async -> Timeline<PanelEntry> {
    let entry = await snapshot(for: intent, in: context)
    return Timeline(entries: [entry], policy: .after(entry.date.addingTimeInterval(PanelEntry.again)))
  }
}
