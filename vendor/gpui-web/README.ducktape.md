# gpui_platform_web, ours

The browser app builds its `Application` on it (`crates/web-shell/src/page.rs`). The crate is outside the
app's workspace, so its own tests do not run in the app's gates.

Published sources and the Apache-2.0 license retained.

## Changes

- **Files dropped on the page reach gpui.** A browser gives a dropped file as a `File` object and never as a
  path, so the published crate drops the event. Here a drop holds each `File` under a path of its own,
  delivers those paths as gpui's `ExternalPaths`, and gives a file up to the first `take_dropped_file` that
  names its path; the next drop lets go of what the last one still holds. The paths are known only at the
  drop, so a drag that entered without them leaves and enters again with them just before it lands.
  Files: `src/events.rs`, `src/gpui_platform_web.rs`.
  Tests: none, a page's events need a canvas on a graphics device, which the gates' headless Chrome has not.
- **The page says itself why it cannot draw.** `WebPlatform::on_graphics_unavailable`, given before the app
  runs, is told the error when no graphics device opens, in place of the published note over the page: the
  app shows its own, in the person's language.
  Files: `src/platform.rs`.
  Tests: none, a page of the gates has no run of the platform.
- **On a Mac the page's shortcut key is Command.** gpui-base and gpui-component choose most of their keys as
  they are built, and a page's build chooses Control's, so ⌘C, ⌘A or ⌘Z in a field of the published crate
  does nothing. Here the page of a Mac or an iPad hands Command over as Control and Control as Command, in
  keys and in presses, and a Mac's page answers `platform_info` as Linux, so that the few keys chosen as the
  page runs are Control's too. It goes once both crates choose every key from `platform_info`.
  Files: `src/events.rs`, `src/platform.rs`.
  Tests: `a_macs_page_takes_command_for_control_and_binds_as_linux`.
- **A key that waits is kept from the browser, but not what it writes.** While `Window::hold_keyboard`
  (gpui's README) keeps what is typed, the page prevents each key's own effect as for one the app took, so a
  browser shortcut pressed in the wait does nothing. A key whose text the browser itself writes afterwards, a
  paste's, an input method's, a dead key's or a character that is no ASCII, is left to it, and that text
  waits behind the key. Any other writes at its turn by the rule a key pressed now does
  (`keystroke_inserts_text`, asked by `keep_key`).
  Files: `src/events.rs`, `src/window.rs`.
  Tests: none, as for the drop above.
- **The browser's wish for less motion or more contrast is heard.** Both are media queries,
  `prefers-reduced-motion: reduce` and `prefers-contrast: more`, read when they are asked for and listened to.
  Files: `src/platform.rs`.
  Tests: none, it needs a browser.
