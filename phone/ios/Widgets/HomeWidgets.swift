import SwiftUI
import WidgetKit

/// The widgets of the phone's home screen and of a Mac's desktop (`packaging/widgets`) alike: one added here is on both.
@available(iOS 17.0, *)
struct HomeWidgets: WidgetBundle {
  var body: some Widget {
    AsksWidget()
    UnreadWidget()
    WorkWidget()
    ThingWidget()
    LevelsWidget()
    Panels()
  }
}
