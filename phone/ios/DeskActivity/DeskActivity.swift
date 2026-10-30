import ActivityKit
import SwiftUI
import WidgetKit

@main
struct DeskActivityBundle: WidgetBundle {
  var body: some Widget { DeskActivity() }
}

/// What waits on you, on the Lock Screen and in the Dynamic Island: how many asks, the oldest one's words; a tap
/// opens it.
struct DeskActivity: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: DeskAttributes.self) { context in
      VStack(alignment: .leading, spacing: 4) {
        Text(waiting(context.state.count)).font(.headline)
        Text(context.state.title).font(.subheadline).lineLimit(1)
        Text(context.state.body).font(.body).lineLimit(2)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding()
      .widgetURL(URL(string: context.state.link))
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) {
          Image(systemName: "questionmark.bubble")
        }
        DynamicIslandExpandedRegion(.trailing) {
          Text("\(context.state.count)")
        }
        DynamicIslandExpandedRegion(.bottom) {
          VStack(alignment: .leading) {
            Text(context.state.title).lineLimit(1)
            Text(context.state.body).lineLimit(2)
          }
        }
      } compactLeading: {
        Image(systemName: "questionmark.bubble")
      } compactTrailing: {
        Text("\(context.state.count)")
      } minimal: {
        Text("\(context.state.count)")
      }
      .widgetURL(URL(string: context.state.link))
    }
  }
}

private func waiting(_ count: Int) -> String {
  count == 1 ? "1 waiting on you" : "\(count) waiting on you"
}
