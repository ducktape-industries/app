# The shell

The shell measures its own work under `Key::Shell`, and each OS window's
under `Key::Window(WindowKey)`. The entities' methods and timers, every
render, the views' tick turns and the door's answers run on gpui's
foreground thread; I/O runs on the kernel's runtime and the blocking pool.
Times are µs.

## Startup

The marks are ms since `perf::start` at the top of `main`, each kept the
first time it is reached, and `/perf` serves them under `startup`:

- `log`: the log installed (`src/lib.rs`).
- `gpui`, `fonts`: gpui's run closure entered, and rendering initialised
  (`src/shell/launch.rs`).
- `boot`: `crates/host/src/start.rs`.
- `window`: the first window open, and `desk`: a window crossing from the
  launcher to the desk (`src/shell/entities/windows.rs`).
- `connected`: the node's first answer (`crates/host/src/session/node.rs`).
- `first_seated.<program>`: [view-load.md](view-load.md).
- `first_present`: [gpui-frames.md](gpui-frames.md).

## Windows and their layers

`WindowRoot::render` (`src/shell/layers/root.rs`) counts `renders` and
times `frame.render` for its window. Each layer counts its own renders
beside it, under the same window:

| Counter | Layer |
|---|---|
| `renders.chrome` | `Chrome`'s tools: the bar, or the sidebar's foot, with whatever menu is open |
| `renders.networks` | `Chrome`'s network rail |
| `renders.head`, `renders.search` | the sidebar's head and its search field |
| `renders.figure` | `Spin`: the figure on a bare desk or the launcher |
| `renders.launcher` | `LauncherLayer`: the launcher screen before the desk |
| `renders.panes` | `PaneLayer` |
| `renders.pane.<n>` | the `PaneView` of pane `n` |
| `renders.strip.<n>` | the `Strip` of pane `n`: its title bar and permission bar |
| `renders.overlays` | `OverlayLayer`: the dialog open over the panes |
| `renders.toast` | `Standing`: what stands over the page; `toast.measured` counts the root asking how tall it is, once for each change of its words or its width |
| `renders.dot` | `StatusDot`: the node's dot over the bar's well |
| `renders.empty` | `EmptyPane`: an empty window's finder |
| `renders.help` | `HelpPane` |
| `renders.memory` | the Memory pane |

### The cache rule

A gpui view skips its render when it is cached itself, clean, and what it
takes from around it (bounds, clip, text style, opacity) stands; whether the
view around it renders again does not matter (the first rule of
`vendor/gpui/README.ducktape.md` on views). One that changed is drawn and
shown alone, and nothing around it renders; where it changed its size, the
nearest cached view that holds all it moved is drawn with it (the same README,
A part of the window is drawn and shown with nothing around it). A view that is
not cached has the window drawn from its root.
The window's root is thin and uncached, and the caches are its layers'.
`Chrome` is as thin:
each of its parts (`src/shell/layers/chrome/part.rs`) is a cached view over
a slice of its own, and the sidebar's program sits beside them, so its
wakes draw none of them. An open menu is drawn by the tools, under the
button it hangs from. A change of the dot
draws the dot alone, and its breath only the mark in it. A pane's strip and its
body are cached views of their own, so a seat's tree draws again only when its seat moves, and a strip only
when what it shows does. A view's own cache is in
[view-draw.md](view-draw.md).

The keys, the window in front, the pointer in the window and the kind of the
last input are asked of the window by whoever draws by them, and a move of one
draws the views it is answered otherwise to, never the window. A press draws
the view it lands in. So a handler that changes what another view shows
notifies that view's entity, as one on a timer has to.

What failed, or a node only a press brings back where the window has no bar or
sidebar to say it in, stands under the title bar (`Notices`) and the page begins
under it, so nothing a person types in or presses is ever under one. Its height
is the root's to lay out and is read by every layer under it in that frame
(`Stands`). The windows on the desk share what is under it (`Layout::over`), so
each keeps its share and, at the foot of the desk, a composer and its Send stay
where they were. The panes and an open dialog are drawn
again once as a notice comes, goes or changes height, and not while it stays.
What was done passes over the page and draws none of them.

`a_breathing_dot_renders_nothing`,
`a_pane_wake_leaves_the_chrome_alone` and
`a_failure_up_leaves_the_bar_and_the_panes_still`
(`src/shell/layers/root_tests.rs`), every test of
`src/shell/layers/still_tests.rs` and
`a_pane_wake_re_renders_its_tree_and_not_the_siblings`
(`src/shell/panes_tests.rs`) hold the rule on the counters.

### Each layer draws one slice

