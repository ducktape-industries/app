# gpui's frame profiler

gpui's own frame profiler measures what the app's hooks cannot: a frame's
whole draw, its present and the latency of input. Every desktop build turns
it on with the host's `frame-timing` feature (`gpui-kit/profiler`); a phone
and a browser page do not.

## Histograms in `GET /perf`

On a desktop each window's object in `/perf` carries `"gpui": {"us": …}`
(`ax::gpui_perf`, `crates/host/src/ax.rs`): `dirty_to_present`, `draw` and
`present_interval` from `Window::frame_duration_snapshot`, and
`input_latency` from `Window::input_latency_snapshot`. They are in µs. gpui keeps
its nanosecond histograms over the window's whole life and has no reset, so
the door reports each one less what it held at the last `POST /perf/reset`
(`ax::measure`); before any reset, and for a window shown since, it reports
the whole histogram.

These time every draw alike, and one made in two passes as two. What each was
for, and whether it was of the whole window, is in [draws.md](draws.md).

## First present

With the counters on, `first_present` (`src/shell/launch.rs`) reads a
`HangDetector` over the app's foreground journal after each frame of the
first window until it latches gpui's first present, and keeps it as the `first_present` startup
mark. Only that latch is read; the detector's hang rules report nothing.

## Per-frame times: `GET /perf/frames`

A histogram hides a stutter: one long frame, or a long gap between
presents. `POST /perf/reset` turns gpui's frame trace on and starts the
collector, so the first `GET /perf/frames` (`ax perf frames`,
`ax::perf_frames`) after a reset answers every frame event since it, and
each later read the events since the read before. Until a reset has opened a
window, a read answers 409, `no measurement is open`. The trace stays on
until the app quits. The answer:

- `frames`, one per window draw: `window` (the door's name for it), `at_ms`
  (since the reset), `draw_ms`, `layout_ms`, `prepaint_ms`,
  `paint_ms`, `dirty_ms` (from the first invalidation to the draw) and
  `invalidations`.
- `presents`, one per frame handed to the platform: `window`, `at_ms` and
  `present_ms`.
- `now_ms`, the time of this read.

A shell built without `frame-timing` answers 409, `this shell times no
frames (a phone)`.
