// The app's side of its widgets, which it loads from its bundle (`src/widgets.rs`): `WakeStore` keeps what they read a
// network with, and they are read again where what they show can have moved.
import AppKit
import WidgetKit

@_cdecl("ducktape_widgets_start")
public func ducktapeWidgetsStart() -> Bool {
  guard #available(macOS 14.0, *) else { return false }
  NotificationCenter.default.addObserver(
    forName: NSApplication.willResignActiveNotification, object: nil, queue: .main
  ) { _ in ducktapeWidgetsReadAgain() }
  return true
}

@_cdecl("ducktape_widgets_read_again")
public func ducktapeWidgetsReadAgain() { WidgetCenter.shared.reloadAllTimelines() }
