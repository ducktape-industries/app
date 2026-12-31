# gpui_platform_linux, ours

The app builds its Linux `Application` on it (`src/shell/launch.rs`). The crate is a member of the app's
workspace, so the app's gates lint and test it; what needs a display server has no test there.

Published sources and the Apache-2.0 license retained.

## Changes

- **A window opens where it is asked (X11).** It is created at `WindowParams::bounds`' origin (published:
  2 px right of it), and its `WM_NORMAL_HINTS` carry that origin as a program-specified position
  (published: none, so the window manager places it) and static gravity, so the x and y name where the
  client area sits, which is what `bounds` reports. A `ConfigureNotify` reads the window's origin from the
  server (`TranslateCoordinates` to the root): the event's own is relative to the frame under a reparenting
  window manager, and often stale on a resize.
  Files: `src/linux/x11/window.rs`.
  Tests: none, it needs an X server and a window manager.
- **Bounds observers hear a maximize that changes no size (X11).** The published crate tells them of full
  screen and of a new size; a `_NET_WM_STATE` that maximizes or restores a window already that size calls
  its `moved` callback here.
  Files: `src/linux/x11/window.rs`.
  Tests: none, it needs an X server and a window manager.
- **A held key repeats as held (X11).** The client asks XKB for detectable auto-repeat at connect, so no
  release comes before a repeat; `X11ClientState::keys_down` holds the keys pressed and not released, a
  press of one of them is reported `is_held`, and the set is cleared on `FocusOut`. The published crate
  reports every repeat as a first press. The app's `a11y::HeldKeys` relies on it.
  Files: `src/linux/x11/client.rs`.
  Tests: none, it needs an X server.
- **Clipboard reads turn the app's loop while they wait.** `set_clipboard_wait` (crate root) stores a
  function the X11 read (`read_single`, before its 1 ms sleep) and the Wayland read
  (`read_fd_with_timeout`, its wait cut into 1 ms polls within the same per-chunk timeout) call while they
  wait: an owner in this process whose events a main-thread loop handles (CEF's, through glib: app
  `crates/web/src/glib.rs`) answers only while that loop turns. Nothing changes unless it is set. The pipe
  read takes its clock as an argument (`read_fd`), and a test whose outcome real time could decide holds that
  clock itself, since a loaded machine once ran one out of its 200 ms. The read gives up only where the pipe
  holds nothing, so what was written in time is read however late this process gets to look (published: the
  clock is asked first, and a busy moment loses a paste that was there).
  Files: `src/gpui_platform_linux.rs`, `src/linux/platform.rs`, `src/linux/wayland/client.rs`,
  `src/linux/wayland/clipboard.rs`, `src/linux/x11/clipboard.rs`.
  Tests: `wait_runs_between_polls_until_the_writer_answers`, `slow_writer_resets_deadline_between_chunks`,
  `what_was_written_in_time_is_read_however_late_the_reader_looks`.
- **Another program gets the picture that was copied.** The published crate offers a copied picture as text:
  an empty one on X11, and one whose pipe closes with nothing in it on Wayland. `Copied` (`src/linux/copied.rs`)
  holds what was copied and says what it is offered as, and both clipboards offer from it and answer each type
  asked with that type's bytes. A picture is offered in its own format and as a PNG (`vendor/gpui`'s `Image::to_png`), the one most programs take,
  which is drawn off the main thread as soon as the picture is copied. On X11, what is larger than one request to
  the server goes in pieces (`INCR`), where the published crate's clipboard thread ends and nothing copied later
  reaches another program. On Wayland, a task writes what is asked as fast as it is read, where the published crate
  holds the main thread up to the end of a slow read. What an X server hands on is tested where there is one, which
  the machines that check a change have not: `cargo test -p gpui_platform_linux -- --ignored another_program`.
  Files: `Cargo.toml`, `Cargo.toml.orig`, `src/linux.rs`, `src/linux/copied.rs`, `src/linux/wayland/client.rs`,
  `src/linux/wayland/clipboard.rs`, `src/linux/x11/client.rs`, `src/linux/x11/clipboard.rs`.
  Tests: `a_picture_is_offered_as_it_is_and_as_a_png`, `the_png_keeps_the_colors_the_photo_was_taken_in`,
  `a_drawing_is_offered_as_a_png_of_its_own_size`, `each_type_offered_is_answered_with_its_own_bytes`,
  `a_program_that_reads_slowly_holds_nothing_up`, `another_program_is_handed_what_was_copied`.
- **A copy the desktop did not take is told as refused.** `write_to_clipboard_async` answers what became of the
  write. On Wayland the clipboard is asked for in the name of a press, and this crate asks only while one of the
  app's windows is in use, so a picture that had to be fetched first is refused once the person has gone to another
  program; on X11 a write fails once the clipboard's thread has ended. The published crate logs that at most.
  Files: `src/linux/platform.rs`, `src/linux/display_connection.rs`, `src/linux/wayland/client.rs`,
  `src/linux/x11/client.rs`.
  Tests: `a_copy_that_no_desktop_took_is_told_as_refused`.
