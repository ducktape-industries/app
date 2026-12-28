import SwiftUI
import WidgetKit

/// What the app shows on a Mac's desktop and in its Notification Center.
@main
struct MacWidgets: WidgetBundle {
  var body: some Widget { HomeWidgets().body }
}
