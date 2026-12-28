import SwiftUI
import WidgetKit

/// A panel in the little room of a lock screen, which draws it in the one colour of its clock.
@available(iOS 17.0, *)
struct LockedPanel: View {
  let entry: PanelEntry

  private var rows: [Glance.Row] { entry.panel?.rows ?? [] }

  var body: some View {
    if let panel = entry.panel {
      switch entry.size {
      case .circle: circle(panel)
      case .line: line(panel)
      default: strip(panel)
      }
    } else {
      Image(systemName: "ellipsis")
    }
  }

  private func circle(_ panel: Glance.Panel) -> some View {
    ZStack {
      AccessoryWidgetBackground()
      VStack(spacing: 0) {
        Image(systemName: panel.symbol).font(.system(size: 15, weight: .medium))
        Text(panel.count.isEmpty ? "0" : panel.count).font(.system(size: 22, weight: .semibold)).monospacedDigit()
      }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(Text(panel.title))
    .accessibilityValue(Text(panel.count))
  }

  @ViewBuilder private func line(_ panel: Glance.Panel) -> some View {
    Label {
      if panel.count.isEmpty { Text(rows.first?.text ?? "").privacySensitive() } else { Text(panel.title) + Text(verbatim: " \(panel.count)") }
    } icon: {
      Image(systemName: panel.symbol)
    }
  }

  private func strip(_ panel: Glance.Panel) -> some View {
    VStack(alignment: .leading, spacing: 1) {
      if let row = rows.first {
        HStack(spacing: 5) {
          Image(systemName: panel.symbol).font(.system(size: 12))
          if let who = row.who, panel.kind != .asks {
            Text(who.name)
            Text(row.aside).foregroundStyle(.secondary)
          } else {
            Text(panel.title)
            Text(panel.count).foregroundStyle(.secondary)
          }
        }
        .font(.system(size: 14, weight: .semibold))
        .lineLimit(1)
        Text(panel.kind == .levels ? "\(row.text) \(row.line)" : row.text)
          .font(.system(size: 14)).lineLimit(2).privacySensitive()
      } else {
        Text(panel.title).font(.system(size: 14, weight: .semibold))
        Text("Nothing right now").font(.system(size: 14)).foregroundStyle(.secondary)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

extension Glance.Panel {
  var symbol: String {
    switch kind {
    case .asks: "hand.raised.fill"
    case .unread: "bubble.left.fill"
    case .levels: "bolt.fill"
    case .work: "person.2.fill"
    case nil: "list.bullet"
    }
  }
}
