# A seated view's ticks

A seated view runs in ticks. A tick drains the replies waiting for the
view, calls its `tick` export with them, and takes in the frame it answers:
a full tree, a patch or nothing changed, with the requests it makes of the
host. The window thread drives the ticks (`Seat::turn`,
`crates/host/src/runtime/seat/entity.rs`), and each wasm call runs on the
view's own thread. Every stage lands under the seat's key. Times are µs.

## The tick

| Stage | Kind | What it measures |
|---|---|---|
| `ticks` | counter | ticks that landed |
| `busy_ticks` | counter | ticks whose frame said the view is busy |
| `backlog` | samples | replies waiting when a tick drained them |
| `events_bytes` | samples | the encoded events handed to a tick |
| `tick.call` | samples | a tick from its start to its landing |
| `fuel.tick` | samples | the fuel one tick used |
| `frame_bytes` | samples | the frame the tick answered |
| `tick.decode` | samples | decoding that frame |
| `frame.full`, `frame.patch`, `frame.unchanged` | counter | what the frame was |
| `requests`, `cancels` | samples | requests and cancels in one frame |
| `merge` | samples | a frame taken into the tree the host holds: for patches, by what they moved |
| `picture_bytes` | gauge | the bytes of the pictures the view holds |
| `memory` | gauge | the view's linear memory after a tick |
| `truncations` | counter | frames the sanitizer cut |
| `faults` | counter | ticks that faulted (`program_view_trapped`) |

All of these are hooked in `crates/host/src/runtime/view/requests.rs`. The
view settles, diffs and encodes inside its one `tick` call, so `tick.call`
is also the upper bound of its encode time, and `frame_bytes` beside it
says how much it encoded.

Each stage is taken from what the tick has at hand. None walks the tree: one
that did would cost each frame as much as the tree is large, and whoever reads
these would then read a slower app than the one people use.

## Calls to the node and live sessions

| Stage | Kind | Where | What it measures |
|---|---|---|---|
| `host_call.<capability>.<operation>` | samples | `crates/host/src/runtime/kernel/node.rs` | one host call, from the ask to its answer, named as `crates/host/src/runtime/kernel.rs` routes it (`host_call.program.query`, `host_call.chain.status`, …); a call the view cancels records nothing |
| `live.tracks` | counter | `crates/host/src/runtime/kernel/live.rs` | publications a view's live request heard |
| `live.objects_out`, `live.objects_in` | counter | same | objects sent and received |
| `live.dropped_behind` | counter | same | objects a subscriber dropped for falling behind the latest |

## Ceilings

A view's linear memory is held under `memory.view_bytes` in `prefs.json`
(`ViewLimits`). Unset, it is the device's most: wasm32's 4 GiB, or the
process's memory limit where the OS sets a lower one
(`crates/host/src/backend/prefs.rs`). A grow past it traps, which counts
as a fault. A frame nested deeper than the wire's `MAX_DEPTH` does not
decode.

Nothing interrupts a view by time, and fuel ends no call that nobody waits
for: a view's call runs until it returns. What ends a call is the host no
longer wanting the view: its pane closed, newer code waits for it, or a
person's press waits for a call that has used `RUNS_ON` slices of fuel
(`crates/host/src/runtime/seat/past_a_slice.rs`). The call may then go on for
one more slice (`view_runner::SLICE`), and is ended if it has not returned by
then ([crates/view-runner/README.md](../../crates/view-runner/README.md),
Ending). After a press the pane says that the screen stopped and offers Try
again, and the app's log keeps `view_ran_on`.
Each runner counts fuel in its own way, so `fuel.tick` compares ticks on one
runner, never one runner with another.
