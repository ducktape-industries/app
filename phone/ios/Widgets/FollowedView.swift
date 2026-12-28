import SwiftUI
import WidgetKit

/// One thing a person keeps an eye on (`crates/wake`'s `Followed`): what it is, what is said of it now, and how far along
/// it is.
struct Followed: Decodable {
  struct Stage: Decodable {
    let name, icon: String
    let reached: Bool

    var said: String { icon.isEmpty ? name : "\(icon) \(name)" }
  }

  let title, line, count, over, link: String
  let face: Glance.Who?
  let stages: [Stage]
  /// Its network did not answer, and this is what it said last.
  let earlier: Bool

  var now: Stage? { stages.last(where: \.reached) }

  /// The thing a row's `follows` names, as it stands now; none once there is nothing of it.
  static func now(_ thing: String) async -> Followed? {
    await Aside.run { ducktape_wake_followed(Pictured.folder.path, thing).flatMap(Glance.said) }
  }
}

@available(iOS 17.0, *)
struct FollowedView: View {
  let followed: Followed
  let size: PanelSize

  private var small: Bool { size == .small }

  var body: some View {
    Group {
      if size == .strip { strip } else { home }
    }
    .containerBackground(Color(.systemBackground), for: .widget)
    .widgetURL(URL(string: followed.link))
  }

  private var home: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 7) {
        if let who = followed.face {
          Face(who: who, side: 20)
          Text(who.name).foregroundStyle(.secondary).lineLimit(1)
        }
        Spacer(minLength: 0)
        if followed.earlier {
          Image(systemName: "wifi.slash").foregroundStyle(.secondary).accessibilityLabel(Text("Last read earlier"))
        }
        end
      }
      .grown(13)
      Text(followed.title).grown(small ? 14 : 16, .semibold).lineLimit(small ? 4 : 2).privacySensitive().padding(.top, 8)
      if !small, !followed.line.isEmpty {
        Text(followed.line).grown(13).foregroundStyle(.secondary).privacySensitive().padding(.top, 3)
      }
      Spacer(minLength: 6)
      if let now = followed.now, followed.over.isEmpty {
        Text(now.said).grown(small ? 12 : 13, .medium).lineLimit(1).privacySensitive().padding(.bottom, 5)
        steps
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .dynamicTypeSize(...DynamicTypeSize.accessibility2)
  }

  @ViewBuilder private var end: some View {
    if followed.over == "good" { DoneMark(side: 16).accessibilityLabel(Text("Done")) } else { Text(followed.count).foregroundStyle(.secondary).monospacedDigit() }
  }

  private var steps: some View {
    HStack(spacing: 3) {
      ForEach(Array(followed.stages.enumerated()), id: \.offset) { _, stage in
        Capsule().fill(stage.reached ? AnyShapeStyle(Color.agent) : AnyShapeStyle(.quaternary)).frame(height: 5)
      }
    }
    .accessibilityHidden(true)
  }

  private var strip: some View {
    VStack(alignment: .leading, spacing: 3) {
      Text(followed.title).font(.system(size: 14, weight: .semibold)).lineLimit(followed.stages.isEmpty ? 3 : 2).privacySensitive()
      if let now = followed.now {
        HStack(spacing: 6) {
          Text(now.name).lineLimit(1).privacySensitive()
          Spacer(minLength: 0)
          Text(followed.count).monospacedDigit()
        }
        .font(.system(size: 12))
        steps
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}
