# Performance tracking

The app measures itself. One registry in the process counts, times and
gauges what the shell, each window and each view instance does. The AX door
serves it as JSON, app.log carries a summary of it, and a view with the
`perf` capability can read it. Each document here covers one measured
component: what it records, where the hook sits and what the numbers mean.

How to take a measurement step by step (the order of the `ax perf`
commands, when to reset, how to read `ax perf frames`, and the traps) is
in the agent manual:
[app-frames.md](duck://duckpond-725bcad1/files/shared/manual/app-frames.md).

| Document | Component |
|---|---|
| [view-load.md](view-load.md) | loading a view: fetch, compile, instantiate, swap, install, first tree |
| [view-tick.md](view-tick.md) | a seated view's ticks: fuel, frames, requests, host calls, sockets, memory, faults |
| [view-draw.md](view-draw.md) | drawing a view's tree: renders, cache hits, layout and paint passes, fields, a11y |
| [shell.md](shell.md) | the shell: startup, windows and their layers, idle frames, switches, entity methods, rail, I/O, RSS |
| [draws.md](draws.md) | each draw of a window: what it was for, whether all of it was drawn, and its time |
| [gpui-frames.md](gpui-frames.md) | gpui's own frame profiler: histograms, first present, per-frame times |
| [debug-mode.md](debug-mode.md) | what Debug mode shows: the phone's Settings and the Memory pane |

## Turning it on

The counters are off by default. Three things turn them on, and the same
binary runs either way:

- `DUCKTAPE_PERF=1` at launch. `perf::start`, the first thing `main` does,
  switches the counters on and starts the `perf` thread, which reads RSS
  every second and writes a `perf_summary` line every 10 minutes.
- Debug mode (Settings › About on the desktop, App settings on a phone).
  It switches the counters on while the app runs (`perf::switch`, from
  `Prefs::debug`), shows what each program costs and opens the AX door.
  Switched off, every hook is a single atomic load again, and what was
  counted stays for the next time it is switched on.
- A view holding `perf.record` (below).

In a test build each test has a switch of its own, on its own thread
(`perf::on_for_test`): the tests of one program share one process and one
registry, so what a test beside it draws would be counted too. What a test
wants counted it draws on that thread.

A phone reads `DUCKTAPE_PERF` once per process: the iOS simulator passes it
as `SIMCTL_CHILD_DUCKTAPE_PERF=1 xcrun simctl launch …`.

## The registry

`crates/host/src/perf.rs` keeps one map keyed by `(Key, stage)`:

- `Key::View { program, instance }` is one seat: the program and the widget
  instance showing it. Two windows can show the same view, and a row must
  outlive a swap and hold load stages that run before the `View` exists,
  so the key is the seat's, not the `View`'s.
- `Key::Closed { program }` is every view of that program that is gone, in one
  row: a view on its way out hands its numbers there and leaves no row of its
  own, so the map holds the views open now and one row a program.
- `Key::Window(WindowKey)` is one OS window.
- `Key::Shell` holds startup, the entities' methods, I/O and RSS.

Stage names are flat and carry their group as a prefix (`tick.call`,
`fuel.tick`, `host_call.program.query`, `io.store.get`, `reducer.pane`).
One key's JSON is therefore one object of stage to value, the same in
`/perf`, `perf_summary` and `view_perf`.

A stage holds one of four kinds:

- A counter (`count`), a number.
- A gauge (`gauge`), its largest and latest value: `{max, last}`.
- Samples (`time`, which records µs when its `Timer` drops, and `record`,
  for samples that are not times: fuel, bytes, a count per tick). They keep
  `n`, `sum`, `max` and `last` since the last reset, and the last 256 in a
  ring for `p50` and `p95`: `{n, sum, mean, p50, p95, max, last}`.
- A spread (`spread`), for what is asked of a whole day of use: `p50` and
  `p95` of every value since the last reset, to two digits:
  `{n, sum, mean, p50, p95, max}`.

`mark` and `mark_at` keep a startup milestone in ms since launch, the first
time it is reached. `reset` clears the counters and samples and keeps the
marks.

Off, every hook is one relaxed atomic load: `time` returns `None` before it
reads the clock, and the writers return before the lock. On, a sample
costs a lock, a map lookup and one ring write. The registry's lock is a
leaf: reading it never takes a seat lock. One seat's rows (`view_perf`,
`perf.views`) are read as a range of the map on that seat's key; only
`/perf` and `perf_summary` read the whole map.

## Reading it

### The door

The AX door answers three routes, over loopback with the bearer token from
the door file, as every door call does:

- `GET /perf[?by=instance]` (`ducktape-app ax perf [--by instance]`) answers
  the registry. It never draws a window and never reads a tree: of a window
  it asks whether anything reads its tree and, on a desktop, gpui's
  histograms.
- `POST /perf/reset` (`ax perf --reset`) opens the door's measurement
  window (`ax::measure::Measurement`, held by `ax::serve`): it clears the
  counters and samples (the startup marks stay), starts the frame record and
  sets aside what gpui's histograms hold, so every read after it covers that
  window alone ([gpui-frames.md](gpui-frames.md)).
- `GET /perf/frames` (`ax perf frames`) answers gpui's per-frame times
  ([gpui-frames.md](gpui-frames.md)).

