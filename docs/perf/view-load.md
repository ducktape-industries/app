# Loading a view

A loader fetches the view and asks the runner to prepare it; while the
runner prepares other code, or this code for another pane, the load waits
on no thread. On the desktop the view's
own thread instantiates it and runs its calls. The window thread awaits
the results and mounts the tree. Every stage lands under the seat's key
(`Key::View { program, instance }`), so a swap's stages and the new view's
ticks sit in one row. Times are µs; `fuel.*` are fuel units.

| Stage | Kind | Where | What it measures |
|---|---|---|---|
| `fetch` | samples | `View::load` (`crates/host/src/runtime/view/lifecycle.rs`) | reading the view's bytes |
| `fetch.disk`, `fetch.node` | counter | same | where they came from: the disk cache or the node |
| `view_bytes` | gauge | same | the bytes' size |
| `compile` | samples | same, around `View::prepare` | preparing the code, waiting for the runner's turn included |
| `compile.memory`, `compile.disk`, `compile.cold` | counter | same, from the prepared code's `CodeSource` | code this process holds or another load was already having prepared, a disk-cache hit or a cold compile |
| `instantiate`, `fuel.instantiate` | samples | `lifecycle.rs` | from requesting an instance until it lands (including thread startup on the desktop), and its fuel use |
| `snapshot`, `fuel.snapshot` | samples | `lifecycle.rs`, a swap only | the old view's snapshot |
| `snapshot_bytes` | gauge | same | the snapshot's size |
| `restore`, `fuel.restore` | samples | `lifecycle.rs`, a swap only | the new view reading that snapshot |
| `init`, `fuel.init` | samples | `lifecycle.rs` | the view's `init` |
| `first_frame` | samples | `View::first_frame` (`lifecycle.rs`) | a swapped-in view's first frame, the tick that tells it what the host holds included |
| `install.lock_wait`, `install` | samples | `seat::Load::land` (`crates/host/src/runtime/seat.rs`) | waiting for the seat's lock, then installing the view under it; a swap drops the old view there too, and a load a later one overtook its code. The rail's refresh, on the window's thread, waits for that lock |
| `first_tree` | samples | `crates/host/src/runtime/seat/entity.rs` | a fresh view's first tree: from the start of the turn that first finds it seated to its tree mounted |
| `first_seated.<program>` | startup mark | `crates/host/src/runtime/seat/entity.rs` | ms since launch when the program's first seat was mounted |

## The `view_load` line

`LoadTiming::log` (`crates/host/src/runtime/seat.rs`) writes one
`view_load` line per load at info on the `ducktape::perf` target, whether
the counters are on or not, after the view is installed. Its fields are
`program`, `hash`, `path`, `outcome`, `blob`, `code`, `fetch_ms`,
`compile_ms`, `instantiate_ms`, `snapshot_ms`, `snapshot_bytes`,
`restore_ms`, `init_ms`, `first_frame_ms`, `lock_wait_ms`, `install_ms` and
`total_ms`.