A layer or a pane body never reads a whole entity in its render. Each
draws one slice of the top's state: a `Derived`
(`crates/host/src/session/slice.rs`) that `Windows::make_own`
(`src/shell/entities/windows.rs`) makes once per window; the Settings pane
has an overlay slice of its own, over the settings open in it. Its derive reads
entities only through `Reads`, and the slice follows exactly the entities
its last derive read, so what it reads and what it follows are one list
(the networks Spotlight lists come and go with it). It derives again
whenever one of them moves, and notifies only when its value differs. The slices are in `src/shell/entities`
(`chrome_drawn.rs`, `pane_drawn.rs`, `overlay_drawn.rs`, `root_drawn.rs`,
`toast_drawn.rs`, `programs_drawn.rs`, `help_drawn.rs`, `dot.rs`). A view
touches an entity only in a handler, to write it: a notify of an entity it
read in its render does not draw that view, and one read where no view keeps
its drawing draws the whole window on its every notify. What a closed menu
or dialog would show is no slice at all, so its states moving draws
nothing.

`a_notice_draws_no_cached_layer` and
`a_pref_no_layer_draws_draws_nothing` (`src/shell/layers/chrome_tests.rs`)
and `a_derived_slice_notifies_only_when_what_it_derives_moves` and
`a_derived_slice_follows_exactly_what_its_last_derive_read`
(`crates/host/src/session/slice.rs`) hold it.

### A still window draws nothing

No clock beats for the whole app. Each timer belongs to the entity whose
value it moves, and a layer draws only for the entities it observes:

- The node's height reaches the app as the heads of the one session it keeps
  to that node (`crates/noded-client/src/session.rs`; `/v1/heads` on a node that
  names no `session_follows`), not on a timer: each head it hears (`head_heard`,
  `crates/host/src/session/node.rs`) is written to `Chain` (`Chain::set`).
- A notice takes itself down on its own timer (`Toast::done`, `Toast::failed`,
  `crates/host/src/session/toast.rs`).
- An open node menu draws again when the first of its shown ages is due to
  change (`Chrome::words_stand`), only while its window is the one in front.
  What the bell opens is a view's, whose ages move as the view follows time.
- The status menu is built again when what it says moves and as it opens
  (`Tray::follow`, counted `tray.builds`), never for a block.
- What the updater says reaches the page that shows it through the
  `UpdaterMoved` global, not by drawing every window.
- A roster read or a load that moved the rail's rows wakes `Rail` on
  `runtime::changes_channel`, and a seat wakes on its own `wake`.