The reply:

```json
{ "on": true, "since_ms": 123456, "a11y_on": false,
  "startup": { "log": 3, "gpui": 41, "fonts": 60, "boot": 70, "window": 190,
               "connected": 800, "desk": 1500, "first_seated.chat": 1700 },
  "views": { "chat": { "program": "chat", "ticks": 412, "fuel.tick": { "n": 412, "p50": 4100000, "...": 0 } } },
  "windows": { "1": { "name": "console", "renders": 240, "frame.render": { "...": 0 },
                      "gpui": { "us": { "draw": { "...": 0 } } } } },
  "shell": { "reducer.pane": { "...": 0 }, "rss.peak": { "max": 400000000, "last": 400000000 } } }
```

- `views` are keyed by program, or by `program/instance` (with `instance`
  beside `program`) when asked `?by=instance`. The views that are gone stay
  counted in their program's, by instance under `program/closed`.
- `windows` are keyed by their `WindowKey` number, with the door's `name`
  for the window (`console`, `console2`, …) beside it.
- `since_ms` is the time since the last reset.
- `a11y_on` is true while something reads a served window's accessibility
  tree: an assistive client, or a call of the door still going on. Such a
  window builds its tree on every draw ([view-draw.md](view-draw.md)).
- Off, the door answers 409 with
  `{"error": "perf is off: turn on Debug mode (Settings › About)"}`, so a
  reader fails loudly instead of reading empty data.

Every `/tree`, `/actions`, `/act`, `/wait`, `/keys`, `/audit`, `/drag` and
ordinary `/key` reads a window's tree. A window has a tree only while
something reads it (`crates/a11y-platform/src/readers.rs`): the call has it
built, by a draw of the whole window, and once the call is answered or its
caller leaves, one more whole draw goes without it, unless another call or an
assistive client reads on. The web pages the window shows send their trees
for as long, and the call waits for those of the loaded pages that the windows
it reads show. `POST /key` with `"delta": false`
(`ax key <keys> --no-read`) is the one press that reads nothing: no tree
before or after, so the door draws nothing. It
answers `{}` instead of the delta, and its `window` resolves from the
door's window list, an unnamed press going to the first window served.

### app.log

- The `ducktape::perf` tracing target carries one debug event per sample.
  It costs nothing unless asked for with `RUST_LOG=ducktape::perf=debug`.
- `perf_summary`, at info: the registry in the `/perf` shape, every 10
  minutes from the `perf` thread when something changed, and once at quit
  (`cx.on_app_quit` in `src/shell/launch.rs`).
- `view_perf`, at info: one line for an instance when it retires
  (`perf::retire`), with that instance's stages, read by its key.
- `view_load`, at info: one line per load ([view-load.md](view-load.md)).

The app writes no line per frame or per tick: the file writer is a lock
taken by whichever thread logs.

### spent.log, on a phone

What a phone keeps with the counters off: `crates/host/src/spent.rs` adds up each program's ticks, their time, their fuel
and its renders, `ducktape_host::platform::frames` counts the windows' pictures, and the phone's shell writes both down
with the heat and the battery each time the phone stands otherwise
([What the app takes of the phone](../../phone/README.md#what-the-app-takes-of-the-phone)). A tick costs one clock pair,
one lock and one lookup for it, whatever the switch says.

### Views: `perf.views` and `perf.record`

Both need the view's manifest to declare the `perf` capability, which the
person sees in what the view may do, since they tell one view about every
other.

- `perf.views` (`PerfAsk { after, limit }` answered by a `PerfPage`) reads
  the rows of the seats open now, in (program, instance) order, `limit` of
  them after `after` (each seat's rows a range of the map on its key), with `next` naming the last one when more follow
  (`perf::seats`, `crates/host/src/runtime/kernel/perf.rs`). Each seat's row
  has `memory` (the gauge's last value), `fuel.tick`, `tick.call`,
  `frame_bytes`, `events_bytes` and `render` as count, sum and max, and each
  `host_call.<kind>` as its kind's time. The page also says whether the
  counters are on, and the app's own memory as the shell reads it at the
  ask. It answers on the kernel runtime, off the asking seat's lock.
- `perf.record` holds the counters on while the view holds the
  subscription (`perf::watch`). The counters count while `perf::switch`
  says so or any hold is held, and a view's holds go with its cancel or
  with the view.

### The qa gate

qa's `walk.py` reads `/perf` at the end of every scenario and judges it
against `perf-budgets.json`. Its scenarios `perf-drive` and `perf-switch`
drive the app for it; `perf-switch` presses only with `"delta": false`, so
its counts carry no door draw. The budgets, what each judges and when a
breach fails are qa's: its README, section "The perf gate".

## What is not measured

- Nothing is measured inside a view: every timing here is the host's,
  taken around the calls it makes into the view.
- No time or fuel budget stops a view ([view-tick.md](view-tick.md)).
- No tracy, puffin or `profiling` backend is built in. gpui's own profiler
  is the one dependency ([gpui-frames.md](gpui-frames.md)).
- qa's per-step `ms` and per-run `wall_time_s` include its judge and the
  door's round trips. They are not the app's performance.
