import SwiftUI
import WidgetKit

/// What the app shows outside itself: widgets of the home and the lock screen (`Panels`, `Things`) and cards on the lock
/// screen (`ProgressCard`).
@main
struct WidgetsBundle: WidgetBundle {
  var body: some Widget {
    ProgressCard()
    if #available(iOS 17.0, *) {
      AsksWidget()
      UnreadWidget()
      WorkWidget()
      ThingWidget()
      LevelsWidget()
      Panels()
    }
  }
}