A mark that repeats for as long as it stands (the loading circle,
`motion::loading_circle`; the status dot's breath while the node is reached for,
`status_bar::pulse`; a network's mark in its place while the network is asked
for, `render::breathing`; the shapes of a view on its way, `motion::pulses`; the
phone's ring round a program being prepared)
is drawn in a part of its own (`part`, `Window::moves`,
`vendor/gpui/README.ducktape.md`): when it looks different next, that part
renders and nothing else does, and only its place on the screen is rendered
and shown. What moves smoothly looks different thirty times a second, whatever
the display's rate and however many marks stand; gpui sets that number in one
place, since a mark stands for as long as what it tells of. A
new mark that repeats is drawn the same way, never by a notify a frame:
`clippy.toml` refuses gpui's own repeating animation and the kit's marks
built on it.
A hot machine or a window behind another spaces those frames, and only
those: a view whose content changed beside the mark is drawn on the next
frame of the display
(`a_frame_limit_holds_what_animates_and_no_change_beside_it`,
`crates/host/src/render/tests/motion.rs`).
The text caret is such a part in two steps, and a moving picture one whose
steps are its frames: between two steps the window sleeps and takes no frame.
A GIF is decoded as it plays, off the UI thread and
only while it is seen in the window in front
(`crates/host/src/render/gif_frames.rs`): however long it runs it holds its
file, its canvas and two frames, and where its box is smaller than itself the
canvas made that small, redrawn only where a frame changed it.
The figure on a bare desk and the launcher (`Spin`, `src/shell/spin.rs`) is a
view of its own that moves so while its window is in front, and it stands
still under a dialog. With
motion reduced by the system neither the marks nor the figure move; the
Animations switch holds the dot, the mark the app opens with and the figure. `motion::Tween::frame` (`crates/host/src/motion.rs`) asks
for the next frame from the render that draws a motion while it runs and
never after: a phone's, and under a pointer the levels a view marks as
pages itself (the sidebar's), which the Animations switch holds too. The
mark the app opens with (`render::OpeningMark`) asks for its frames the same
way, while the app's own has its strip of tape drawn out, and on its way to where
it stands; standing, it asks for none, and a network's logo stands from its
first frame.
The mark that steps out of its tile as a node refuses the app, and home at Try
again (`src/shell/layers/chrome/refused.rs`), draws the chrome for each frame of
its way, under a second, and none at rest. The rows are drawn moving, and the
program among them hears one new height: as they rest under the card, or as they
leave it. The mark's hop as its network is back draws the network rail alone.

These tests hold it, all on counters: `a_breathing_dot_renders_nothing`,
`an_idle_window_takes_no_frames`,
`a_window_in_front_takes_no_frames_while_its_node_answers` and
`a_still_chain_draws_no_frame` (`src/shell/layers/root_tests.rs`);
`the_mark_steps_out_of_its_tile_and_the_rows_are_sized_once`
(`src/shell/screens_tests/sidebar.rs`);
`a_block_draws_nothing` and
`an_open_menu_draws_when_its_words_are_due_to_change`
(`src/shell/layers/chrome_tests.rs`);
`a_block_builds_no_status_menu_and_opening_it_does`
(`src/shell/layers/still_tests.rs`);
`a_caret_blinks_and_its_view_renders_nothing`
(`crates/host/src/render/tests/inputs.rs`);
`a_moving_picture_plays_and_its_view_renders_nothing`
(`crates/host/src/render/tests/moving_pictures.rs`);
`a_moved_height_notifies_the_chain_and_not_the_session` and
`heard_moves_without_a_notify` (`crates/host/src/session/node_tests.rs`);
`a_still_desk_draws_no_frame` and
`the_window_draws_for_the_figure_and_not_the_breath`
(`src/shell/panes_tests.rs`); `a_still_figure_asks_for_no_frames`
(`src/shell/spin.rs`); `the_stack_moves_while_it_changes_and_never_after`
and `the_overlays_come_and_go_and_then_stay_still`
(`crates/phone/src/shell.rs`);
`under_touch_a_sheet_slides_up_and_down_and_then_stays_still`
(`crates/host/src/render/tests/sheet.rs`). No test times a frame.

## Switches

`switch` (per window) times a pane or window switch. `WindowRoot::start_switch`
starts it where the switch is asked for: `WindowRoot::pane_message` and
`open_view` (`src/shell/panes.rs`), `Windows::raise`
(`src/shell/entities/windows.rs`) and the root's activation observer. A
`window.on_next_frame` scheduled from the render that shows the switch ends
it. Next-frame callbacks run at the start of the frame after the switched
one was presented, so a reading is high by up to one frame interval.

A switch draws the root, the panes' own views and the strips that show who
has the keys, and no view's tree, so it costs the same whatever stands on
the desk. `a_switch_between_panes_or_windows_renders_no_view_tree`
(`src/shell/panes_tests.rs`) holds it.

## Animation frames

`figure.frame` times a frame's cells in `Spin::render`, and
`figure.interval` the time between two renders (`src/shell/spin.rs`).
The figure says when it looks different with `Window::moves`, as all that
moves does, and is drawn alone. While one figure becomes another (a founding's,
as each thing is made) a frame turns the points of both, for three quarters
of a second. The launcher draws once as the figure goes on to the next of them, to light
its name, and for the third of a second a new name takes to come.

## Entity methods

`reducer.<domain>` times each call of an entity's method, under the domain
name the old reducer had, which qa's hang rule reads: `Desk` as
`reducer.pane`; `Windows`, `Toast` and `Prefs` as `reducer.desk`;
`Notifications` as `reducer.notify`; `Overlays` and Spotlight as
`reducer.overlay`; `Session` as `reducer.connect`; `Account` as
`reducer.sign_in`. A method is never keyed by its argument: methods take
passwords, codes and phrases.

## The rail and the roster

- `roster` times one roster read (`crates/host/src/runtime/roster.rs`).
- `rail` and `rail.calls` time and count `Roster::rail`, which locks the
  roster, the registry and every seat. The `Rail` entity calls it once per
  burst on `runtime::changes_channel`, so an idle app calls it no times.

## I/O

- `io.read_prefs`, `io.write_prefs`: `crates/host/src/backend/prefs.rs`. A
  write is timed as the caller waits for it: until it is asked of the disk,
  which makes it on a thread of its own (`crates/noded-client/src/fs/native.rs`).
- `io.store.get`, `io.store.set`, `io.store.list`: one view store request
  each (`crates/host/src/runtime/store.rs`).
- `io.notify_save`: the notification centre saving
  (`crates/host/src/runtime/notify/center.rs`).
- `io.rpc_client`: building a node client (`crates/host/src/backend/mod.rs`).

## Memory

`rss.peak` and `rss.current` are gauges in bytes (`perf::sample_rss`): the
peak from `getrusage`, the current figure from `/proc/self/statm` where
there is one (Linux). The `perf` thread samples them every second
under `DUCKTAPE_PERF=1`; a shell that switches the counters on reads them
when it shows them. A phone adds `footprint` and `footprint.peak`
(`crates/phone/src/shell/debug.rs`). What Debug mode shows of memory is in
[debug-mode.md](debug-mode.md).
