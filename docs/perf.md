# Performance tracking: views and the shell

A design for continuous performance tracking of (a) the wasm view modules
the app seats and (b) the app shell itself. One mechanism for both, cheap
when off, gateable from qa through the AX door.

Code is referenced by file and symbol, never by line: the tree is about to
be split. Every claim about the code was checked against `origin/dev` at
d147bfab (#346) and re-checked against #347 (`193c9a21`, dev 38cecdee), the
window-switch fix whose measurements set the baselines in §4; a second,
adversarial pass re-read every symbol named here against d147bfab. Where a
claim comes from another session's measurement it says so.

---

## Debug information separation

Debug mode keeps information in its owning UI rather than painting over views.
The phone's Open tab shows each view's WASM memory and CPU/tick costs, followed by
received/changed trees, native host renders and observed inputs. Agent chat
messages independently show recorded token usage through the existing HostDebug
subscription. Turning Debug off hides the information and stops performance
recording; it does not disable normal view rendering or input.

Tree changes compare the root and existing style definitions. Reparsed equal
styles and a style-table extension are not changed data. Inputs count the host's
actual press, key and typing activation route, not background transitions or
inferred causes. A render is not a GPU presentation or evidence of unnecessary
work. The counters belong to the existing per-view performance registry: they
accumulate only while recording is enabled and persist across off/on toggles.
No per-node map, authored-path history, border or HUD is retained.

Open reads memory and performance snapshots on actual draws, without a timer or
self-requested diagnostic redraw. Rates use the available observations; a single
observation has no elapsed interval and therefore shows n/a for rates. Unknown
view measurements show n/a rather than fabricated numbers. The existing memory
ownership distinctions below still apply. Instrumentation adds measurement cost,
so use normal mode for unbiased performance comparisons.

## Memory ownership inspection

On desktop, enable **Settings → About → Debug mode**, then open **Account → Memory**. The pane reads ownership on each draw; **Read regions again** refreshes both ownership and OS regions. `ducktape-app ax inspect memory --regions` provides the same host reading on builds with the AX door.

On mobile, Debug mode adds memory and cost readings to **Open**. The app-process footprint is not the sum of view WASM memory: on iOS the latter runs in WebKit's separate content process. Tracked native buffers show prepared WASM byte buffers and source/decoded view images separately. They are logical payload sizes, not measured resident pages, and do not exhaust the app footprint or account for every GPU allocation. Decoded images exclude the shell's SVG cache.

Prepared WASM buffers are counted once per shared `host-jsc::Code`, follow its last holder, and update if invalid cached bytes are metered again. They are distinct from clean compiled-code mappings. A high process reading alone does not identify excess retention; compare its owner rows in the affected session before choosing a cache or lifetime correction.

## 1. Goals and non-goals

**Goals**

- One switch, `DUCKTAPE_PERF=1` at launch, or `perf::switch` while the
  app runs (the phone's debug mode in App settings, which reads the same
  registry for its Open tab). Off, every hook is one relaxed atomic load;
  no `Instant::now`, no lock, no allocation. Users and qa run the same
  binary.
- One registry in the process, keyed by `(view, stage)` and `(window,
  stage)`, holding counters, gauges and small histograms.
- One tracing target, `ducktape::perf`, for the per-event stream. It goes
  through the app's one `fmt` file layer (`src/lib.rs` `install_log`), so
  there is no second log format. The former `ducktape::fuel` target was
  renamed into it, with no alias.
- One door endpoint, `GET /perf`, on the AX door (`crates/host/src/ax/http.rs`), same
  token, same loopback bind. It returns the registry as JSON and must not
  draw a window.
- One summary line in app.log, so a user's log tells the story without the
  door.
- Deep dives through wasmtime's own profiler hooks, dev-only, switched on by
  environment, no rebuild.

**Non-goals, and the dependency question**

- **No new crate in the core mechanism.** The registry is stdlib: a
  `Mutex<BTreeMap>` of fixed-size sample rings. `serde_json` is already a
  dependency for the door's replies.
- **`hdrhistogram` via `gpui-kit/profiler` is the one dependency, and only
  behind the `perf-deep` feature** (owner, 2026-09-28; §7). The gpui-pre
  fork carries a frame profiler (`WindowProfiler`, the foreground journal,
  `HangDetector`) behind its `profiler` cargo feature; `gpui-kit` 0.6.1
  exposes it as `profiler = ["gpui/profiler"]`, and the app's
  `perf-deep = ["gpui-kit/profiler"]` turns it on for dev and qa builds.
  A default build compiles none of it: `hdrhistogram` is in `Cargo.lock`
  and absent from `cargo tree -e normal` without the feature. Turning it on
  is not zero-cost when off: the journal allocates its ring at `App` build,
  and the draw, input and task-poll paths take timestamps whenever the
  feature is compiled in. It is the only way to get present time and
  gpui-level long-frame causes.
- **Not measured from inside the view.** A view has no clock: its only wasm
  import is the panic hook the host binds in `View::instantiate`
  (`crates/host/src/runtime/view/lifecycle.rs`), and `clock.ticks` items carry an empty
  payload (`kernel::ticked`, `crates/host/src/runtime/kernel.rs`). Every timing here is
  host-side. View-side counters could travel through the `host.log` request
  at one request per tick; fuel, frame bytes and the `Frame` fields already
  cover the continuous signal, so this design does not ask for it.
- **Not a per-frame line in app.log.** The file writer is a `Mutex<File>`
  written by whichever thread logs; a line per tick per view would be a
  write syscall per frame on the window thread.
- **No tracy, puffin, `profiling` backend or `--cfg ztracing`.** The fork
  has `#[profiling::function]` on draw, present and dispatch, with no backend
  in the lock; `profile-with-tracing` would also turn wgpu's scopes into INFO
  spans the app's `info` default lets through.
- **Not gating on qa's own timings.** qa records a per-step `ms` and a
  per-run `wall_time_s`; both include judge time and door round-trips. They
  are not app performance.

---

## 2. Stages

The "held" column named the session that had each file in flight when
this was designed (`70` ducktape-70, `a3` ducktape-a3); both have merged,
and phases 0 and 1 landed over every row (§5). Metric types: **C**
counter, **H** histogram (µs unless said), **G** gauge. Class **D** is
deterministic for the same inputs and can be gated; **W** is wall clock
and is reported only under Xvfb.

### 2.1 One view's life

Threads: a load runs on one of the loader threads (`seat::queue`); the tick
loop is driven from the window thread by `Seat::turn`
(`crates/host/src/runtime/seat/entity.rs`), off the draw path, which holds the seat mutex while it runs.
Each wasm call and its frame's decode run on the view's own thread
(`WasmtimeRunner::with_view_threads`): `tick.call` is a tick from its start to its landing,
`tick.decode` what the window thread does with the frame (its sanitize).

| Stage | Measured today | Hook point | Metric | Held |
|---|---|---|---|---|
| Roster read (per block) | nothing | `roster::spawn_roster_read` around `backend::views::programs` | H `roster` (W) | free |
| Fetch the blob | `LoadTiming.fetch` (`seat.rs`), logged by `LoadTiming::log` as `fetch_ms`; disk-cache hit and node read are not told apart | `View::load` (`view/lifecycle.rs`) around `backend::views::view_of`; source from `backend::views::program_bytes` (cache path vs `client.blob`) | H `fetch` (W), C `fetch.source{disk,node}` (D), G `view_bytes` (D) | a3 for the wall time in `View::load`; free for source and bytes in `program_bytes` (`backend/views.rs`) |
| Compile: memory hit / disk-cache hit / cold | `LoadTiming.compile` as `compile_ms`, one number for all three | `View::compile` → `view::compiled_view` (owns the static `ViewCodeCache`) → `view::compile_view`: in-process cache hit before `Module::new`; disk vs cold from a `wasmtime::Cache::cache_hits`/`cache_misses` delta around `Module::new`. `view::engine` moves its `Cache` into `config.cache(..)`; `Cache` is `Clone`, so keep a clone beside the `Engine` to read the counters. They are process-global and loaders compile concurrently on purpose, so the delta is approximate — `ponytail:` note | H `compile` (W), C `compile.source{memory,disk,cold}` (D) | a3 (`view.rs`) |
| Instantiate | lumped into `init_ms` | `View::instantiate` (`view/lifecycle.rs`): `Linker::instantiate` plus `Exports::bind`; fuel is armed there too, so the count after it is the start function's fuel | H `instantiate` (W), H `fuel.instantiate` (D) | a3 |
| Snapshot of the old view (swap only) | lumped into `init_ms`, and runs under the seat mutex the window thread needs | `View::load` where it calls `old.snapshot()` (`View::snapshot` → `Exports::snapshot`) | H `snapshot` (W), G `snapshot_bytes` (D), H `fuel.snapshot` (D) | a3 |
| Restore | lumped into `init_ms` | `View::restore` → `Exports::restore` | H `restore` (W), H `fuel.restore` (D) | a3 |
| Init | `init_ms` = instantiate + snapshot + restore + init together | `View::init` → `Exports::init` | H `init` (W), H `fuel.init` (D) | a3 |
| First frame of a swap | `first_frame_ms` | `View::first_frame` | H `first_frame` (W) | a3 |
| Install | nothing: `LoadTiming::log` runs before the loader takes the seat lock in `Load::land` | `seat::Load::land`, after `View::load` returns: lock wait, then the match on `Loaded` through `locked.wake.send_replace(())`; a swap also drops the old `View` (its `Store`, up to the device's `memory.view_bytes` of memory) under the lock | H `install.lock_wait`, H `install` (W) | free |
| First tree of a fresh view | nothing. A fresh load only calls `init`; the first `tick` is begun at the first redraw, after `view_load` was logged. A preloaded seat (`roster::read_roster`) is only compiled and, on wasmtime, holds no module: the pane that claims it maps the module back from the code cache, so a first open pays that read, instantiate and `init`; "from load start" is still not what a user feels | end of the first `View::tick` (`View.ticks == 0` in `View::redraw`), measured from the start of the `Seat::turn` that ticks it | H `first_tree` (W, ms) | a3 / 70 |
| Tick: fuel | `tracing::debug!(target: "ducktape::perf", used)` in `View::tick` (`view/requests.rs`) | same site | H `fuel.tick` (D) | a3 |
| Tick: wall | nothing | `View::tick`: the `arm` → `Exports::tick` → `shape` chain is one expression today and has to be split to time the call and the decode apart | H `tick.call`, H `tick.decode` (W) | a3 |
| Requests per tick | nothing | `View::redraw`, the loop over `frame.requests` and `frame.cancels` | H `requests`, H `cancels` (D) | a3 |
| Host-call latency | nothing | `kernel::node::spawn_method`: `Instant` before the spawned future, record when `replies.item` is called; the kind is the `(Capability, operation)` pair `kernel::answer` matched on | H `host_call.<kind>` (W) | free |
| Reply backlog at drain | nothing | `Replies::drain_into` (`kernel/replies.rs`): `events.len()` before the append | H `backlog` (D) | free |
| Frame bytes | nothing | `Exports::tick` answer length; `wire::encode(&events)` length in `View::tick` | H `frame_bytes`, H `events_bytes` (D) | a3 |
| Socket bytes | nothing | `kernel/socket.rs` `relay`: each message's body as it is heard and as it is sent, under the seat that opened the socket (a notifier's under `notifier::INSTANCE`) | C `socket.received_bytes`, C `socket.sent_bytes` (D) | free |
| Frame kind, busy, node count | nothing | after `view::shape` in `View::tick`: `frame.root.is_some()`, `frame.patches.len()`, `frame.unchanged`, `frame.busy`; the node count from a `root.for_each_mut` walk (view-wire has no `count`), only when `frame_rev` bumps (O(n), so only when on) | C `frame.{full,patch,unchanged}`, C `busy_ticks`, G `nodes` (D) | a3 |
| Sanitize truncations | a `frame_cut` warn (`View::report_display_truncation`) | the `SanitizeReport` after `view::shape` | C `truncations` (D) | a3 |
| Tree merge and replace | nothing | `view::merge` (patch frames clone the held tree before applying); `Seat::turn`, the `fresh` branch: root clone (`View::drawn`; picture bytes are shared, not cloned), `native_root`, `ViewTree::replace` (`crates/host/src/render/commands.rs`) | H `merge`, H `replace` (W) | a3 / 70 |
| ViewTree render | `ViewTree.renders`, `#[cfg(test)]` only (`crates/host/src/render.rs`) | `ViewTree::render` (`Render` impl); promote the counter out of `cfg(test)`. Each sized list below the root is a state-owner `Boundary` view (`render/boundary.rs`) notified when a patch, a host change under it or a moved place touches it, counted by `Boundary.renders` (`#[cfg(test)]`, `ViewTree::boundary_renders`) | C `renders` (D), H `render` (W) | 70 |
| Cache hit / miss per view | nothing | On the cached path (`layers::PaneView` draws the seat's tree as a cached `AnyView`, with or without a11y) gpui reuses the last prepaint when bounds, content mask and text style match, the entity is not dirty and the window is not refreshing (`gpui:src/view.rs`, the `AnyView` `prepaint` reuse branch); otherwise it calls `ViewTree::render` again. So `draws` = `PaneView` draws of the seat, `misses` = `ViewTree` renders, `hits = draws − misses`. Before #347 every draw was a miss | C `draws` (D); `misses`, `hits` derived | 70 |
| Floating field passes | nothing | `render::seated` (`crates/host/src/render/floating.rs`): the pane draws its tree through `Seated`, and a focused field (no menu, modal, sheet, tip or fade over it) leaves its pixels out of the tree and draws them over its slot each frame, so its typing and caret draw the field alone while the cached tree hits; its keys, focus and a11y stay at the slot in the tree. A field's row count changing, or the field sinking back, renders the tree once | C `floats`, H `float.prepaint`, H `float.paint` (W) | free |
| Full redraws per interaction | nothing (#347 measured it with temporary spans: 57–67 per window switch before, 11–14 after) | the `misses` delta between two door reads around the interaction | derived (D) | 70 |
| Refresh causes | nothing | every `window.refresh()` caller in `src` is a cache-buster for all cached views in that window (`gpui:src/view.rs`, `!window.refreshing`). Today there are two, both in `crates/host/src/render/text.rs`, and both only in a window whose pointer router leaves the selection to gpui-base (the phone's `pointer::TipLayer`: its touch selection is still gpui-base's): the selection path (`refresh_on_change`, only when the shown selection changes) and the drag mouse-up handler (`MouseUpEvent` while `DRAG_CLIP` is set). On the desktop the router (`render/pointer.rs`) owns the selection and notifies only the views whose selection changed. `Window::activate_a11y` also refreshes, and so does gpui when the input turns from the pointer to the keys or back (the focus ring follows it). A focus move does not: the pinned fork (gpui-pre#9) draws the view that drew the old focus and the one that draws the new, with their ancestors, so a view that reads at its render a focus handle drawn outside its own subtree (neither by it nor by a view under it) stays stale unless it observes focus (`on_focus`/`on_blur`); no view in `src` draws from such a read (audited 2026-10-01). Under a11y the layers stay cached too (gpui-pre replays a reused view's accessibility nodes), so a focus move there draws only the views it crosses (`shell::layers::root_tests::under_a11y_a_focus_move_leaves_the_layers_holding_neither_focus_cached`); upstream gpui refreshes the window on a focus move, so the fork's two-view draw goes with the bump. Count per site | C `refresh.<site>` (D) | free (`text.rs`) |
| gpui layout / paint per view | nothing. gpui's own histograms are behind the fork's `profiler` feature (§1) | `render::deferred::Layer`, the element `ViewTree::render` puts every element of the tree under, timed under the seat's key. A pane draws the tree as a cached view, so on a miss gpui runs, in a row, `ViewTree::render`, `layout_as_root` and `prepaint_at` (`gpui:src/view.rs`, `prepaint_view`), and the paint later in the frame; `render` holds the first alone. `layout.request`: `request_layout` of every element (its style resolved, its element state read, one taffy node made; nothing solved). `layout.solve`: from that call's return to the tree's prepaint, which is gpui's `compute_layout` (the taffy solve of the view's own tree with its text measures), and with it one taffy node and the prepaint entry of the host's clip box. `prepaint`: bounds from the solved layout, element state again, hitboxes, the closure of the canvas over a node that claims (`ViewTree::reveals`), and the rows of a list, which gpui builds and lays out as the list prepaints. `paint`: element state a third time, quads, text, the frame's listeners, a canvas's commands. A view `Deferred`'s content and a tooltip are prepainted and painted later in the frame, in neither sample, but for a `Deferred` inside a dialog drawn in place, which the dialog's own portal draws inside the tree's passes. One timer a pass for the whole tree, nothing for a node; a draw the cache answers runs no pass and leaves no sample | H `layout.request`, H `layout.solve`, H `prepaint`, H `paint` (W) | a3 |
| Pictures | nothing | `Pictures::adopt` (`crates/host/src/runtime/pictures.rs`) keeps a running byte total, held under the device's `memory.picture_bytes` (64 MiB unless set) by eviction | G `picture_bytes` (D) | free |
| Linear memory | nothing (the trap past `memory.view_bytes`, `ViewLimits`) | `Exports.memory.data_size(&store)` after `View::tick` | G `memory` max (D) | a3 |
| Snapshot on the way out | nothing | `View::snapshot` (covered above) | | a3 |
| Faults | warns `program_view_trapped` (`View::tick`), `program_view_unloadable` (`Mounted::load_failed`) | same sites | C `faults` (D) | a3 / free |

Two findings the table depends on:

- **There is no time or fuel budget.** `view::engine` sets only
  `cranelift_opt_level`, `consume_fuel(true)` and the disk cache; no
  `epoch_interruption`, `set_epoch_deadline` or `increment_epoch` appears in
  `src`. `view::arm` starts the fuel count full before every call, so the
  count measures a call and stops none: a view's call runs until it
  returns. The owner kept it that way (§7), and the
  `crates/host/src/runtime.rs` module doc says so.
- **`LoadTiming` had already lost `status` and `check`** by the time phase
  0 landed; the split above is what it holds now (`seat.rs`).

### 2.2 The shell

Threads: the entities' methods and their timers, all rendering, view
ticks and the door's answers run on the gpui foreground thread
(`crates/host/src/session/`, `src/shell/entities/`; `ax::serve` in `crates/host/src/ax.rs`). I/O is
driven by the `views-kernel` tokio thread (`rt::task::handle`), but the
entities' `Task` futures are polled and dropped on the foreground under
`runtime.enter()` (`spawn_on_runtime`), so response bodies are decoded
there.

| Stage | Measured today | Hook point | Metric | Held |
|---|---|---|---|---|
| Startup milestones | nothing | t0 at the top of `main` (`src/lib.rs`); `log` after `install_log`; `gpui` at the top of the `application.run` closure in `shell::launch::run`; `fonts` after `initialize_rendering`; `boot` once the app's notification centre (its log read off disk) and roster are in hand, before the entities are made; `window` at `Ok(handle)` in `Windows::open_window` (`shell/entities/windows.rs`); `connected` in `Session::connect_answered` (`crates/host/src/session/node.rs`); `desk` where `Windows` sees `Screen` cross from the launcher to the desk (`shell/entities/windows.rs`); `first_seated.<program>` in `Seat::mount`. No first-present mark without the gpui profiler | G `startup.<mark>` ms since t0 (W) | free, except `frame` (70) |
| Frame time per window | nothing (`ZED_MEASUREMENTS=1` — `gpui_util::measure` in the fork's frame callback — prints `frame duration` to stderr for callback-driven frames only, no rebuild) | `WindowRoot::render` (`shell/layers/root.rs`) for the app's render phase; end-to-end draw+present needs the fork's `WindowProfiler` (§1, §7) | H `frame.render` per `WindowKey` (W) | free |
| Long frames > 16 ms with a cause | nothing | with only the app's spans: a ring of the last N spans over 1 ms, timestamped; a `frame.render` over budget is written to the ring with the spans that overlapped it (reducer domain, view program and stage, `turn`/`hide`/close). Draw/present/input causes need `HangDetector` over `cx.foreground_journal()` (fork, `profiler` feature) | C `long_frames`, ring `slow` (W) | free |
| Entity method per call | nothing | every entity method (`crates/host/src/session/`, `shell/entities/`) keyed by the domain the reducer's arms had (the reducer is gone, with its `dispatch` timer; the names stay, since qa's hang rule reads them, §4.2 rule 5): `Desk` as `reducer.pane`, `Windows`, `Toast` and `Prefs` as `reducer.desk`, `Notifications` as `reducer.notify`, `Overlays` as `reducer.overlay`, `Session` as `reducer.connect`, `Account` as `reducer.sign_in`. **Never key by the argument**: the entities' methods take passwords, codes and phrases. Calls arrive three ways — synchronously from input listeners (`pane_message`, keys, screens), from a frame's callback (`PaneLayer::shown`: the desk's size and its seed, measured in the pane layer's prepaint and called from `window.on_next_frame`, never from the draw), and from the entities' own tasks, observers and subscriptions | H `reducer.<domain>` (W) | free |
| Pane / window switch | nothing (ducktape-70's temporary `pane_message` mark and `pane_stage` span) | start at `WindowRoot::pane_message` / `open_view` (`shell/panes.rs`), `Windows::raise` (`shell/entities/windows.rs`) or `WindowRoot::new`'s activation observer (`shell/layers/root.rs`), each through `WindowRoot::start_switch`; end with `window.on_next_frame` scheduled from the `WindowRoot::render` that shows the switch. Next-frame callbacks run at the start of the frame after the switched one was presented, so this is an upper bound high by one frame interval | H `switch` (W, ms) | 70 (`panes.rs`), free (`entities/windows.rs`, `layers/root.rs`) |
| Animation frames | `figure.frame` and `figure.interval` (this row's metrics), read by the qa gate's wall-clock report (§4.2 rule 5). No test times a frame: a bound in `cargo test` reds on a loaded runner and passes on a quiet one | `Spin::render` (`shell/spin.rs`): time `Figure::frame`, and the interval between renders. `Spin::run` asks the host's frame clock (`ducktape_host::frames`) for the next frame of the `figure::FPS` grid and calls `cx.notify()` there, never `request_animation_frame`, so gpui's present-interval histogram misses it | H `figure.frame`, H `figure.interval` (W) | free |
| Idle frames per second | `an_idle_window_takes_no_frames` (`shell/layers/root_tests.rs`: with motion off, a window delivered a second of the display's frames takes none and draws nothing; `a_window_in_front_takes_no_frames_while_its_node_answers`, the same with motion on, the window in front and the node answering); before it, nothing (#347's PR body: idle drawing over 5 s at 979 ms before, 334 ms after; the ~20 idle frames/s per window and the pulse as its driver are ducktape-70's session notes, not in the PR) | count `WindowRoot::render` per window over a quiet interval (`renders`), and each layer's own render beside it (`renders.chrome`, `renders.launcher`, `renders.panes`, `renders.pane.<n>`, `renders.strip.<n>`, `renders.overlays`, `renders.toast`, `renders.dot`, `renders.empty`, `renders.help`: §5 names the view each counts); door draws (`ax::actions::current` forces one per read) counted separately. Known idle drivers, motion on: the designed animations, which wake on the host's frame clock (`ducktape_host::frames`: one count per window of the frames the platform delivers, kept only while an animation asks; one at `fps` wakes on every Nth, N the period of `fps` over the display's refresh interval), so animations at one fps share their frames. They are the status-dot pulse (`status_bar::pulse`, `shell/status_bar.rs`, at 30 fps while the node reconnects or is away and still while it answers (J-1044), drawn by `layers::StatusDot`, an uncached root sibling over the bar's empty well, so a pulse draws the dot and the root and leaves the cached bar alone: `renders.dot` ≈ `renders`, `renders.chrome` flat), the node menu and the disconnected bar (the same pulse: the clock `cx.notify`s the view drawing it), and the Spin figure on an empty pane (`Spin::run` asks for the next grid frame at `figure::FPS`, 30, and moves by the time that passed). Together they draw one frame per grid line, 30 a second per window, each a `WindowRoot::render` whose cached layers hit. With motion reduced (the system's ask, or the Motion switch off) neither the pulse nor the figure draws: §4.2 rule 3 judges the idle window so, and the animations apart, with motion on. The clocks no longer draw an idle window (next row). Why the root is not cached: a view skips its render only when it is itself `.cached()`, clean, and no cached ancestor is re-rendering; a cached view that renders again renders every cached view inside it again (`gpui:src/view.rs`, the cached miss path sets `window.refreshing`); and a program's tick that changed its tree dirties the root, its ancestor (an unchanged tick does not notify). So a cached root spared the pulse's frames would redraw every program's tree on every program's tick, the #347 class (tried 2026-09-29: with the window cached, three model notifies took a seated tree from 2 renders to 5). The root is therefore thin and uncached, and the caches are its siblings' (P5, P6) | C `renders.<window>`, C `renders.<layer>` per window, C `door_draws` (D) | free / a3 |
| The clocks draw only what they move | `a_still_chain_draws_no_frame` (`shell/layers/root_tests.rs`): the node's 2 s status poll lands the same height six times (once with no answer), and neither the root, nor any layer's `renders.*`, nor the pane's tree draws; no `shell.dispatch` key is recorded. Idle probe (2026-09-29, the brief's no-read recipe: Forge opened from Spotlight, cache on, a seeded stage at 1 s blocks, release builds, two runs each), window renders over 5 s: motion off 25 / 23 before, 3 / 3 after; motion on 121 / 122 before, 107 / 109 after (the pulse); dispatches 30 / 30 before, 14 / 14 after (the reducer, its beat and its `dispatch` timer are gone since) | No clock beats for the whole app: each timer belongs to the entity whose value it moves, and a layer draws only for the entities it observes. The node's 2 s status poll is `Session`'s own (`crates/host/src/session/node.rs`, on the executor's timer): its answer writes `Chain` compare-before-notify, so a still chain draws nothing, a moved height draws only the layers reading `Chain`, and `heard` restamps without a notify (`an_unchanged_status_poll_notifies_nothing`, `a_moved_height_notifies_the_chain_and_not_the_session`, `heard_moves_without_a_notify`, `crates/host/src/session/node_tests.rs`). A toast takes itself down on its own 3.6 s timer (`Toast::show`, `crates/host/src/session/toast.rs`): one notify up, one down, no tick between. An open node or bell menu ages its rows on its own 1 s timer (`layers::Chrome`), alive only while it is open. A roster read or a load that moved the rail's rows wakes `Rail` on `runtime::changes_channel`, and a seat wakes on its own `wake`: neither waits for a clock. Before, an idle connected app re-rendered each window 1 + 1000/300 + 0.5 ≈ 4.8 times a second from the clocks alone; now once or twice per moved height on a live chain (the poll and the account read it starts), and not at all on a still one. The `renders.<window>` counter above is the measure | | free |
| A phone's motions draw only while they move | `the_stack_moves_while_it_changes_and_never_after`, `the_overlays_come_and_go_and_then_stay_still` (`crates/phone/src/shell.rs`), `under_touch_a_sheet_slides_up_and_down_and_then_stays_still` (`crates/host/src/render/tests/sheet.rs`): a push, a pop, a sheet, an alert and a toast each ask for frames while they move and none after their end | `motion::Tween::frame` (`crates/host/src/motion.rs`) asks for the next frame (`Window::request_animation_frame`) from the render that draws a motion while it runs, never after; nothing else wakes for it, and the frames it asks for draw the window it moves in. A pointer window never moves (`touch_first`), so the desktop's idle counts are as before | `renders.<window>` as above | free |
| `rail()` per roster change | nothing | `Roster::rail` locks the roster, the registry and every seat mutex. `entities::Rail::refresh` calls it once per burst on `runtime::changes_channel` (a roster read that found the list changed, a load installed, a seat claimed, retried or dropped); the bar (`layers::Chrome`), the pane strip (`layers::Strip`, through `panes::label`), the empty panes (`layers::EmptyPane`) and the dialogs (`layers::OverlayLayer`) read the `Rail`'s rows, so an idle app calls it 0 times | H `rail` (W), C `rail.calls` (D) | free (`roster.rs`) |
| Synchronous I/O on the window thread | nothing | `backend::session::read_prefs`/`write_prefs`; `store::answer` and `notify::Center::flush`, timed where they run, on the blocking pool and off the window thread (`io.store.*` per request, one queue per view file; `io.notify_save` once per view redraw or person's action, not per post); `backend::rpc_client` (`noded_client::Client::new`) builds a new `reqwest::Client` per call: once per connection (`Session::connect_answered`, shared by the views, the roster and the sign-in calls), and the status poll one per connect (`Session::status_source`) that it asks through | H `io.<site>` (W) | free |
| RSS | nothing | `libc::getrusage(RUSAGE_SELF).ru_maxrss` (libc is already a dependency): KiB on Linux, bytes on macOS; current RSS from `/proc/self/statm` on Linux only, skipped on macOS. Sampled by the same 1 s task that writes the summary | G `rss.peak`, G `rss.current` (bytes) | free |

Where the shell's biggest window-thread costs sit, for the record, all
verified: wasm ticks and frame decode (`View::tick`, `view::shape`);
deep tree clones on every patch (`view::merge`), change
(`Seat::turn`) and render (`ViewTree::render` clones `root`);
`rail()` once per roster change; `read_prefs` in render paths through
`notify::Settings::load` (the permission bar in `layers::PaneView`, Settings ›
Notifications); file I/O in
the entities' methods (`Prefs::set_*`) and view requests. The `reducer.<domain>` and I/O histograms above
are what will show which of these matter.

---

## 3. The mechanism

### 3.1 The registry (`crates/host/src/perf.rs`, stdlib only)

```rust
//! Performance counters, on with `DUCKTAPE_PERF=1`, read at `GET /perf`.
pub(crate) fn start()                            // first thing in `main`: t0, the switch, the sampler thread
pub(crate) fn on() -> bool                       // one relaxed atomic load

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    View { program: &'static str, instance: u64 }, // the seat key (`seat::mounted`)
    Window(crate::runtime::WindowKey),
    Shell,                                       // startup, reducer, io, rss
}

/// `None` when off: the caller never takes an `Instant`.
pub(crate) fn time(key: Key, stage: &'static str) -> Option<Timer>  // `Timer::started()` for intervals
pub(crate) fn count(key: Key, stage: &'static str, n: u64)
pub(crate) fn gauge(key: Key, stage: &'static str, value: u64) // keeps max and last
pub(crate) fn record(key: Key, stage: &'static str, value: u64) // a sample that is not a time (fuel, bytes)
pub(crate) fn mark(stage: &'static str)          // ms since t0, once
pub(crate) fn suffixed(stage: &str, suffix: &str) -> Option<&'static str> // an interned name, only when on

pub(crate) fn snapshot(by_instance: bool) -> serde_json::Value
pub(crate) fn reset()                            // counters and samples; the marks stay
pub(crate) fn summary()                          // one `perf_summary` line if anything changed
pub(crate) fn retire(program: &'static str, instance: u64) // one `view_perf` line
```

- `Timer` records `elapsed()` on drop into the histogram named by its key.
- The store is one `Mutex<BTreeMap<(Key, &'static str), Metric>>`, a metric
  being a counter, a gauge `{max, last}` or `Samples { n, sum, max, last,
  ring: [u64; 256] }`. `n`, `sum` and `max` cover everything since the last
  reset; p50/p95 come from the ring and cover only the last 256 samples.
  `ponytail:` one global lock, one fixed ring; fine at fewer than a few
  thousand samples a second.
- Stage names are flat and carry their group as a prefix (`tick.call`,
  `fuel.tick`, `frame_bytes`, `host_call.program.query`,
  `io.read_prefs`, `reducer.pane`), so
  a key's JSON is one object of stage → value, the same in `/perf`,
  `perf_summary` and `view_perf`.
- Keys are `&'static str`: program names are interned already
  (`runtime::intern`), stage names are literals.
- Keyed by **(program, instance)**, not program: the seat registry is
  `(program, instance)` (`seat::mounted`, `Seat::new`), and two
  windows can show the same view. The seat carries its instance
  (`Mounted.instance`, `View.instance`), so the loader thread and the
  window thread write under one key; a preloaded seat's load stages land
  under instance 0 until a tab claims it. `/perf` aggregates by program
  unless `?by=instance`.
- Why not on `View`: stats must survive a swap and cover load stages that
  run before the `View` exists. The registry is a leaf lock; reading it
  never takes a seat lock.
- Windows are keyed by `WindowKey` (`crates/host/src/runtime.rs`). The door names
  windows `console`, `console2`, … (`Windows::served`: the console
  `console`, any other `console<key>`), each for its life, and the
  snapshot carries both.

**Cost when off.** `on()` is an atomic load. `time` returns `None` before
touching the clock; `count`/`gauge`/`record` return before the lock. ducktape-70 reports that
its temporary helper's `span()` took `Instant::now()` unconditionally and
tested the switch on drop (never committed, so not checked here); the
permanent version must not copy that.

**Cost when on.** Two `Instant::now()`, one lock, one map lookup and an
O(1) ring write per sample. The node-count walk and picture-byte sums run
only when on and only when the tree changed.

### 3.2 One tracing target

- `ducktape::perf` carries the per-event debug stream: the per-tick fuel
  event in `View::tick`, plus one debug event per registry sample.
  Callsite-filtered, so it costs nothing unless
  `RUST_LOG=ducktape::perf=debug` (the filter is `info` plus `RUST_LOG`,
  `install_log`). There is no `ducktape::fuel` target and no alias.
- `view_load` (`LoadTiming::log`) is on this target as well, with `blob`,
  `code`, `instantiate_ms`, `restore_ms`, `snapshot_ms`, `snapshot_bytes`,
  `lock_wait_ms` and `install_ms`, and is logged after install rather than
  before it. Nothing in qa reads the old field names.

### 3.3 The door: `GET /perf`

- Route: `("GET", "perf")`, `("POST", "perf/reset")` and
  `("GET", "perf/frames")` (§3.5) in `ax::http::route`, listed in its 404
  endpoint list; `Request::Perf`, `Request::PerfReset` and
  `Request::PerfFrames` in `crates/host/src/ax.rs`; the CLI verb
  `ducktape-app ax perf [--by instance | --reset]` and `ax perf frames` in
  `ax::http::request` (`--reset` sends the POST). `POST /perf/reset` clears the
  counters and samples (the startup marks stay); `GET` never mutates.
- `POST /key` with `"delta": false` is the one press that reads no tree
  (§4.3), so it leaves `a11y_on` as it found it.
- **It must not draw.** `ax::actions::current` turns a11y on at the first
  read and calls `window.draw(cx)` on every read; each such draw renders
  the root and the pane views once (`door_draws`), while every cached
  layer and tree that did not move hits. `/perf` is answered in
  `ax::answer` from `perf::snapshot()`; its one window access reads
  `is_a11y_active` (and, with `perf-deep`, the profiler's histograms) and
  never draws.
- Reply shape: one flat object of stage → value per key. A counter is a
  number, a gauge `{max, last}`, a histogram `{n, sum, mean, p50, p95,
  max, last}` (µs for times). Views by program, or by `program/instance` with
  `?by=instance`; windows by `WindowKey` number with the door's `name`
  beside it; `startup` the marks in ms since `t0`:

```json
{ "on": true, "since_ms": 123456, "a11y_on": false,
  "startup": { "log": 3, "gpui": 41, "fonts": 60, "boot": 70, "window": 190, "connected": 800, "desk": 1500, "first_seated.chat": 1700 },
  "views": { "chat": { "program": "chat",
      "ticks": 412, "busy_ticks": 3, "draws": 900, "renders": 415, "faults": 0,
      "fuel.tick": { "n": 412, "p50": 4100000, "p95": 31000000, "max": 71800000 },
      "tick.call": {...}, "tick.decode": {...}, "merge": {...}, "replace": {...}, "render": {...},
      "layout.request": {...}, "layout.solve": {...}, "prepaint": {...}, "paint": {...},
      "frame_bytes": {...}, "events_bytes": {...}, "snapshot_bytes": { "max": 20480 }, "memory": { "max": 12582912 },
      "picture_bytes": {...}, "view_bytes": {...}, "nodes": { "max": 1900 }, "truncations": 0,
      "frame.full": 3, "frame.patch": 90, "frame.unchanged": 319, "requests": {...}, "cancels": {...}, "backlog": {...},
      "host_call.program.query": { "n": 20, "p50": 9000, "p95": 40000, "max": 90000 },
      "fetch": {...}, "fetch.disk": 1, "compile": {...}, "compile.memory": 1, "instantiate": {...}, "fuel.instantiate": {...},
      "snapshot": {...}, "restore": {...}, "init": {...}, "first_frame": {...}, "install.lock_wait": {...}, "install": {...}, "first_tree": {...} } },
  "windows": { "1": { "name": "console", "renders": 240, "renders.chrome": 3, "renders.panes": 240, "renders.pane.0": 240, "renders.dot": 230,
                      "frame.render": {...}, "switch": {...},
                      "gpui": { "us": { "dirty_to_present": {...}, "draw": {...}, "present_interval": {...}, "input_latency": {...} } } } },
  "shell": { "reducer.connect": {...}, "reducer.pane": {...}, "io.read_prefs": {...}, "io.store.get": {...},
             "rail": {...}, "rail.calls": 900, "figure.frame": {...}, "figure.interval": {...}, "roster": {...},
             "door_draws": 0, "rss.peak": { "max": 400000000 }, "rss.current": { "last": 350000000 } } }
```

- `"a11y_on"`: true when a served window has a11y active (`Window::is_a11y_active`),
  as a door read or an assistive client leaves it: such a window builds its
  accessibility tree on every draw, and its cached layers and trees replay
  their nodes (§4.3).
- `"gpui"` per window only with `perf-deep` (§3.5), µs from nanosecond
  histograms kept since the window opened, not since the last reset;
  `door_draws` counts the door's own draws for the process,
  since `ax::actions::current` has no window key.
- `misses` and `hits` are derived by the reader: `renders` and `draws`
  per view.
- Off: `{"error": "perf is off: launch with DUCKTAPE_PERF=1"}` with status
  409, so a gate fails loudly instead of passing on empty data.
- Phones: the iOS simulator passes it as `SIMCTL_CHILD_DUCKTAPE_PERF=1 xcrun
  simctl launch ...`; Android as an extra, `am start -e DUCKTAPE_PERF 1 ...`
  (`MainActivity` sets it in the process environment before Rust starts;
  read once a process, so a launch that only brings the running app to the
  front changes nothing).
- Access as for every door call: loopback only, bearer token from the door
  file (`ax::http::open`).

### 3.4 app.log summaries

- One `perf_summary` info line every 10 minutes if anything changed (the
  `perf` sampler thread, which also reads RSS each second), and once from
  `cx.on_app_quit` in `shell::launch::run` — the one hook every quit path
  reaches (`Windows::quit` runs only for the tray's and the menu's Quit).
- One `view_perf` info line per instance when it retires — swap, retry and
  roster removal all drop the old `View`, so it is `impl Drop for View`,
  skipping instances whose `installed_generation` is `None`.
- Same stable field names as the `/perf` JSON, so a log line and a door
  reply are the same numbers.

### 3.4a Views reading it: `perf.views` and `perf.record`

Both need the view's manifest to declare the `perf` capability, which the
person sees in what the view may do: they tell one view about every other.

- `perf.views` (`PerfAsk { after, limit }` → `PerfPage`) answers a view the
  registry's rows of the seats open now (in the networks' seat registries) in
  (program, instance) order, `limit` (at least 1) of them after `after`, with
  `next` naming the last when more follow (`perf::seats`,
  `runtime/kernel/perf.rs`). A closed seat's rows stay counted, for `/perf` and
  a swap, and go unlisted. It answers on the kernel runtime (`spawn_reply`),
  off the asking seat's lock, since reading the seat registries must not wait
  under it. Each seat's row: `memory` (gauge, last),
  `fuel.tick`, `tick.call`, `frame_bytes`, `events_bytes` and `render` as
  count, sum and max, and every `host_call.<kind>` histogram as its kind's
  time. The page also says whether the counters are on and the app's own
  memory, read at the ask from the shell's `OsServices::memory` (the
  footprint on macOS and iOS, resident pages on Linux and Android, none where
  the shell reads none).
- `perf.record` (`()` → `bool`) holds the counters on while the view holds
  the subscription (`perf::watch`, a `Watching` in `View::record_holds`):
  the switch is on while `perf::switch` says so or any hold is held, and a
  view's holds go with its cancel or with the view. The This app view
  (programs-lab `this-app-view`) holds it while open, so its figures need neither `DUCKTAPE_PERF=1` nor
  Debug mode.

### 3.5 Deep dives (dev only)

- **`perf` on Linux.** `DUCKTAPE_WASM_PROFILER=perfmap|jitdump` sets
  `Config::profiler(ProfilingStrategy::PerfMap | JitDump)` in
  `view::engine`. The strategy is not part of the compile-cache key
  (`HashedEngineCompileEnv` in wasmtime's `compile/code_builder.rs` hashes
  the compiler triple, flags, isa flags, tunables, features, `wmemcheck` and
  `module_version`), so the disk cache stays warm and every module registers
  with the agent, cache hits included. wasmtime's `profiling` feature is in
  its defaults.
- **`GuestProfiler` (Firefox-profiler JSON).** `DUCKTAPE_WASM_PROFILE=<program>`.
  It needs `Config::epoch_interruption(true)`, a ticker calling
  `Engine::increment_epoch`, `Store::set_epoch_deadline` in `view::arm`
  and `Store::epoch_deadline_callback` to call `GuestProfiler::sample` and
  continue; `GuestProfiler::finish` writes the file. `epoch_interruption` is
  a **tunable**, so it is in the cache key: the one process-wide `Engine`
  compiles every view cold while this is on, and every `arm` needs the
  deadline. Keep it a dev flag. If the owner adopts a real time budget (§7),
  epoch interruption is always on and this cost disappears.
- **Names.** Shipped views are stripped and `wasm-opt`'d
  (`programs/tools/view-gate.sh` → `optimize-view.sh`); `make wasm-why
  V=<view>` in programs keeps names and skips `wasm-opt`. Use it for *where*
  time goes, not *how much*. It can only be seated through
  `DUCKTAPE_VIEWS_DIR`, and override loads are always `Fresh` and log no
  `view_load`, so the swap/snapshot/restore path cannot be profiled that way.
- **Not `Store::call_hook`.** It needs wasmtime's non-default `call-hook`
  feature.
- **gpui histograms.** The app feature `perf-deep = ["gpui-kit/profiler"]`
  (owner, §7) reads `Window::frame_duration_snapshot` and
  `Window::input_latency_snapshot` into each window's `"gpui"` object in
  `/perf` (`ax::gpui_perf`), and polls a `HangDetector` over
  `App::foreground_journal` once a second (`shell::launch::first_present`)
  until it latches the `first_present` startup mark. gpui's histograms
  cover the window's whole life: `POST /perf/reset` does not clear them.
  `cargo build --features perf-deep`; a default build has none of it.
- **Per-frame times: `GET /perf/frames`** (`ax perf frames`, perf-deep
  builds only; others answer 409). The first read turns on gpui's frame
  trace (`profiler::set_trace_enabled`) and starts a collector; each read
  answers every frame event since the read before: `frames`, one per window
  draw (`window`, `at_ms` from the first read, `draw_ms`, `layout_ms`,
  `prepaint_ms`, `paint_ms`, `dirty_ms` from the first invalidation,
  `invalidations`), and `presents`, one per frame handed to the platform
  (`window`, `at_ms`, `present_ms`), with `now_ms`. Frames over 16.7 ms and
  the longest gap between a window's presents are the stutter a histogram
  hides (J-739); a game stepping once per redraw, as Arcade does, steps once
  per present. gpui keeps the events in a 16 MiB ring, so a reader that
  falls far behind loses the oldest; trace collection stays on until the
  app quits.

---

## 4. Budgets and the qa gate

### 4.1 Ceilings the app enforces

| Ceiling | Value | Effect |
|---|---|---|
| `memory.view_bytes` (`prefs.json`, `ViewLimits`) | the device's most unless set: 4 GiB, or less where the device holds less: the process's limit where the OS sets one (iOS), else physical memory | trap on grow |
| `MAX_DEPTH` (view-wire) | 64 | a deeper frame does not decode → fault |

### 4.2 Initial budgets

Measured so far (fold in, attribute, do not over-trust):

- Fuel, heaviest ticks, #291 (`3a2d63c3`, 2026-09-24): chat ~72M, forge
  ~45M, explorer ~26M. A manual
  per-tick fuel trace, screen and stage not recorded, before the qa gate
  existed.
- Explorer, qa's `a11y-census` on a freshly seeded stage (`kit up`,
  `kit seed`, the seed inside the 1,000-block window). Until programs#267
  the heaviest tick was one render of the Transactions page, 50 rows and
  1,074 wire nodes (`nodes.max`). `fuel.tick.max` read 111.95–114.43M in
  all 89 such runs on record before programs#232 (2026-09-29 to 10-01).
  programs#232 (`62e52242`) made the SDK's diff move a replaced subtree
  instead of copying it:
  96,763,257 in the census at the `dev` heads (2026-10-01: app `cf8384cd`,
  programs `62e52242`, qa `24a1e33a`), and 96.7–96.8M in every seeded
  census on record until the SDK fix campaign (2026-10-03 and 10-04). Since
  programs#267 the page is a window of the rows shown, 696 nodes, and the
  explorer reads 31.4–33.7M (rule 2 below).
  Without the seed the explorer reads less: 18.8M at 218 nodes when every
  block in the window was empty (2026-09-29), 57–59M at 394 nodes once the
  seed had aged out of the window, and 53–61M at 467–468 nodes in
  `perf-drive`, which never opens Transactions. #291's 26M fits a
  near-empty window.
- #347 (`193c9a21`), seeded stage, three windows, Xvfb, measured with
  ducktape-70's temporary spans before and after the fix. These replace the
  earlier `view_tree.render` ~2.9 ms figure, which was taken with the cache
  broken:

  | | before #347 | after #347 |
  |---|---|---|
  | full view redraws per window switch | 57–67 | 11–14 |
  | drawing time per frame | 11–12 ms | 2.5–3.5 ms |
  | idle drawing over 5 s | 979 ms | 334 ms |
  | idle frames/s (status-dot pulse, motion on) | ~20 | ~20, now cheap |

  Root causes, both "cached view trees never stayed cached": an id-less
  container measured on its named ancestor's path and flagged a change
  ~2,900 times per 2 s (`ViewTree::measure`, gone since: nothing records a
  node's bounds, and only a node that claims has a canvas over it,
  `ViewTree::reveals`, `crates/host/src/render/layout.rs`);
  gpui-base's selection sweep sent `SelectionChanged(None)` every frame and
  `refresh_window_on_change` refreshed the window on each (now
  `refresh_on_change`, `crates/host/src/render/text.rs`). The 57–67 / 11–14, 11–12 /
  2.5–3.5 ms and 979 / 334 ms figures and the ~2,900 count are the PR's;
  the rest of the idle story is ducktape-70's session. Wall numbers are one
  rig, one run: **report-only until three baseline runs on the reference
  rig.**
- members-view sits at 98.5% of its wasm size limit (owner's number; the
  programs tooling enforces no limit — `tools/view-gate.sh` prints
  `name  bytes` and nothing else). Its top
  view-side cost is `view_wire::Node` serialize/clone/eq. The host cannot
  time view encode, but it sees the result: track `bytes.view` (the
  `view_section` length per load) and `bytes.frame` per tick as D metrics,
  and `tick.call` as the encode time's upper bound — the view settles,
  diffs and encodes inside the one `Exports::tick` call, so `bytes.frame`
  and `tick.call` together are the tracked pair.

Rules, in `qa`'s `perf-budgets.json`, keyed by program and by window:

1. **Hard ceiling**: 50% of each kill ceiling, every view: memory max
   ≤ 32 MiB (half the 64 MiB `memory.view_bytes` default it was set under).
2. **Regression budget**: baseline × 1.25 on the D metrics — fuel max and
   p95, frame bytes max, nodes max, requests max, truncations, snapshot
   bytes, memory max, picture bytes, view bytes — refreshed from a green
   run on `dev`. For `fuel.tick.max` a run is green when the steps that
   produce the metric pass, whatever AX audits fail elsewhere in it.
   Starting points (#291's trace): chat 72M → 90M, forge 45M → 56M,
   explorer 26M → 33M. All three are census readings now (below): chat
   15M, forge 3.5M, explorer 8M. Gate on `max` and
   counts since the last reset, never on equality: inputs vary with when
   replies and blocks land.

   The procedure for a refresh. Bring up a fresh stage and seed it
   (`kit up`, `kit seed`), run qa's `a11y-census` with the app and the
   views at the `dev` heads, and read `views.<program>.fuel.tick.max` from
   the end snapshot in the run's `perf.jsonl`. The run is green for a
   view's metric when that view's steps pass (for the explorer: "open the
   Transactions page" and "audit Explorer: transactions"), and it is an
   explorer baseline only when it drew the full Transactions window:
   explorer `nodes.max` 696 today, and a run far under that had a seed
   that had aged out of the window. A reading moves from run to run with
   when replies and blocks land: the explorer's follows the largest event
   payload one tick takes (`events_bytes.max`: 48.8 kB read 31.4M and 54.1
   kB read 33.7M below), so the baseline is the largest of at least three
   runs. The budget is that reading × 1.25, rounded to the million.

   Refreshed 2026-10-05, after the campaign's second part (bytes cross
   the wire as a bin, programs#269; a lowered node costs what it sets,
   programs#270; the views build at `opt-level` 3, programs#271): the
   largest of seven seeded censuses of this code line, the last at the
   `dev` heads (app `7bb30f7b`, programs `9c51ad01`), every run 94 of 94
   steps. Chat 11,974,346 × 1.25 = 15M, explorer 6,528,779 × 1.25 =
   8M, forge 2,764,051 × 1.25 = 3.46M, kept at 3.5M: a whole million
   is a third of it. They replace 37M, 42M and 11M. The explorer's
   reading moves little now (6.50–6.53M across the seven).

   Before that, 2026-10-04, after the SDK fix campaign: the largest of five
   seeded censuses of this code, four on the branches before the merge and
   the last at the `dev` heads (app `72555218`, programs `b650bebf`, qa
   `39aab414`), every run 94 of 94 steps. Chat 29,856,561 × 1.25 = 37M (746
   nodes), forge 8,626,202 × 1.25 = 11M (252 nodes), explorer 33,669,182 ×
   1.25 = 42M (696 nodes; 31.4–33.7M across the five). They replace 90M and
   56M (#291's trace × 1.25) and the explorer's 121M (96,763,257 on
   2026-10-01). The last two moves, each read in a census: a node names
   its style by an id into one table per tree (programs#265: chat 34.0M →
   27.5M, forge 12.1M → 8.7M, explorer 51.0M → 31.8M), and chat keeps a
   window of rows from its first frame (programs#267: 27.5M → 29.8M, 568 →
   746 nodes) while the explorer's Transactions page became a window of
   the rows shown (1,074 → 696 nodes).

   What holds a view's fuel: its budget alone (a tick 25% over the
   baseline is reported). Nothing in `perf-budgets.json` reports a
   regression under 25%, and of this rule's D metrics the file holds only
   the fuel max, for chat, forge and the explorer: no other view's fuel is
   judged.
   `--perf-baseline <run-dir>` (§4.4) is the
   check that compares every D metric with a recorded run (fuel p95 and
   nodes max among them), and no census run passes it today. Every line
   here is a report: `breach_fails_the_scenario` is false.
3. **Idle budget**: after a scenario settles, two 2 s windows, each a
   `POST /perf/reset`, 2 s with **no door calls**, then `GET /perf`:
   first the **animations** window, motion on; then the **idle** window,
   motion reduced (the runner asks through the door, `POST /motion
   {"reduce": true}`, ax-door builds, and lets the ask's own frame draw
   before the reset: 0.5 s, since the ask redraws every window, and a
   wake armed before it draws once more and arms nothing; it takes the
   ask back after). In both windows:
   - `busy_ticks == 0`;
   - `ticks ≤ clock items + block-subscription items + 1`. A clock gives
     at most one item per redraw (`kernel::ticked`, `crates/host/src/runtime/kernel.rs`); `program.changes`
     delivers one item per block that wrote to the program, `chain.heads` polls
     at half the node's block time and delivers one item per block
     (`kernel::node::changes`, `heads`);
   - `renders ≤ ticks + 2` per view, because a tick that gave the tree
     something to draw notifies the ViewTree in `Seat::turn`; an unchanged
     tick does not. Renders far above ticks is a
     notify loop: the #347 class of bug, and this is its regression gate
     (§4.3);
   - per window, its layers (§5 names the view each counts):
     `renders.chrome` ≤ seconds / 2 + 2 (at most a new height per 2 s
     status poll; the dot is the bar's sibling, so a pulse leaves the bar
     cached); `renders.pane.<n>` ≤ root `renders` (a `PaneView` is
     uncached and draws with the root, never more); `renders.overlays`
     and `renders.toast` ≤ 2; a view's `draws` ≤ root `renders`;
     `door_draws == 0`. In-process, on the same counters:
     `a_pulse_re_renders_the_dot_and_not_the_chrome`,
     `a_still_chain_draws_no_frame`, `a_pane_wake_leaves_the_chrome_alone`
     and `a_toast_re_renders_its_layer_only`
     (`src/shell/layers/root_tests.rs`). Preconditions, or a healthy app
     fails: no text field focused (a focused field's caret
     blinks every 500 ms, gpui-base 0.7, and each blink draws the field's
     cached ancestor, its layer or its view's tree, and the root: the idle
     recipe Tabs the keys onto a button first); no menu open (the node
     menu and the bell tick their ages every second, and the node menu's
     pulse draws the bar); and the node answering (the disconnected bar
     pulses in the footer, `renders.toast`). An empty pane is no
     precondition: with motion reduced its Spin figure stops and the
     window draws nothing (`a_still_desk_draws_no_frame`,
     `src/shell/panes_tests.rs`), and with motion on its frames are the
     animations line's. A rail row saying `Loading` is no
     precondition either: no frame loop waits on it (the seat wakes on its
     own `wake`, the rail on `runtime::changes_channel`). Measured,
     release, Xvfb 1280×800, the stage seeded at 1 s blocks, Forge open
     with the keys on a button,
     5 s windows (the idle probe, 2026-09-30), on the s12 build (#403,
     `cab059c6`), three runs per setting: motion off root 2, 2, 3 (a frame
     per status poll, each moving the height at 1 s blocks; the third
     window caught three polls); motion on 107, 107, 105 (about 21 a
     second: the pulse alone, before the shared grid);
     `renders.chrome` 2, 2, 3 motion off and 2 in every motion-on run;
     `renders.pane.0` and forge `draws` equal to the root in every run;
     forge ViewTree `renders` 0 on 0 ticks; `renders.overlays`,
     `renders.toast` and `door_draws` 0.
   - **Idle**, the idle window's root: **idle means zero frames** of the
     window's own, and any such frame is a bug. A frame the bar draws for
     a new height (the 2 s status poll on a live chain, and the account
     read it starts) or a view's tick draws is something that moved, not
     the app idling, so per window, root `renders.<window>` ≤
     `renders.chrome` + every view's `ticks`, with no slack. The ticks are
     every view's in all windows: a snapshot does not place a view in a
     window, so a ticking view in one window lends the others room.
   - idle drawing time per 5 s ≤ 500 ms (334 measured, motion on),
     report-only.
   - **Animations**, the animations window's root: per window, root
     `renders` ≤ (30 + 3) × seconds. 30 is the designed animations'
     declared fps (the pulse's 30, the figure's
     `figure::FPS`); they share one frame grid, so together they draw 30
     frames a second, not 30 each. The slack, 3 a second, is six frames
     in a 2 s window, each named: one grid line more than 30 × seconds
     (the window holds the lines at both ends); up to three frames off
     the grid that the bar's line already allows (a new height per 2 s
     status poll, seconds / 2 + 2); and two for a split wake (measured while the
     dot and the figure woke on timers, which expired microseconds apart
     and now and then drew apart; on the host's frame clock both are due
     in one frame, and the slack stays until a census shows it unused: gpui-pre#17 named the risk, and one
     census window below drew 63 with the figure at 60 and one new
     height). It stays far under the 30 more a second that a second,
     unshared clock would add (two clocks out of phase each draw their
     own frame). A ceiling, not a detector: on a box whose wakes
     run late, two unshared clocks can stay under it. What an animation
     frame redraws is judged by the lines above, in this window too: a
     pulse that dirties the cached bar breaches `renders.chrome`, and a
     cached view tree redrawn on each frame breaches `renders ≤ ticks +
     2`. Measured by the
     census (release, Xvfb 1280×800, a seeded stage at 1 s blocks, the
     empty desk at its end, 2 s windows, 2026-10-01): with the dot and
     the figure on the grid, three runs, root 61, 63 and 60 (the figure's
     `renders.empty` 60 in each, `renders.chrome` 1, no view), and with
     motion reduced root 1 in each, the bar's frame for a new height
     (`renders.chrome` 1), so zero idle frames; with the figure still on
     its own 33 ms timer, two runs, root 82 and 81 (the figure 42 and 41),
     over the line.
   - **Shared frames**, the animations window, the detector the line
     above is not: per window that has the empty pane's figure
     (`renders.empty`), root `renders` − `renders.empty` ≤
     `renders.chrome` + every view's `ticks` + 2 × seconds. The figure
     and the dot wake on one grid, so the root draws no frame the figure
     does not, but for what moved and a split wake. Each root frame the
     figure does not draw is named: the bar's frame for a new height
     (`renders.chrome`, counted exactly); a view's tick (counted,
     every view's in all windows, as in the idle line); and a split wake
     (the dot's and the figure's wakes for one grid line drawing apart), 2
     a second, four in a 2 s window, twice the most measured. Measured,
     root − figure − chrome per 2 s: on the shared grid 0, 2 and −1 (the
     three runs above) and 0 (the census that landed the grid, root 61,
     figure 60); with the figure on its own clock 39 and 39 (the two runs
     above), and 31 in a dev census on a slower run (root 63, figure 31,
     chrome 1, motion on). A second, unshared clock adds about the
     figure's own frame count, whatever the box's speed, so where two
     clocks read 63 / 31 or 56 / 28 per 2 s and pass the ceiling, this
     line reads 32 or 28 against 4 + `renders.chrome`. Blind spot: a
     window with no `renders.empty` (a desk whose panes all show views)
     is not judged by this line; only the dot animates there, and only
     while the node reconnects or is away, so there
     is nothing to share, and the ceiling above is its only animations
     line. Like any count, it sees two clocks only while they run apart:
     two that happen to lock in phase share frames and pass, so the
     deterministic guard stays the test-clock tests that start them out
     of phase (`the_breath_and_the_figure_share_frames`, gpui-pre
     `test_max_fps_animations_started_apart_share_frames`). The perf gate
     judges it (`perf-budgets.json` `shared_frames`).
4. **Switch budget** (the keys-only scenario, §4.3): full view redraws per
   window switch (`misses` delta) ≤ 20 per window (11–14 measured; 57–67 was
   the bug); drawing time per frame p95 ≤ 6 ms, report-only (2.5–3.5
   measured).
5. **Wall clock**: report only under Xvfb (qa's rig is Xvfb: `walk.py`),
   apart from an absolute hang ceiling: no single
   `frame.render`, `reducer.*` or `tick.call` sample ≥ 250 ms in the steady
   phase. Proposed, to be set from recorded runs: reducer p99 ≤ 2 ms,
   `io.*` p99 ≤ 2 ms, `figure.frame` p95 ≤ 2 ms, `switch_ms` p95 ≤ 50 ms,
   `startup.desk` ≤ 3 s with a local node.
6. **RSS peak** ≤ baseline × 1.2.

**Caveat on every qa number.** The door turns a11y on at its first read and
draws on every read (`ax::actions::current`), and a `wait` polls every
50 ms (`ax::answer`, `POLL`). A read's draw renders the root and what moved, and
every cached layer and tree replays with its nodes (§4.3), so a
door-driven run's render counts carry the root's render per read. The idle window must still contain no
door reads, and `door_draws` is reported so a reviewer can see how much of
a window's render count is the door's. `perf-switch` keeps its no-read
press: it measures what a person sees.

### 4.3 The a11y cache

Published gpui-pre 0.3.9 replayed no accessibility node from a reused cache
(spike r13), so the host once drew every layer and view tree uncached while
a11y was active. The pinned fork replays them (`Window::reuse_prepaint` →
`a11y.reuse_range`), so layers and trees stay cached under a11y as without
it (`under_a11y_an_unchanged_pane_replays_from_its_cache_and_keeps_its_nodes`):
an unchanged pane neither renders nor lays out again, and its nodes keep
their ids and places. A window with a11y on still builds its accessibility
tree on every draw; `/perf` reports it as `a11y_on`. What the uncached draw
used to cost follows, as measured then. Its price, measured on the
desktop runner for two panes (`root_tests::a11y_frame_cost`, a release
build): a drawn frame costs p50 1.25 ms for 120 rich-text rows on screen
against 0.23 ms cached, and 3.9 ms for 480 rows against 0.47 ms; idle still
draws nothing. While something animates (the pulse, the Spin figure: 30
frames a second on the host's clock), each of its frames redraws every layer,
about 12% of a core for 480 rows (30 × 3.9 ms). What a read costs is one render of every layer, which the
idle window and the switch budget must not count; there is no app-callable way to turn a11y
back off (`gpui:src/window.rs` has `activate_a11y`, and deactivation
belongs to the platform adapter), so those two keep a door-free window:
the no-read press below and `a11y_on`.

Design:

- `/perf` never draws and never activates a11y (§3.3), and reports
  `a11y_on`.
- Cache-independent D metrics — fuel, bytes, nodes, requests, ticks,
  truncations, memory, faults — gate in the same launch as any scenario.
- Cache-dependent metrics — `misses`, `hits`, full redraws per switch, idle
  drawing — gate from any reply; a door read adds the root's render. They get their own
  keys-only scenario, `perf-switch`: launch, connect, open three heavy views
  (chat on a busy channel, forge, members) by keyboard alone, switch windows
  twice by keyboard, idle 5 s, `GET /perf`. Its budgets are rule 4 and the
  idle drawing line above.
- **Today's `/key` is not keys-only.** `Request::Key` in `ax::answer` reads
  every window's tree before the press (to pick the window and compute the
  delta) and `settle`s on tree reads after it, so it activates a11y like
  `/tree`, `/act` and `/wait`; so do `/keys` and `/drag`. The scenario needs
  a press that reads nothing: a `POST /key` body flag (`"delta": false`, say)
  that skips both reads and answers `{}` — in `crates/host/src/ax.rs`, which is free —
  or OS-level key injection on the rig's Xvfb. This document picks the flag.
  With `window` named, `keyboard_window` already resolves the handle from the
  door's window list (`Windows::served`) without a tree; unnamed, it
  finds the focused node in the tree it just read, so the flag makes
  `window` required (falling back to the first window, as it does today).

  **Landed (`perf/key-no-read`).** `Key` in `crates/host/src/ax.rs` has `delta`, true
  unless the body says `"delta": false`. With it false, `answer` presses
  through `press_keys` and answers `{}`: it calls neither `read` nor
  `settle`, so a11y stays off and the door draws nothing (`door_draws`
  stays put; `deadline_ms` goes unused). `keyboard_window` gets no nodes,
  so `window` names the window, and an unnamed press goes to the first
  window served (no focused node to look for); `window` is not made
  required, since the first window is what a rig with one console wants.
  `ducktape-app ax key <keys> --no-read` sends it. Tests:
  `ax::tests::a_press_without_a_read_keeps_a11y_off` (the key reaches
  the window, a11y off after the press, `/perf` `a11y_on: false`; a tree
  read flips both), `ax::http::tests::key_route_parses_the_no_delta_flag`
  and `key_cli_words`. `/keys` and `/drag` still read.
- Recommended default for the owner (§7): the extra scenario plus the
  no-read key, not a door launch mode.

### 4.4 The gate

- **Where**: at the end of each scenario, not as a new step kind (an
  unknown kind fails at load): after the step loop of `Walk.run_one` in
  qa's `walk.py`.
- **How**: `POST /perf/reset` at scenario start; at its end `GET /perf`
  through the door client (`Door.call` in `walk.py`), then the animations
  window and the idle window (§4.2 rule 3), each ended by a `GET /perf`.
  Write the three as a `perf.jsonl` line beside `transcript.jsonl`; put
  the breaches in the scenario's result.
- **Failure**: an over-budget D metric or a steady-phase hang fails the
  scenario as `perf-over-budget <program|window> <metric> <value> > <budget>`.
  Oracles cannot do this: they see trees and context, not the door.
- **Baseline**: `--perf-baseline <run-dir>` fails any D `max` above 1.25 ×
  baseline; a green run on `dev` refreshes it.
- **Rig**: `DUCKTAPE_PERF=1` beside `DUCKTAPE_AX_DOOR=0` in `walk.py`'s rig.
- **A scenario that drives the gate** (`scenarios/perf-drive.json`): connect to the local node, open every
  program in the rail, switch panes and windows across all of them, type
  into chat, open forge with a large file, settle, then the idle window.
  This covers load (fetch/compile/init), swap (a view redeployed mid-run;
  `kit seed` fills a stage with data and deploys no view), tick, switch and
  idle in one pass.
- **`cargo test` counts**, already in CI. An idle ViewTree renders zero
  times across N frames (#347's `an_unchanged_view_tree_is_not_drawn_again`
  in `crates/host/src/render/tests/layout.rs`, on the `cfg(test)` field
  `ViewTree.renders`). A seated view drawing #347's tree shape renders no
  more than it ticks, read off the registry's `renders` and `ticks` as
  `/perf` serves them (`an_idle_view_renders_no_more_than_it_ticks`,
  `crates/host/src/runtime/seat/entity_tests.rs`): undoing #347's selection fix fails it.
  Undoing its layout fix does not — under the test scheduler a notify from
  inside a draw is cleared with that frame — so the bounds assertion in
  #347's own test guards that one. Also counts: a redraw of the desk with
  nothing in the pane changed renders no ViewTree
  (`a_desk_redraw_with_nothing_changed_renders_no_view_tree`,
  `src/shell/panes_tests.rs`, on the registry's `renders` for a seated view,
  the cached path); a status poll that finds the chain where it was draws
  no window (`a_still_chain_draws_no_frame`, `src/shell/layers/root_tests.rs`,
  on the window's `renders` and every layer's); a still figure asks for no frames
  (`a_still_figure_asks_for_no_frames`, `src/shell/spin.rs`, older than
  this document). Times are flaky under the test scheduler; counts are not.

---

## 5. Rollout

**Phase 0 and phase 1 — landed 2026-09-28 (`perf/registry`), the owner's
GO for both together.** The sessions that held the view files
(ducktape-70, ducktape-a3) had merged, so both phases went in one branch.

Phase 0, as listed:
- `crates/host/src/perf.rs`: switch, registry, `snapshot`, `reset`, `mark`, the
  sampler thread (RSS each second, `perf_summary` every 10 minutes),
  `perf_summary` on `on_app_quit`.
- `GET /perf`, `POST /perf/reset`, `Request::Perf`, `Request::PerfReset`,
  `ax perf [--by instance]` (`crates/host/src/ax.rs`, `crates/host/src/ax/http.rs`), answered
  without a draw.
- Shell hooks: startup marks (`lib.rs`, `shell/launch.rs`,
  `shell/windows.rs`, `crates/host/src/session/node.rs`, `first_seated` in
  `seat/entity.rs`); the entities' `reducer.<domain>` timers (the
  reducer's own `dispatch` timer went with it); `WindowRoot::render` `frame.render` and `renders` per window
  (the root is uncached: every layer's miss draws it once);
  the bar, `renders.chrome` (`layers::Chrome`, cached: a count is a miss);
  the launcher screens, `renders.launcher` (`layers::LauncherLayer`,
  uncached: it draws with the root, which draws for `Screen` and `Prefs`,
  and for `Session` and `Account` through the launcher); what opens over
  the desk, `renders.overlays`: `layers::OverlayLayer` (Spotlight,
  Settings, "Add a device…"; cached over `Overlays`, `Spotlight` and the
  slices they read, a miss per keystroke in Spotlight's field, which is its
  child); the footer, `renders.toast`
  (`layers::ToastView`, cached: a toast or the node's answering moving is a
  miss); the node's breath, `renders.dot` (`layers::StatusDot`, uncached:
  it draws with the root, and each of its pulses draws the root);
  the pane layer, `renders.panes` (`layers::PaneLayer`),
  `renders.pane.<n>` (the `layers::PaneView` at layout index `n`) and
  `renders.strip.<n>` (its cached `layers::Strip`), and
  the pane bodies the app draws, `renders.empty` (`layers::EmptyPane`: the
  bare desk or an empty window) and `renders.help` (`layers::HelpPane`) per
  window;
  the `switch` timer from `pane_message`, `Windows::raise` and the activation
  observer to the next frame; `Spin::render` `figure.frame` and
  `figure.interval`; `rail` and `rail.calls`; `io.read_prefs`,
  `io.write_prefs`, `io.store.get`, `io.store.set`, `io.notify_save`,
  `io.rpc_client`.
- View hooks: blob source and view bytes (`backend/views.rs` hands the
  source back with the bytes), `host_call.<capability>.<operation>`
  (`kernel/node.rs`, one literal stage per `kernel::answer`
  arm), `backlog` (`Replies::drain_into` answers the count), `install` and
  `install.lock_wait`, the `view_perf` retire line (`impl Drop for View`)
  and `view_load` after install (`seat.rs`), `roster`, `picture_bytes`
  (`Pictures::bytes`).
- Same PR: the runtime module doc no longer claims a time budget;
  ARCHITECTURE.md follows.

Phase 1, as listed:
- `View::tick` split (`tick.call`, `tick.decode`, `merge`), the fuel
  event on `ducktape::perf`, `frame.{full,patch,unchanged}`,
  `frame_bytes`, `events_bytes`, `nodes`, `requests`, `cancels`,
  `truncations`, `memory`, `faults`, `ticks`, `busy_ticks`
  (`view/requests.rs`); the load-stage split with fuel per call and
  `snapshot_bytes` (`view/lifecycle.rs`); `compile.{memory,disk,cold}`
  from the in-process cache and wasmtime's hit counter (`view.rs`,
  approximate under concurrent loads, said so in code).
- `Seat`: `replace`, `first_tree`, `first_seated.<program>` (`seat/entity.rs`);
  `draws` (`shell/layers/panes.rs`, `PaneView`); `ViewTree::render` `renders`
  and `render` under the seat's key (`render.rs`, `ViewTree::with_perf_key`).
- `door_draws` in `ax::actions::current`, for the process.
- The idle rule as an app test:
  `runtime::seat::entity_tests::an_idle_view_renders_no_more_than_it_ticks`
  (`renders ≤ ticks + 2` on the registry's counters over eight cached
  frames of #347's tree shape; a notify loop on the tree or #347's
  selection refresh fails it).

Where the landed code differs from §2: `input::Observe` no longer exists,
so gpui's passes over a view's tree are timed inside the tree, at
`render::deferred::Layer`, as four histograms beside `render`
(`layout.request`, `layout.solve`, `prepaint`, `paint`: the row in §2
says what each holds; gpui's own, under `perf-deep`, cover the window);
`first_tree` runs from the start of the
frame that found the view seated to its tree mounted; `door_draws` is
process-wide; the registry's JSON is flat (§3.3).

**Phase 2 — qa.** `DUCKTAPE_PERF=1` in the rig, `perf.jsonl`,
`perf-budgets.json`, the end-of-scenario gate with the idle window, the
driving scenario (§4.4). Report-only until
the owner says budgets block (§7).

**Phase 3 — dev deep dives.** `DUCKTAPE_WASM_PROFILER`,
`DUCKTAPE_WASM_PROFILE`.

---

## 6. The temporary `DUCKTAPE_PERF` helper

ducktape-70's never-committed helper (a `Span` that `eprintln!`ed on drop,
a stderr `mark()`, spans on the window-switch path) was folded into this
design, not merged. What still informs:

- `on()` is the permanent switch, same shape.
- Its `span()` took `Instant::now()` unconditionally and checked the switch
  only on drop; the permanent `time()` returns `None` before touching the
  clock, and every argument that allocates or walks a tree sits inside an
  `if perf::on()`.
- Its first suspect — `pane_stage` calling `set_focused`/`set_props` every
  render — was not the cause of the window-switch cost. The root causes
  were the two cache-busting loops in `render/layout.rs` and
  `render/text.rs` (§4.2), merged as #347. Its early numbers were taken
  with the cache broken and are superseded by the #347 before/after. The
  `renders ≤ ticks + 2` idle gate and the `misses` delta per switch are
  what would have caught both loops, and what catches the next one — with
  the cache on (§4.3).

---

## 7. Open questions for the owner

1. **The gpui `profiler` feature.** It is the only route to end-to-end frame
   time (draw + present), input→present latency and gpui-level long-frame
   causes, and to a first-present startup mark. It costs one lock entry
   (`hdrhistogram`), a journal ring at `App` build and timestamps on draws,
   inputs and task polls whenever compiled in. Options: (a) never; (b) an
   app feature `perf-deep = ["gpui-kit/profiler"]` for dev and qa builds
   only, accepting that users and qa then run different binaries; (c)
   always on, accepting the cost.

   **Answered (owner, 2026-09-28): (b).** `perf-deep` is declared; under it
   `/perf` carries each window's frame and input histograms and the
   `first_present` mark (§3.5). A default build compiles none of it.
2. **A time budget.** The `crates/host/src/runtime.rs` doc claimed one; none exists.
   Either add epoch interruption (always on; then the view profiler no
   longer splits the compile cache) or delete the claim.

   **Answered (owner): no time budget and no fuel limit.** No epoch
   interruption, and a view's call runs until it returns. The module doc
   says so.
3. **Do budgets block merges?** Fuel, bytes, nodes and idle counts are
   deterministic enough to gate.

   **Answered (owner, 2026-09-28): report only.** Nothing in this branch
   fails on a budget; the qa gate is phase 2.
4. **Measuring with the cache on.** §4.3 proposes one extra keys-only
   scenario per qa run for the cache-dependent metrics, because a11y cannot
   be turned off once the door has read a tree — and every door verb today,
   `/key` included, reads one, so the scenario also needs a `/key` that
   skips its reads. The alternative is a door launch mode that never
   activates a11y and refuses `/tree`, `/act` and `/wait` for the whole run.

   **Answered (owner, 2026-09-28): the document's pick** — the scenario and
   the no-read key, both phase 2.
   The no-read key has landed (§4.3); the scenario has not.
5. **Instance vs program keys on the door.** The registry is per
   `(program, instance)`; should `/perf` default to aggregating by program
   for qa's budgets, with instances behind `?by=instance`?

   **Answered (owner, 2026-09-28): yes.** `/perf` aggregates by program;
   `?by=instance` lists instances.
6. **`POST /perf/reset` vs `GET /perf?reset=1`.**

   **Answered (owner, 2026-09-28): the POST.** `GET` never mutates.
7. **`store.get`/`store.set` and the notification log on the window
   thread.** The I/O histograms (`io.store.get`, `io.store.set`,
   `io.notify_save`) will show whether they matter; if they do, moving them
   to the `views-kernel` thread is a runtime change, not a perf one —
   flagging it now so it is not a surprise later.

   **Moved (2026-10-01).** Both run on the blocking pool now
   (`kernel::in_order`, one queue per file); the three histograms time the
   job there, so they no longer measure the window thread.
