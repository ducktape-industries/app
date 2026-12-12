# gpui-pre, ours

gpui-pre 0.3.10 as published: the GPUI core every other gpui crate under `vendor/` builds on.

It keeps the published package name and version, and the app's `[patch.crates-io]` puts it in place
of the published crate. It is outside the app's workspace: as a member, every optional feature it
has would resolve, and its hot reload's and stacker's crates would enter `Cargo.lock`.

Source: https://static.crates.io/crates/gpui-pre/gpui-pre-0.3.10.crate
Archive SHA-256: `df4b5f8d0c278308df2f11e0bfe0212dd77d7848ce1bdc4b9d513334414396f6` (the checksum
the app's `Cargo.lock` held for it).
The commit that adds this directory is the unpacked archive exactly; every change after it is ours.
Published sources and the Apache-2.0 license retained.

## Changes

- **The window owns each scroll gesture.** The published scrollers (`div`'s `overflow_scroll`,
  `list`) each took their own share of every `ScrollEvent` under the pointer, so one wheel turn or
  trackpad swipe moved a page and the table inside it at once. Now each scroller offers itself from
  its capture-phase listener (`Window::offer_scroll`, a `ScrollOffer`: its `ScrollTargetId`, axes,
  offset, reach), the window picks one scroller and one axis when the gesture's first movement
  arrives (`scroll_gesture.rs`), and only that scroller moves, by `Window::scroll_take` in its
  bubble-phase listener, until the gesture ends. A gesture runs from `TouchPhase::Started` to
  `Ended` or `Cancelled`, through a touch fling's momentum; an event with no phase (a wheel notch,
  a Mac fling, X11, the web) is a gesture of its own. The pick: along the gesture's main axis,
  the innermost scroller with room that way, else the innermost along that axis; with none, the
  innermost one-axis scroller across it that does not `restrict_scroll_to_axis` takes it across.
  The published per-element axis lock (`OngoingScroll` in `div`, a 28 ms gap between events) is
  gone from `div`; `OngoingScroll` itself stays for gpui-base's own areas. A region beside a
  scroller that scrolls it (a scroll bar's gutter) offers the scroller's own `ScrollTargetId`
  (`ScrollHandle::scroll_target`, `UniformListScrollHandle::scroll_target`,
  `ListState::scroll_target`), so the scroller itself moves and nothing else does.

## On a gpui-pre bump

Replace this directory with the new published archive (one commit, the archive as is), record its
SHA-256 here, then re-apply the changes above (one commit), dropping each the new release already
does.
