# What each draw was for

A person feels a draw by what they did: a letter typed, a scroll, the pointer
moved, an answer that came in. gpui tells the app of each draw of its windows
while the counters are on (`App::tell_of_draws`,
`vendor/gpui/src/window/asks.rs`), and `crates/host/src/perf/draws.rs` keeps
them in the registry under `shell`, so `/perf` and `perf_summary` have them on
every platform, and a phone's `spent.log` while Debug mode is on. Times are µs,
of the main thread's clock.

| Stage | Kind | What it measures |
|---|---|---|
| `draws.part`, `draws.whole` | spread | every draw: the time of one that drew only the parts that changed, and of one of the whole window |
| `draw.<what>.part`, `draw.<what>.whole` | spread | the same draws, by what they were for |
| `draw.<what>.views` | samples | how many views rendered in such a draw |
| `draws.whole.<why>` | counter | why the whole window was drawn (`Whole` in `asks.rs`) |
| `draws.whole.refreshed.<file>:<line>` | counter | those of them that `Window::refresh` or `App::refresh_windows` asked for, by the line that called it last before the draw |
| `draws.given_up.<why>` | spread | what was drawn within a draw and given up, a part or the window, by why (`GaveUp` in `asks.rs`): the draw holds this time too |
| `draws.given_up.<why>.views` | samples | how many views rendered in what was given up |
| `shows.part`, `shows.whole` | spread | handing what was drawn to the graphics chip: the boxes that changed, or the window |
| `page.came`, `page.moves` | spread | a page a press opened over another, as on a phone: from the press until its frame reached the app, and until the first frame drawn in which it has moved |

A spread's `p50` and `p95` are of every draw since the last reset, to two
digits, where those of samples are of the last 256 ([README.md](README.md#the-registry)).
`shows` can hold a wait for the display, so it is not all work.

A draw runs from what was asked until a frame stands ready to be shown. Where a
view turns out to be drawn wrong, as one the pointer is no longer over, it is
drawn once more before anything is shown, and both passes are one draw here.
So is a part that does not fit where it stood, and all that is drawn in its
stead: a long draw with few views in sight is one that gave much up, and
`draws.given_up` says why. `moved` costs little, as what was laid out is kept
for what is drawn in its stead; any other has all of it render again.

What `page.moves` has over `page.came` is the wait for the next frame of the
display and the page's first drawing: the page moves from when its frame
reached the app, so its first drawing shows it on its way. Only one drawn at
that same moment is still where it starts, and moves in the drawing after. The
press is when the app heard the finger lift, so a wait before that is in
neither. A page gone back to is not counted: Back is no press in the view.

## What a draw is for

It is for whoever marked a view or the window since the draw before, said by
`gpui_kit::asking` around the code that marks:

- an input, by gpui's name for it (`PlatformInput::kind_name`): `key_down`,
  `mouse_move`, `mouse_down`, `scroll`, `touch` and the rest. A finger that
  scrolls is `touch`.
- `text`: a letter, or what an input method writes, as it reaches the field.
- `open`, `reply`, `program`: a frame of a program's view (`Seat::finish`).
  `open` is one that shows another page: the view's first, one that takes a
  link or a return, one in which the view visits a place, or one whose page
  stands at another depth. Any other is a
  `reply` within five seconds of a press or key in that view, which it may
  answer (`ACTIVATION_EXPIRY`), and `program` at any other time, as an answer
  that comes in is.
- `motion`: something that moves by itself (`Window::moves`).
- `next_frame`: what asked for the next frame of the display.
- `window`: the platform told of the window: its size, what the system or the
  keyboard covers of it, its place in front, the pointer over it, its look.
- `app`: anything else in the app.

A draw that several things asked for is counted under each, so these add up to
more than `draws`. What is marked as an effect of a change runs after the code
that made the change, and is for whatever the update as a whole is for.
