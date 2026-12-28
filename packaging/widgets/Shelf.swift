import AppKit
import WidgetKit

/// The app's side of its widgets, which it loads from its bundle (`src/widgets.rs`): `WakeStore` keeps what they read a
/// network with, and they are read again where what they show can have moved. Called once, on the main thread; false on
/// a macOS whose desktop has no widgets.
@_cdecl("ducktape_widgets_start")
public func ducktapeWidgetsStart(_ inFront: @escaping @convention(c) () -> Void) -> Bool {
  guard #available(macOS 14.0, *) else { return false }
  let center = NotificationCenter.default
  center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in inFront() }
  center.addObserver(forName: NSApplication.willResignActiveNotification, object: nil, queue: .main) { _ in
    ducktapeWidgetsReadAgain()
  }
  return true
}

@_cdecl("ducktape_widgets_read_again")
public func ducktapeWidgetsReadAgain() { WidgetCenter.shared.reloadAllTimelines() }
