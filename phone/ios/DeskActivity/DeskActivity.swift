import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

@main
struct DeskActivityBundle: WidgetBundle {
  var body: some Widget { DeskActivity() }
}

/// What waits on you, on the Lock Screen and in the Dynamic Island: the network, how many asks, the oldest one's words
/// and its picks as buttons; a tap elsewhere opens it.
struct DeskActivity: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: DeskAttributes.self) { context in
      Waiting(attributes: context.attributes, state: context.state)
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.leading) {
          Image(systemName: "questionmark.bubble")
        }
        DynamicIslandExpandedRegion(.trailing) {
          Text("\(context.state.count)")
        }
        DynamicIslandExpandedRegion(.bottom) {
          Waiting(attributes: context.attributes, state: context.state, lines: 2)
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

/// The activity's own view: the network and how many wait, who asks, what, and the picks.
struct Waiting: View {
  let attributes: DeskAttributes
  let state: DeskAttributes.ContentState
  var lines = 3

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(heading).font(.caption).foregroundStyle(.secondary).lineLimit(1)
      Text(state.title).font(.subheadline).lineLimit(1)
      Text(state.body).font(.body).lineLimit(lines)
      if #available(iOS 17.0, *) {
        Picks(attributes: attributes, state: state)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding()
    .widgetURL(URL(string: state.link))
  }

  private var heading: String {
    let waiting = state.count == 1 ? "1 waiting on you" : "\(state.count) waiting on you"
    return attributes.network.isEmpty ? waiting : "\(attributes.network) · \(waiting)"
  }
}

/// The oldest notice's picks, each a button that answers it in place.
@available(iOS 17.0, *)
struct Picks: View {
  let attributes: DeskAttributes
  let state: DeskAttributes.ContentState

  var body: some View {
    let notice = attributes.notice(state)
    ViewThatFits(in: .horizontal) {
      HStack { buttons(notice) }
      VStack(alignment: .leading) { buttons(notice) }
    }
  }

  private func buttons(_ notice: String) -> some View {
    ForEach(state.picks, id: \.key) { pick in
      Button(intent: AnswerAsk(notice: notice, tag: state.tag, key: pick.key)) {
        Text(pick.label).lineLimit(1)
      }
      .buttonStyle(.bordered)
    }
  }
}