- **A finger's scroll has its phases (Wayland).** The first frame of a finger-source scroll is
  `TouchPhase::Started`, the frame that carries `wl_pointer.axis_stop` is `Ended`, the rest `Moved`
  (published: every frame `Moved`), so the window keeps one scroller for the whole gesture (`vendor/gpui`
  README, The window owns each scroll gesture). The pointer leaving the surface mid-scroll ends it as
  `Cancelled`, since that surface never gets its `axis_stop`. Wheel and continuous sources stay phaseless.
  Files: `src/linux/wayland/client.rs`.
  Tests: none, it needs a Wayland compositor.
- **Its tests build.** The published manifest drops the `test-support` of gpui that its `#[gpui::test]`
  tests need.
  Files: `Cargo.toml`.
  Tests: `wait_runs_between_polls_until_the_writer_answers`.
- **It builds with the app's Rust.** A device's id read from sysfs loses its `0x` by `strip_prefix` where the
  published crate calls `str::trim_prefix`, which Rust has from 1.100 (`vendor/gpui-macros` is kept for the
  same reason and says when it goes).
  Files: `src/linux/platform.rs`.
  Tests: none, nothing of the app builds on Linux without it.
- **A test that starts a D-Bus daemon is asked for by name.** The daemon binds a socket, which the machines
  that check a change refuse a test, so `monitors_profiles_and_service_restarts` is ignored there. A desktop
  runs it: `cargo test -p gpui_platform_linux -- --ignored`.
  Files: `src/linux/power.rs`.
  Tests: none, it is itself the test.
- **Its tests pass the app's lint.** Two of them say they expect `clippy::disallowed_methods`, a list zed keeps
  in its own workspace's `clippy.toml` and no published crate carries. The app's own `clippy.toml` names other
  methods, so here the expectation is never met. The lint table allows that.
  Files: `Cargo.toml`.
  Tests: none, the app's lint reads them or refuses them.
- **A frame of a part shows that part.** `PlatformWindow::draw_changed` goes to `WgpuRenderer::draw_changed`
  (`vendor/gpui-wgpu` README, Only what changed of a window is rendered).
  On Wayland it asks for the next frame callback as `draw` does.
  Files: `src/linux/wayland/window.rs`, `src/linux/x11/window.rs`.
  Tests: none, it needs a screen.
- **A window told again of what it knows stands as drawn (Wayland).** A compositor sends a configure for more
  than a new size: Hyprland does each time a window comes to the front or leaves it, and wants only a commit
  after the `ack_configure`. The published crate has the whole window drawn anew for each, and for a scale it
  had, a display it enters or leaves, and the order of subpixels it had. Here only what became other owes a
  draw (`redraw_requested`): a size or scale (`set_size_and_scale`), and the order of subpixels. A configure is
  answered with that draw's commit where one is owed, so no size or scale is shown with the buffer drawn at the
  one before, and else with a commit of its own (`WaylandWindowStatePtr::commit`). A window filled, restored or
  tiled at the same size hears of it as of a move, and one that got other controls as of another appearance, on
  which gpui draws the views that asked for it (`Answer`, `vendor/gpui` README, A view that draws again keeps
  the cached views in it that did not change).
  Files: `src/linux/wayland/window.rs`.
  Tests: none, it needs a Wayland compositor.
- **The desktop's wish for less motion or more contrast is heard.** Both come from the settings portal, as it
  stands and each time it changes: `reduced-motion` and `contrast` of `org.freedesktop.appearance`. A portal
  from before `reduced-motion` still hands on GNOME's Animation Effects switch, which stands in for it.
  Files: `src/linux/platform.rs`, `src/linux/xdg_desktop_portal.rs`, `src/linux/wayland/client.rs`,
  `src/linux/x11/client.rs`.
  Tests: `an_accessibility_preference_that_changed_is_told_with_nothing_borrowed`, for what the app is told; what
  a portal says needs a desktop.
- **No program can cut it off the desktop's bus.** zbus before 6.9, and before 5.19.1 on its 5 line, stops
  reading a connection for good at a header field it doesn't know (RUSTSEC-2026-0724). The published crate reads
  the bus by zbus 5; here ashpd is 0.14 and notify-rust 4.19, both on zbus 6, so the portals, the power events
  and the power profile stay heard. `accesskit_unix` is on zbus 5, at a release that holds the fix. The app's
  `Cargo.lock` holds these versions.
  Files: `Cargo.toml`, `src/linux/platform.rs`, `src/linux/power.rs`.
  Tests: `monitors_profiles_and_service_restarts`, for the calls that changed. No test
  refuses an older zbus: `.forge/workflows/known-holes.toml` names one.
- **On X11 the order of the windows holds those on the screen alone.** `window_stack` read `_NET_CLIENT_LIST_STACKING`
  as it is, and some window managers (i3) keep a window of another workspace in it, over the one in use, while only the
  frame around it is unmapped. A window that isn't viewable is left out, so who asks what lies over a window hears of
  what a person can see there.
  Files: `src/linux/x11/client.rs`.
  Tests: none, it needs an X server.
