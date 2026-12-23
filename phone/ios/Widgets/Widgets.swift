import SwiftUI
import WidgetKit

/// What the app shows outside itself: panels on the home screen (`Panels`) and cards on the lock screen (`ProgressCard`).
@main
struct WidgetsBundle: WidgetBundle {
  var body: some Widget {
    ProgressCard()
    if #available(iOS 17.0, *) { Panels() }
  }
}
