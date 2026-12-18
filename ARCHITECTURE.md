# Architecture

The guide a new engineer reads first. It names code by directory, file and
symbol, never by line: the tree is about to be split and line numbers rot.
A change that moves what a sentence here names fixes the sentence in the
same change (AGENTS.md, Docs move with the code).

Companion documents: [README.md](README.md) (what the app is, how to run
it, the layout table), [docs/ax.md](docs/ax.md) (the accessibility plan),
[docs/perf/](docs/perf/README.md) (performance tracking, one document per
measured component).

## 1. The app in one screen

The app is a **blind host**. It reaches a **node** (a `noded` process,
`/v1` over HTTP and one WebSocket), reads that node's **roster** (the
programs the network runs, each with a code blob), pulls each program's
**view** (a wasm module) out of its code blob, compiles it, seats it and
draws what it sends. Every screen inside the app's chrome is a view a
program shipped. The app ships no view of its own.

Three things cross between a view and the app, and only three:

- **The wire** (`view_wire`, aliased `wire` everywhere): the view sends a
  `Frame` holding an element tree of `Node`s, patches to the tree the host
  already holds, requests and cancels. The tree is MessagePack with no
  names in it (a struct is its fields in order), and a node names its style
  by id in the frame's style table, which the host holds beside the tree
  (`View::styles`): a whole frame's table replaces it, a patch frame's
  entries join it. The host sanitizes the tree and the table (a style no
  entry stands for refuses the frame) and draws them with real GPUI
  controls.
  Events go back the other way as `wire::Event` values carrying the view's
  own handler ids.
- **The kernel contract** (`crates/host/src/runtime/kernel.rs`): the fixed set of
  methods every view may call, named `<capability>.<operation>`, request
  and reply types borsh in `wire::methods`. A view reaches only the
  capabilities its manifest declares (`wire::methods::Capability`). The
  app relays node methods to the node of the view's network and
  answers host methods (`host.*`, `clock.ticks`, `clipboard.*`, `notify.*`,
  `store.*`, `code.*`) itself. Code a view names a language for (a rich
  text's or a field's `language`, a row of a text `code.open` handed over)
  the host colours itself, with that language's grammar module
  (`crates/host/src/code.rs`, `grammars/`).
- **Props / session**: the session basics every view gets on its
  `host.session` subscription (`wire::methods::Session`: connected, dark,
  chain id, signer, account, endpoint), encoded by `runtime::props`.

What the app deliberately does not know:

- **No user program by name.** Panes, tabs and labels come from the roster
  (`Roster::rail`), a tab's name and the icon it draws on a folded menu bar
  from the view's manifest. Three *system* programs are named, by role and
  nothing else: the identity role (the host's `backend/passkey.rs`, `backend/join.rs`:
  accounts and keys) and the programs role (`backend/views.rs`: the roster
  query; the account menu's Account settings (`shell/layers/chrome/menus.rs`)
  and the phone's Settings tab open its view, and the roster lists it in the group
  `Settings`), and the validators role (the node menu's This node opens its view
  at `here`), each at the id the node's `/v1/status` binds to the role
  (`noded_client::Client::bound`, `role_query`), so a renamed role program
  is followed with no app release. A program renamed while the app runs keeps
  its seats: each roster read first re-keys every seat whose id the programs
  role's renames (`Roster::current`) map elsewhere to the id it runs under
  now, the same seat, so a pane keeps one seat. Every key into the seats,
  routes and answers goes through `runtime::current_id`, so a pane opened
  under the former id reaches that seat. What a view kept under the former
  id moves to the new one on first use: its store files (`store::moved`) and
  its secrets, the MLS member's device secret and state key included
  (`secrets::carry`).
- **No payload.** `program.query` and `op.submit` carry `Call{target, body}`;
  the app signs and forwards `body` and returns the program's bytes as
  they are. `program.describe` renders an op readable by running the
  *program's own* describe module, sandboxed.
- **No program state.** The entities (`crates/host/src/session/`, and the
  desktop's windows in `src/shell/entities/`) hold
  the node, the key, the account, which screen the console shows and where
  panes sit. What a person does inside a program lives in that program's
  view.
- **No private key in a view.** Writes are signed in `backend/session.rs`
  by the key seated for the view's network; a view never sees a key or a
  password.

**One process holds every open network.** Each network the app holds is a
`runtime::Network` (`crates/host/src/runtime/roster.rs`): bound to its chain
at its first connect and refused another after (`OtherChain`), with its own
node connection, roster, seats, the session its views get and the notifiers
running on it. Over it sits a `Net` (`crates/host/src/session/mod.rs`): that
network's `Session`, `Chain`, `Account`, `Screen`, `Rail`, `Notifications`,
`Seats`, `Founding` and `Teardown`. What every window shares whichever
network it shows (the toast, the prefs, the rails' wakes, the
notification centre and this computer's nodes) is `Common`, and a window draws from `Shared::of(common,
net)`. Every OS window shows one network (`WindowEntities::net`). On the
desktop every `Net` has one owner, `Nets` (`src/shell/entities/nets.rs`), whose
lifetime is the app process's, not any window's. `Windows`
(`src/shell/entities/windows.rs`) never makes, connects or drops a `Net`: it asks
`Nets` for one (`make`, `kept`, `visit`), hears each one held (`NetsEvent`), and
says which its windows show (`Windows::hold_shown_nets`, `Nets::hold`). A `Net`
`Windows` asks for and then drives (`ask_net`, the guest visit) is heard before it
is driven: a `Session` that answers at once emits `Connected` inside the same
update, before a subscription made on `NetsEvent::Held` is live, so the console's
`candidate` would never move. `Nets` drives only the `Net`s it keeps
(`connect_kept`), whose `Connected` `Windows` does not wait on: a held `Net` the
console fronts is read as it stands (`reach`, `front_console`). The console
in front shows `home`, every other network's console whose window is open is
parked (`parked`). A network is known by its chain
before any `Net` is chosen for it: a node Recent knows names its chain, and
another is asked for its status once, by the console's `Session` (`switch_by`,
`Session::identify`), whose answer the chosen `Net`'s `Session` takes as it is
(`connect_answered_by`); each chain has one `Net` (`Nets::of_chain`),
and a network no `Net` holds gets one, the console's `candidate` until it answers.
Every network the device keeps (Recent, and each whose windows come back) gets a
`Net` connected to its most recent node, shown or not (`Nets::sync_recent`), and
keeps the one it has, whichever way it came (the launch's, a `candidate` that
answered, or one made for it), until the device forgets that network. Its device
key opens only once a window shows it (`Account::hold_key`, then `ask_key` from
`Nets::show`), so launching asks no Touch ID for a network no window shows, and
its account resolves when it is shown. A `Net` that is not the console's, not a
`candidate`, shown by no window and held for no network the device keeps is
disconnected and dropped (`Nets::hold`), so a switch never drops the network it left.

The app reaches GPUI through `gpui-kit` and `gpui-base`. Each fork in `vendor/` names
its base in `UPSTREAM.toml` and explains its changes in `README.ducktape.md`. The stable
dispatch reads the changes from git history.
The wire's `Interactivity`, `Role` and `Aria` are view-wire's own
types (`style.rs`, `node.rs`, `aria.rs` upstream) shaped after GPUI's, so a
view's tree lowers onto GPUI elements one to one.

## 2. Map of `src/` and `crates/host/src/`

The host core (`render`, `runtime`, the shared half of `backend`, `a11y`,
`ax`, `fonts`, `perf`, `theme`) is the crate `crates/host`, shared with the
phone shell; the rows below name its modules by their path inside
`crates/host/src/`. The desktop shell (`lib.rs`, `shell/`, `ui/`, `tray.rs`,
`update/`, `os.rs`, the desktop-only `backend/`) stays in `src/`, a library
(`ducktape_app`) that the binary (`main.rs`) calls and the web page
(`crates/web-shell`) starts the desk from without its native parts, and reaches
the core's modules as `crate::render`, `crate::runtime`, … through `use`s at
its root. What a shell gives the core is ONE file,
`crates/host/src/contract.rs` (`OsServices`: directories, the reader key,
banners, OS facts, invite minting, what a new window is on this host; the view
runner and the rest of the seam
follow); `src/os.rs` is the desktop's impl, and `tools/dep-gate.sh` keeps
the core free of every shell, OS and key crate.

| Module | Owns | Runs on |
|---|---|---|
| `lib.rs`, `main.rs` | the binary calls `lib.rs`'s `main`: CLI flags (`--version`, `ax`, debug `--render-tree`), the desktop's `OsServices` installed (`DUCKTAPE_VIEWS_DIR` is one of its directories), `app.log` through the host's `backend::app_log` (one format and panic hook, the phone's too; `app.log` and `app.previous.log`, each turned over before it passes 64 MiB, resumed across launches), the profile claimed before the update boot step (`profile.rs`: one running copy per config directory holds `<config>/lock`; a later launch hands its arguments over `ducktape-<hash of the config dir>.sock` in `$XDG_RUNTIME_DIR`, else in a 0700 `ducktape-<uid>` under the temp dir, and exits; one nothing takes shows a window saying another copy uses the profile, with Quit, waits for the lock, and goes on as the app once it frees (`shell/busy.rs`); a data folder it can't open or lock ends the launch with one line; the app's folders (config, data, state, cache, the AX door's runtime folder) are one set whichever networks it holds (`backend/app_dirs.rs`), an earlier release's named profiles move into them once (`migrate.rs`: a free profile before the host starts, one a copy of that release still locks once that copy lets the lock go; a file the folder lacks moves in, and one both hold never replaces the folder's: `prefs.json` and each `store/**.borsh` map gain only what they lack, any other file is compared whole; a profile whose files did not all move goes whole to `profiles-kept/<name>` beside its `profiles/`, which nothing lists, so nothing is deleted; the cache's profile folders are removed), a copy another copy started says `ready` over the pipe `DUCKTAPE_READY_FD` names once its socket listens, and `--node <url>` opens that node's network), fd limit, then `shell::run` | process start |
| `shell.rs`, `shell/` | the native chrome. `shell.rs` is the module root (`run`, `WindowKind`, `chord_label`); `shell/launch.rs` starts the desktop app and wires what arrives from outside to the entity it moves; `shell/boot.rs` is the part after the host is up that the desktop and the web page share (the entities, what they hear, the console window and its first connect). The desktop's entities (`shell/entities/`: `Windows` and each window's `Desk`, `Overlays`, `Spotlight`, `Front`, `DotSlot`; `DeskSeats`) over the host's shared ones (`crates/host/src/session/`: each network's `Net` of `Session`, `Account`, `Chain`, `Screen`, `Notifications`, `Rail`, `Seats`, and `Common`'s `Toast`, `Prefs`), `layers::WindowRoot` (one per OS window, laying its layers out: `LauncherLayer`, `Chrome`, `PaneLayer`, `OverlayLayer`, `StatusDot`, `ToastView`), launcher, desk, menu bar, panes, overlays, keys, theme, fonts glue | window thread |
| `ui.rs`, `ui/` | the pure pane geometry (`ui/layout.rs`: `Layout`, `Pane`, `PaneMessage`), which each window's `Desk` holds | window thread |
| `runtime.rs`, `runtime/` | seats, views (wasmtime), the kernel relay, replies, notify, store, clipboard, roster, `Seat` | ticks on the window thread, off the draw path; loads on loader threads; node calls on `views-kernel` |
| `render.rs`, `render/` | `ViewTree`: one wire tree drawn as GPUI elements, each sized list below its root a state-owner `Boundary` view (`render/boundary.rs`), retained native state keyed by `AuthoredPath`, `wire::Event` out, accessibility mapping | window thread |
| `render/av.rs`, `crates/av` | the camera and microphone pieces. With feature `av` (on by default), a camera's pictures per `Node::Camera` and a microphone's level per `Node::Microphone`, recorded and played back (`crates/av` holds every device call and every OS's words, one module per OS: V4L2 on Linux, AVFoundation on macOS, Camera2 on Android, cpal for sound everywhere; `render/av.rs` maps the pieces onto it and answers `camera.devices`, `microphone.devices` and `microphone.chime`); without it each piece draws a line and the methods are refused `unknown_request` | window thread (each device on its own thread) |
| `render/web.rs`, `crates/web` | the web piece. With feature `web`, a page per `Node::Web` through CEF off-screen rendering (`crates/web` holds every CEF name; `render/web.rs` maps the piece onto it); without it the piece draws a line. A web link always goes to the system browser | window thread (CEF's pump turns there) |
| `runtime/seat/frames.rs`, `render/embedded.rs`, `render/measure.rs` | frames (`Node::Embed`): a seat holds one seat per frame node whose box has shown, by its authored path, running the view that draws its link (the opener `Seats` hands it, `Rail::framing`: read as `link.open` reads a link, but never by the view that `takes` a conversations link, so a place's own conversation draws in conversations' view rather than back in the place's view as a card; routed within that view as the link moves, reseated for another, let go with the node or with its embedder's seat, handed the node's `given` and how its embed lays it out on `host.framing` (and on `host.framed`, the shape a view before wire level 74 reads) and heard through its `on_ask`: the framed view's `host.frame_ask` leaves its seat as an intent the embedder's seat takes, reaches the embedder's view as `FrameAsked` under the embedder's own number and is answered by `host.frame_answer`, an embed with no `on_ask` refusing it unheard; a framed view that stops, a fault, a failed load or none to show, which its seat decides where it puts up its stand-in, leaves its seat as `Intent::Stopped` and reaches the embedder's view once as `FrameStopped` under the embed's own `on_stopped`, kept apart from its asks so a framed view cannot fake it), a card where no view opens the link or it opens the parent's own program. A link preview past the second frame stays a card (`link.shows` uses the same rule). A view can still compose its own body there (`Embed.body`); the programs making up that body cannot repeat, and a preview starts its own composition without resetting nesting. A change between body and preview reseats the frame so its children see the right ancestry; the tree draws each in its box (a framed root that fills its body gets the box's cap, any other is as tall as it draws, up to the cap, read off the seat, which notifies as a frame moves it; an embed that `flows` has no box of its own: its style's height, bounds and flex are cleared and it draws no scroll of its own, so it is as tall as its view draws and the page around it scrolls it, and its view is told so on `host.framing` (`FrameLayout::Flow`; `Framed.flows` on `host.framed`); an embed that `fits` alone is drawn as any other frame and its view is told `FrameLayout::Fit`, so a root that stands at what it holds, up to its body, is as tall as it draws up to the cap and its view shrinks what it holds inside that (an embed's `flows` and `fits` are read into one layout once, `runtime/seat/frames.rs` `wanted`, `flows` winning); a reveal a list laid out whole cannot carry out itself (`ScrollToEnd`, `ScrollToRevealItem` on a list with no scroll range, `render/variable_list.rs`) is carried out by the nearest scroller above the list (`render/layout.rs` `reveal_around`): a row by the least move that shows it, and the end of a list that follows its tail by taking the scroller to its own end and following it there (`keeps_end`: it stays at its end as its content grows, a scroll off the end pauses it and one back to the end resumes it, and a scroll command of the scroller's own view ends it, so a page that opens never follows); and past the root of a flowing frame by its embedder's, the frame's seat handing it up as `Intent::Reveal` (`runtime::Reveal`), while a pane frame keeps it; it lays the view out at the box's own width, since the view's minimum is a window's and a pane's, not a frame's), tells its seat the body it lays out in and whether it shows (a scrolling frame shows while its viewport has a nonempty clip, regardless of its content offset; a flowing or sleeping frame shows where its own box meets the surrounding clip), and a frame is seated by its box showing: a new frame starts asleep (`Framed::Asleep`) and draws a box at its style's own size, which the view's style alone sets, holding a body of the least height that can show (so a frame that fits what it holds, or one the view lets shrink to nothing, still shows inside a parent that clips at its edge), until its box first shows, when it is seated with its link, `given` and `on_ask`; out of sight a seated frame is hidden as a covered pane is (its view is told it is off screen and draws nothing) and keeps its seat and all it loaded, so it shows again at once, until its node goes or its embedder's seat is let go; a press inside moves the keys in, and the frame's root is one more node on the window's one key path (`render/interactivity.rs` `key_down`: the focused field first, then the nodes around it that consume the key, nearest first, across frames; a key the field takes is no one else's, any other goes on up), and only the open-link family, badges and notices pass up; a view's `link.shows` leaves its seat as an intent the seat answers link by link as a frame of it would open each: none where it would be a card, else whether that view's manifest says it draws stills (`runtime/opens.rs`, from the manifest's `stills` line); a view's `text.measure` leaves its seat as an intent the seat answers in its window's text system (`render/measure.rs`: each run in the face `fonts::app_family` and `fonts::fallbacks_for` pick, the theme's family where it names none, at the drawn size and divided by the text scale, so the answer is in the view's style units) | window thread |
| `backend/` (core) | what crosses the process boundary on every host: `noded` client and signed `Frame`, `session` (the seated key, any `noded_client::Signer`), `views`, `prefs`, recent nodes, `app_log` (the app's log: one format and panic hook for every shell, and the phone's file begun at each launch beside the one before), `identity`, `join` (another device), `live` (the live session with the node's relay over core's `live-wire`: QUIC on the node's live port, or the websocket `/v1/live`; one per connection, on `Connection.live`, closed at quit) | async, polled where the caller polls (see below) |
| `src/os.rs`, `src/backend/` (desktop) | the desktop's `OsServices` (`app_dirs`, the freedesktop / macOS banners, `invite`), `device_key`, `key_dir`, `passkey` through `auth_page` and `loopback`, `recovery`, `send` (`ducktape-app send`: one transaction from the terminal, signed with the device key), `local_node` (each network's node founded here, in its workspace `<ducktape home>/nodes/<id>` or the older `local`: the release's `ducktape`, as its `release.json` names it at each launch and founding, fetched and sha256-checked beside the one in place and renamed over it (`place`) only while no node runs, then started apart from the app by `ducktape start`, watched to its end by `ducktape watch` and stopped by `ducktape stop`; a stop the person made is the file `stopped-in-app` in its workspace, and the workspace's `network` descriptor names its network), `login_item` (opening the app at login: a LaunchAgent `industries.ducktape.app.at-login` with RunAtLoad on macOS, naming the running bundle's identifier under `AssociatedBundleIdentifiers` so System Settings lists it as the app and not under the signing developer's name, and carrying an earlier release's `industries.ducktape.app` item over at each start as the person left it; an XDG autostart entry elsewhere, each launching it with `--at-login`, which opens no window; the OS's record is the setting), `halos` (this computer's halo of each network: the `halo` of the ducktape release this build names, fetched and sha256-checked into `<ducktape home>/halos/halo` once per app run as `local_node` fetches a founding's node (every start waits on that one placement, and later starts and relaunches reuse it), run once per workspace `<ducktape home>/halos/<network>-<founded>` in a process group of its own: a start on a workspace whose halo runs hears that halo, its newest step first, every step and the end go to every start hearing it, and it ends when stopped or when the last start hearing it leaves; it says `key <hex>` then `http <url>` on stdout; exit 75, halo-node's EndpointLost, is the one end that relaunches, an asked stop is Asked, any other end is Stopped: Unstarted (fetch, placement or spawn), Exited with its last stderr line, or Unlisted), `convert` (JSON and a program's bytes, for `send` and the gateway) | same |
| `src/gateway/` (desktop) | the app gateway: outside sessions on this device send ops, queries and app verbs over the profile's gateway socket under grants the person gives on the consent card; what a session is told to connect (`routes.rs`, the one route table the server dispatches by) and what each right means (`grants.rs`) are its own, which Settings' Outside sessions page reads through `shell/entities/sessions.rs`; ops go through the host's `send_landed`, app verbs through the shell's router (`shell/entities/gateway.rs`) and Spotlight's one list and runner (`shell/entities/actions.rs`) | same |
| `a11y.rs` | role/name/keyboard/state helpers for shell and renderer, plus the class markers the AX door reads | window thread |
| `ax.rs`, `ax/` | the windows' AccessKit trees, served by the AX test door: loopback HTTP over them and its CLI client, in every build but a browser's and open while Debug mode is on | `ax-door` accept thread; answers on the window thread |
| `fonts.rs`, `tray.rs`, `tray/`, `clock.rs` | bundled faces and fallback chains; the status item (`Tray`, an entity observing the home network's `Session`, `Chain` (each block re-reads the ages, the pause and a ring's end), `Account` and `Notifications`, drawn by `tray/native.rs` as AppKit's own NSStatusItem and NSMenu, and on Linux by `tray/linux.rs` as a StatusNotifierItem (ksni, on its own thread, its picks sent back to the window thread), one line a row, clipped, the whole row on hover: you and your network, whose submenu switches networks (one row each) and opens Add a network…, Manage networks…, Account…, Settings… and Lock; Needs you (a call still ringing, its row's `ring_until`, then the centre rows still `waiting`, longest first, three shown and the rest behind "N more…"; a row opens its place); Unread (the unread places newest first, a chat thread folded into its room, each named once with its count, four shown); All notifications, Open (in the Headless layout Open… for the launcher and Windows ▸, each open window, raised when picked), Do Not Disturb (`notify::pause`, told to the push server, which holds every device's notices while it lasts), Quit; a profile other than the default one names its network beside the icon); `tray/shortcut.rs`, the launcher's global shortcut (`Prefs::launcher_shortcut`, set in Settings › Appearance: ⌥Space on macOS and none on Linux until set, so Linux grabs no key and a key binder runs `ducktape-app` instead; a key grab on macOS and X11, the GlobalShortcuts portal on Wayland asked for it as its preferred trigger, bound on its own thread; held only in the Headless layout, sent through the tray's picks); wall-clock words | window thread |

Dependencies, top down (an arrow means "calls into"):

```
main ──► os (the desktop's OsServices, installed into host::contract)
 └─ shell ──────────► ui (layout geometry)
     │  ├─► shell::entities ──► backend (connect, keys, prefs)
     │  │                   └──► runtime (Network: roster, connect; notify)
     │  └─► runtime::Seat ──► render::ViewTree ──► a11y
     │          ├─► runtime::view (wasmtime)
     │          └─► runtime::kernel ──► noded_client / backend::session / views
     ├─► a11y, fonts, tray, ax
     └─► ax ──► (reads the GPUI a11y tree of every window)

crates/host never calls up: a directory, a banner, an OS fact, the reader
key or an invite comes through `contract::OsServices` (the one the shell
installed), and no `cfg(target_os)` lives in its source.
```

`ui/` never touches GPUI: `ui/layout.rs` is pure geometry. The native
effects (open, raise, close, swap console, sync appearance, open URL,
quit) are `Windows`' methods.
`render/` never touches the node. `backend/` never names a user program.

### Threads

| Thread | What runs there | Where it is made |
|---|---|---|
| **window / main** (GPUI foreground) | every entity method and the timers the entities and layers own (`Toast`'s dismiss, an open menu's ages in `layers::Chrome`, a `Seat`'s clocks); every `WindowRoot` render and its layers'; `Seat::turn`, which begins each wasm call and takes its answer in (a frame's sanitize, `merge`, `ViewTree::replace`); `ViewTree` layout and paint; AX door answers (`ax::serve`); the entities' own `Task` futures (connect, each `Session`'s `/v1/heads` follow, sign-in) — polled on the GPUI foreground inside `runtime.enter()` (`spawn_on_runtime`), so their HTTP bodies are decoded here | `shell/launch.rs` |
| **`views-kernel`** (one tokio current-thread runtime) | the I/O driver for every `reqwest`/WebSocket; view-originated node calls (`kernel/node.rs` `spawn_asked`/`spawn_consented`, `changes`, `heads`); the banner queue (`notify::in_order`); its blocking pool runs `program.describe`, OS banners and device-key opening | `rt::task::handle` |
| **view threads** (`view <program>`, one per seated instance on the desktop and Android) | instantiation (store, memory, linking and export binding), then `init`, `tick`, `snapshot` and `restore`, and the decode of each frame it answers (`Landing::reading_frames`), landed on the seat's `Landing`; a view stuck in a call holds only its own | `runner/wasmtime.rs` (`WasmtimeRunner::with_view_threads`) |
| **`view-loader` threads** (at most `loaders()`, the parallelism the OS reports) | each takes the next queued load: fetch, verify and prepare (`View::load`), then park the code for the seat or finish a preload; a pane's load takes any free loader, a seat claimed while its load still waits is given one at once (`seat::mounted`), and the preloads run one at a time behind the panes' loads, since one compile already uses every core | `seat::queue` |
| **`roster` thread** | one network's `/v1/programs` and its seat reconciliation on connect and on each new block; it queues the loads and returns, never waiting on one | `roster::spawn_roster_read` |
| **`ax-door`** | TCP accept, then each connection read and parsed on a thread of its own, one request per connection (a caller that stalls or trickles holds up no other); each request is forwarded to the window thread, which answers them in turn (a long `/wait` holds the next caller's answer) | `ax/http.rs` |
| **freedesktop listener** (non-macOS) | banner clicks off the session bus | `src/os/freedesktop.rs` |
| GPUI background executor | timers only (clock wake-ups, sensor delays, spin, the door's caller deadlines) | — |

There is no wall-clock or fuel budget on a tick: it runs until the view's call returns (see §8).

## 3. Life of a view

```
roster ─► blob ─► ducktape.view ─► compile ─► seat ─► tick ─► frame ─► render ─► input
 (node)  (cache)   (custom section)  (wasmtime)  (Slot)  (fuel)  (wire)   (ViewTree)  (events)
```

1. **Roster.** `Session::connect_answered` (`crates/host/src/session/node.rs`) calls its
   network's `Network::connected` (`runtime/roster.rs`), which binds the network to the
   chain at its first connect (a node of another chain is refused, `OtherChain`), bumps
   `Connection.rev` and starts `roster::spawn_roster_read`.
   That thread calls `backend::views::programs` (the `programs`
   query; the app takes every entry it lists), stores the
   list in that network's `Roster` (`Network::roster`, the
   one its `Net` hands its `Rail`), retires seats of programs that left,
   creates a preloaded seat `(program, 0)` for each program and reads the view of
   every seat whose active code moved (or that was never asked of this
   node), the seats a pane holds first (`seat::read_ahead`): a pane's seat is
   listed and its load queued as its own bytes land, whatever the rest of
   the read still waits for, and the seats no pane holds are listed together
   once the last of them is read. Then it returns: nothing waits on a load. A head that
   moves the height (`Session::head_heard`, off the node's `/v1/heads`) is
   handed to `Network::head_reached`, which repeats it where the roster is due
   (`Network::deployments_checked`), one read in flight at a time; a read asked for during one starts when it ends. A load that finds the drawn view already current
   (`Loaded::Unchanged`) only calls `View::reconnect`: its node
   subscriptions open again on the new connection (a `program.changes`
   follower is told to re-read first), and its other tasks of the previous
   connection are refused `stale_connection`.
2. **Blob → section.** `backend::views::view_of` fetches the program's code
   blob (`/v1/blob/get`, through the blob store `backend::blobs`, a disk
   cache under `cache_dir()/blobs/`, which takes over the `programs/` folder
   earlier releases kept code in the first time it opens, that
   keeps it framed as the node does, `program <len>\0<body>`, since its id
   hashes the frame and the id alone cannot give the kind back),
   checks the hash, strips the git-style header (`unframe`) and returns the
   `ducktape.view` custom section (`views::VIEW_SECTION`) — or the whole
   blob for a **bare** entry (a view with no program behind it).
3. **Compile.** `View::load` (`runtime/view/lifecycle.rs`) on the loader thread:
   `DUCKTAPE_VIEWS_DIR` override first (`seat::view_override`, unverified, logged),
   then a view the app ships (`OsServices::bundled_view`), else the network's bytes.
   Either way `View::prepare` reads the manifest
   (upstream `view_wire::manifest::read_manifest_noting`; a capability this app does
   not know is warned of and grants nothing), logs `view_wire_differs`
   when its wire is not this app's (the view runs all the
   same, and a failure of it says so), and hands the code to the view runner
   (`ViewRunner::prepare`), whose answer is a future: the browser's runner meters
   the code in a worker, so the page's one thread only awaits it (`crates/host-web`).
   The wasmtime runner (`runner/wasmtime.rs`, the desktop's
   and Android's) compiles it with Cranelift once `view_meter::accepts` takes it, finds
   the compiled module by the code's sha256 while anything holds it, and keeps
   compiled code across launches as one file per code (`code_file`), mapped as it is;
   `runtime::manifest_of` reads the same manifest again for the tab's name and icon
   and the capabilities.
4. **Seat / mount.** A **seat** is `seat::Mounted`, one per
   `(program, instance)` in its network's seat registry (`Network`'s
   `seat::Registry`), holding a `Slot`:
   `Loading → Fetching → Read → Listed → Compiling → Compiled | Ready(View) | Empty | Failed(Failure)`,
   and a `wake` (`watch::Sender<()>`) the loader signals when a load
   installs, a stage shows or a retry is asked. A pane's entity is
   `runtime::Seat` (`seat/entity.rs`), made by `DeskSeats`
   (`shell/entities/seats.rs`, from its observers of `Windows`, `Nets` and every
   window's `Desk`) for every view pane the desks hold and keyed by the
   pane's `instance`; it is `place`d in the window whose desk holds the
   pane. `Seat::new` claims
   seat `(program, 0)` or makes a new one and subscribes to its `wake`.
   A preloaded seat (instance 0, no pane) stops at the compiled code:
   `Compiled(ViewCode)` keeps the blob it came out of and the manifest
   (name, icon and minimum width, which the rail and the layout read)
   and, on a runner that holds code again (`ViewRunner::holds_again`:
   wasmtime with its code cache), lets the module go (`ViewCode::unheld`),
   as a seat its last pane left does (`let_go`): no instance exists, no
   `init` runs and no compiled code is held for a program nobody has
   open. The pane that claims it queues it as a load: the loader holds
   the module again from the code cache (`seat::hold_code`,
   `ViewRunner::held`, which may read and deserialize the whole file, so
   the window thread never calls it) and parks its start for the seat
   (`View::start`, nothing fetched or compiled again); with that file gone the load fetches and compiles
   it. A seat claimed while its preload is on the way keeps the module
   that preload made, and the pane starts it once the preload lands.
   No loader seats a view or begins a call into one: over an empty seat a
   pane holds, the prepared code is parked on the seat (`Loaded::Seat`).
   The window thread asks for an instance (`View::seated`) and awaits
   its `Landing` before asking for `init` (`seat::start_in`) or a
   replacement's `restore` (`seat::swap_in`). On desktop and Android
   the runner pins the prepared module and starts the instance's own
   thread. That thread creates the store, links and binds the exports,
   then reports a fault or returns the ready instance's handle and
   serves its calls. The wasmtime runner's `ViewLimits`
   (`runner/wasmtime.rs`) bounds linear memory and tables at the
   `memory.view_bytes` setting `prepare` was given (`backend::view_bytes`); a
   grow past it traps as `Fault::Memory`.
5. **Turn / tick.** A seat is never stepped inside a draw. Every wake ends in
   one `Seat::turn`: a kernel reply (`Replies::changes`), a due
   `clock.ticks` item (a timer the turn re-arms), a `ViewTree` event, moved
   props (`Seat::set_props` from `Seats`, compared), the theme, the seat's `wake`
   (install, stage, retry) or a busy frame (`frame.busy` arms one
   `BUSY_FRAME` timer, never back to back). `turn` is entered at app level
   only: anything reachable from a window callback or an entity method
   goes through `Seat::wake` = `cx.defer(turn)`, because `turn` updates the
   window itself. One tick per draw: a turn whose tick gave the tree
   something to draw (a new tree) dirties the
   tree and holds the seat until it has drawn (`render::Drawn`, sent by
   every render), and a turn asked for meanwhile runs right after the
   draw; a tick that answered `unchanged` and moved no document dirties
   nothing and holds nothing. So every frame the view makes is drawn
   before the next, as when it ticked on the draw path: the first draw of
   a fresh view shows its first frame (the keys a pane hands its first
   control go by it) and a reply's chain of ticks advances one frame per
   draw. The AX door turns
   every seat before a read
   (`Seats::settle`) and waits for each tick in flight to land
   (`Seat::landing`), then for the frame that change asks for, so the tree
   it reads has what the view has answered.
   `turn` → `View::redraw`: it merges pending inputs, drains
   kernel `Replies`, fires due `clock.ticks`, syncs visibility, offset and
   route subscriptions, and — only if something is pending, the frame said
   `busy`, or there was never a first tree — calls `View::tick`: `arm`
   starts the fuel count full, the runner's `begin_tick` runs the wasm with the encoded
   events, `shape` decodes the returned `Frame` (`view_wire::decode`
   refuses one nested deeper than `view_wire::MAX_DEPTH`) and sanitizes it,
   taking the frame's style entries into the held table; a frame `shape`
   refuses ends the view. `merge`
   applies tooltip replies and patches onto the held root. A changed root
   bumps `frame_rev`. A patch `merge` refuses does not fault: the held root stays,
   `frame_rev` bumps and `Event::Resync` asks the view for a full tree.
6. **Frame → render.** When `frame_rev` moved, `turn` takes the held
   tree, its pictures named by hash alone, with the seat's picture bytes
   to resolve them (`View::drawn`; the tree draws a hash through
   `ViewTree::set_pictures`), wraps the root in
   `native_root` (an id-less full-size container: giving it an id would
   shift every `AuthoredPath`) and either `ViewTree::replace`s the existing
   tree or, for a new view instance, builds `ViewTree::new(root)
   .with_presentation(old.presentation())`; the seat notifies, and the
   pane (`layers::PaneView`)
   draws `seat.tree()` cached (with a11y on too) inside the
   `view/<program>` mark, laid out from `seat.min_width()`, or its `Standin`
   while it holds one (a load, a failure, a stopped view), over any tree it
   keeps. `ViewTree::node` (`render.rs`) is the dispatcher: one
   method per `Node` variant, each building GPUI / gpui-kit elements.
   Native state that must outlive one frame (focus handles, field text,
   scroll offsets, list state, decoded images) lives in maps on `ViewTree`
   keyed by `AuthoredPath`, the chain of wire ids from the root down; id-less
   nodes share their nearest identified ancestor's path. A field asks GPUI
   to reveal its writing line on focus and when the visible viewport changes.
   `render/layout.rs` scopes that request to the field's prepaint, whether in
   its slot or floating, and routes it to the scroller around its authored
   path after layout. Plain scrollers and both kinds of virtual list use their
   own viewport and offset to show the field if it fits, otherwise its writing
   line. `reveal_around` carries both extents across flowing frames in the
   host's `runtime::Reveal` event so the scroller, not the field's current
   clip, decides what fits. Ordinary draws do not override manual scrolling.
   `ViewTree::replace` (`render/commands.rs`) walks the new root and `retain`s each map to the
   paths it still mounts. Every sized list (a `List` or `UniformList` whose
   sizing is not `Infer`) below the root and outside an overlay, sheet,
   deferred or anchored node is a state owner: its own gpui view
   (`render/boundary.rs`, `Boundary`), notified as a Zed pane item is when
   something touches a path under it: a frame's patches (`runtime::Touched`,
   the index paths a patch changed, followed through later patches), a whole
   frame's changed subtrees, a moved style or preorder place, or a host change
   at a path (`ViewTree::touch`). A touch outside every owner notifies the
   tree; every frame the tree takes in notifies it too, and the seat holds its
   next tick until that draw says `render::Drawn`. What a draw registers (links, claims, composites, pictures,
   sideways scrollers, a portal use) belongs to the owner that drew it and
   lives while that owner is mounted.
7. **Input back.** Element listeners (`render/interactivity.rs`,
   `render/inputs.rs`, …) `cx.emit(wire::Event)` with the view's handler
   ids; `Seat` subscribes (`runtime/seat/entity.rs`), drops an event
   addressed to a generation or revision no longer seated, pushes the event
   onto `view.pending` and turns. The listeners also stamp the tree's
   **transient activation** (`ViewTree::activate`: a press, a key but
   Escape, typing, an AT press), which the turn carries to
   `view.activation` with the keys held then (`ViewTree::activate_holding`:
   a `link.open` pressed holding ⌘, Ctrl off a Mac, opens in a new pane
   beside the view, behind it, with Shift in front; in the headless layout
   in a window of its own): `link.open`,
   `link.window`, `link.pane` and
   `clipboard.read`/`write` need it fresh (5 s) and take it, one input
   admitting one call. Every focus-moving `host.widget` command and a
   dialog's auto-focus need the pane's keys free instead (`Seat::keys_free`),
   judged as the command runs. A view hears only what its elements' own
   listeners emit: no window-wide input (pointer moves, keys, IME, file
   drops) reaches it.
   A text field (`Node::Field`, one line or many) is the kit's editing
   engine's (`render/inputs.rs`): every key, selection, IME preedit and
   undo is the engine's, the view hears each change as `Event::Text` at
   the host's `revision` with every mark but a find's `Found`, which the
   host only draws (`Mark::reported`), and asks for an edit with
   `host.widget`'s
   `Replace` against the revision it has seen; a stale ask is carried over
   what was typed since (`view_wire::rebase`), never dropped. The view's
   own text is adopted only on a fresh mount or when its `generation`
   moves. A key the view claimed reaches it as `Event::KeyDown` on the
   field's `on_key` and never the engine; Backspace, Delete, Tab and undo
   are never claimed.
   Imperative view requests (`host.widget`: focus, scroll, cursor, a
   field's edit) are refused at once when their target is not in the tree
   the view shows now (`invalid_widget_command`); admitted ones queue in
   `view.widget_commands`, then run in the pane's window one frame after the draw
   that mounts the tree (`Seat::run_widget_commands`: an `on_next_frame`
   inside an `on_next_frame`, since a next-frame callback runs before the
   draw), through `ViewTree::execute_widget_command`, re-checked for mount
   (`widget_unmounted`); the turn that carries the answers back is deferred.

**Hot swap.** When a block moves a program's active code, the load thread
prepares the new code (`ViewRunner::prepare`) and parks it on the seat
(`Mounted::swap`, `Loaded::Swap`); the seat's own thread runs the swap
(`seat::swap_in`, wasm-mobile SPEC §4.6) once no tick is in flight and the
drawn view has taken the input it heard (answers owed to it hold nothing
back): the old view's `snapshot` (only if it has ticked
at all, else the fresh one is `init`ed), the fresh instance, its `restore`,
its `first_frame`, each begun once the one before landed. Only an in-place
runner guarantees an immediate answer. The seat does not turn the
drawn view meanwhile (`Mounted::owned`), so nothing can tick it between
the snapshot and the install. The snapshot is taken mid-work: the old
instance's requests end with it, and the fresh instance's `attach` asks
again for what its state wants; input heard while the replacement is
prepared ends with the old instance too. A view whose snapshot refuses
(code built on a view SDK that refused while busy) or traps is replaced
without its state (logged `view_state_dropped`). When newer code fails to
load or swap, the pane says so in a bar over the drawn view (`seat::Notice`, with Retry), as it
names the file of a view drawn from `DUCKTAPE_VIEWS_DIR`. One whose
instance dies under the snapshot keeps its seat and the next block asks
again (the death waits on the view,
`View::parked`, and the seat's next turn in front takes it up before
anything else begins a call: the drawn view revives on a new page, SPEC
§6.5), and one whose fresh instance dies
under its restore (the drawn view untouched). The swap
installs only if the seat's `generation` is still the one it was asked for
and its network is still on the node it was asked of (`Connection.rev`). The
new view is `staged`: its first tree is already in `frame`, so the next
redraw routes its requests without a tick.

On the phone a view's page can die while the app lives (`Fault::Runner`).
The host keeps the view's last snapshot (`View::kept`, asked at the first
turn after a tick once the last is older than `Limits::snapshot_every`,
busy or not), and a death revives the view the way a swap carries it
(`View::revived`, `seat::take_up`): a new instance of the same code on a
new page, restored from that snapshot (or `init`ed where none is kept yet),
its first tree drawn and installed by `swapped`, and its `attach` asks
again for what its state wants. Input heard since the snapshot, and a tick
in flight at the death, end with the dead page. A death under the revive
stops the view with its reason. The desktop runs views in this process and
revives none, so it keeps no snapshot for a revive.
Pictures move over. A new instance means a new `generation` on
`Seat`: handler ids are fresh, and only `NativePresentation`
(field text, selection, focus, scroll offsets, decoded pictures) carries
across into the new `ViewTree`. A snapshot the new code refuses falls back
to `init`.

A pane leaving its desk keeps its view's state past the instance while
`Limits::snapshot_to_disk` holds (the desktop and the phone): `Seat::hide`
asks the view for its snapshot (`seat::leave_in`, after a tick in flight
lands), and `runtime::left` keeps it beside the program's store
(`<store>/<chain>[/accounts/<n>]/<program>.left/<sha256 of the route>`).
The next instance seated on that route (after a network switch, a pane
reopened, a link) starts from it (`seat::start_in`, `View::started_from`,
the restore half a swap runs) and draws what it read before its first
frame, and the file goes as it is taken up.

**What fails how.** A seat that has no view holds a `Standin`
(`seat/standin.rs`, compared: it notifies only when the words move) that
the pane draws: the load's stage words while loading; the network's word
for `Slot::Empty` ("This network has no `<program>` view. An admin can
activate a deployment that ships one."); or a `Failure` with a
title and Retry — `Unreachable` (node or blob), `HashMismatch`,
`NotListed` (a read roster leaves the program out; a pane claimed before
its network's roster is read stays loading, and the read loads it),
`Trapped` (a wasm trap, the panic message
the view's `ducktape_view.panicked` import left when there is one, read
by `runner/wasmtime.rs`'s `panic_message`), `Refused` (bytes this build does
not run, or a load overtaken), `Wire` (built against another wire than
this app's). A failed candidate's code is held off (`seat::Retry`) until
the roster names other code or the person presses Retry (`seat::retry`).
At run time a trap or a frame `shape` refuses latches `view.fault`: the view never
ticks again and the standin shows the message. `Fetching`'s byte counts are
written once at zero and never advanced.

## 4. Life of a request

```
view ─ Request{id, kind, payload} ─► View::answer ─► kernel::answer ─► handler
                                        │ capability gate                    │
                                        └─ host.widget/session/log locally   ▼
view ◄─ Event::Response{id, done} ◄── Replies (drained at next redraw) ◄─ views-kernel task
```

Every code the host refuses a request with below (`unknown_request`,
`stale_connection`, …) is a const in `view_wire::methods::refusal`, with
its meaning; the host and the views name the const, never the string.

1. **Ask.** The view's `tick` returns requests in its `Frame`. `View::answer`
   (`runtime/view/requests.rs`) splits the kind with `Capability::of_kind`
   (a kind that does not split is
   `unknown_request`), and refuses `undeclared_capability` when the
   manifest did not declare it (logged once per capability).
2. **Route.** `kernel::answer(view, capability, operation, id, payload)`
   tries `clipboard::answer`, `notify::answer`, `store::answer`, then its own
   arms: host methods (`host.visible`, `host.badge`, `host.network_mark`, `host.title`,
   `host.route`, `host.showing`, `host.screen`, `host.navigate`, `host.return`, `host.offset`,
   `host.id`,
   `link.open`, `link.window`, `link.pane`, `clock.ticks`) are answered at once from app state
   (`host.screen` is a subscription to the routes the program's views show
   on screen, `kernel/screen.rs`; `host.navigate` is the view's step in its
   window's history, which each shell keeps as a `history::History`, and
   `host.return` the subscription the shell answers Back on, a place handed
   as a pending route is, `runtime::return_to`); node methods are spawned. Three kinds
   never reach the kernel and are handled in `View::answer` after it
   returns `false`: `host.widget` (the one MessagePack method: a `WidgetCommand`),
   `host.session` (the props subscription) and `host.log`.
3. **Relay.** `kernel/node.rs` `spawn_method`, behind `spawn_asked` and
   `spawn_consented`, first checks in `connected`
   that the view's own connection (`View.connection`, taken at start and
   at each reconnect) is still its network's current one (`Connection::stale`)
   (else `stale_connection`), and asks the node that connection names (else
   `not_connected`); then it takes an in-flight slot (`Replies::admit`) and
   runs the handler
   as a tokio task on `views-kernel`, owned by `view.tasks` as a `NodeTask`
   that aborts on drop (cancel, swap, teardown). The node is asked once,
   and a transport refusal is the answer: `rpc_client` when nothing reached
   the node, `node_failed` when the request may have and its answer went
   missing, so a submit is never signed again. A node's own refusal is the
   answer too. The view decides whether to ask again. The client sets no
   deadline on the connect or the answer, and reads an answer whole.
4. **Sign.** A read: `backend::signed_query` signs a `Frame` under
   `QUERY_NAMESPACE` (`ducktape:query`) with the seated key, or with the
   process's throwaway `reader_key` while nobody is signed in. It carries
   no salt, and its anchor is the newest head the node's client heard
   (`Client::heard`, from its `/v1/heads` follow and every `/v1/status`;
   a status read first when it heard none). The node answers a query only
   while its anchor is one of the last 256 blocks: on an `anchor` refusal
   the client reads the status and asks once more on that tip. It reads
   the confirmed layer (`Layer::Confirmed`): what blocks wrote, the state
   `program.changes` reports, so a frame the preconfirmed layer ran and a
   block then ran otherwise never shows.
   Every other read of a node (blocks, frames, blobs, the catalog, proofs,
   traffic, storage, and the `/v1/changes` and `/v1/watch` sockets) carries
   a read pass as `?read=`: a `Frame::read` under `READ_NAMESPACE`
   (`ducktape:read`), naming nothing it reads, signed by the same key
   the network's seat picks (`NetworkSeat::query_signer`, set as
   `Client::reading_as` by `NetworkSeat::client`; `backend::rpc_client`
   reads as the device's reader). The client keeps one pass while its anchor is
   in the window and signs a new one past it, or once on an `anchor`
   refusal. A network that sets read lists answers each read by what the
   pass's key may read; one with none ignores the pass.
   A write (`op.submit`) waits in its network's outbox (`kernel/node/outbox.rs`),
   one queue a network in the order written, and is answered once a block
   carries it. On the newest head the heads feed (`/v1/heads`) brings,
   `noded_client::landing::Landing` signs it: `Frame::sign` builds
   `Body{scheme, signer, network, anchor, salt, target, payload}`, the scheme
   the signer's own (`Signer::scheme`: Ed25519, or MlDsa65 once the device
   moved, §6 step 5), anchored on that head, with a random salt (`wire::salt`),
   and signs `abi::encode(body)` under `FRAME_NAMESPACE`; the bytes go to `/v1/submit`
   in a `wire::Submit` with `preconfirm: Preconfirm::On`, so the node runs the
   frame at once and keeps its writes in the preconfirmed layer. Its predicted
   receipt ends nothing. On each later head the outbox looks the frame up by
   id (`/v1/tx`): carried, the write ends with that block's receipt; not
   carried, the same frame goes again while its anchor is one of the 256
   blocks before the head, and past that window it is signed anew, since the
   node refuses an expired frame (`anchor`) and a block runs a frame at most
   once (`duplicate`), so a lost answer never lands a write twice. Only a
   refusal of the node's own other than those two ends a write sooner. The
   salt is what makes two identical writes two frames. With no seated key,
   or with it locked before the write is signed, the request is refused
   `session_locked`. The outbox is its `runtime::Network`'s: a reconnect
   leaves its writes running on the new node, the network's end lets them
   go, and `op.held` tells a view the writes held for its program and
   key and the ends it was not there to hear. A guest's write goes once
   through its home network's node and answers `InDoubt` once pooled. A write
   made outside a view (`runtime::send_landed`: the CLI's `send` and the app
   gateway, and the host's own quickchat, identity, recovery-key and key-move
   writes) is driven by `noded_client::landing::land` on the heads it follows itself. A step runs
   to its end before the newest head is taken. A heads feed whose client has
   heard its node's block time waits for the node, and ends only when the
   node refuses it; that refusal ends the writes it carried.
5. **Reply.** The handler pushes into `kernel::Replies`, a per-view queue
   only a redraw empties. `Seat` awaits `Replies::changes`
   and turns; `View::redraw` drains the queue into
   `view.pending` as `Event::Response` values, so the answer reaches the
   view on its next tick. Nothing wakes the wasm from another thread.
6. **Subscriptions.** `program.changes <program>` and `program.watch` (`kernel/node/standing.rs`:
   one WebSocket `/v1/watch/<program>?keys` (the keys alone) per node and program, held while a
   follower's view is on screen (a desktop pane: presented, its window not hidden nor its pane
   covered whole by the panes above it or one filling the desk, `Layout::covered`), a notifier's always, and the app in front; a `program.changes` follower back is
   told to re-read first; a node with no such route answers 404, and the feed opens
   `/v1/changes/<program>?keys` instead and ends every `program.watch` `unsupported`, deciding
   again at each reopen). A `program.watch` is a standing query (`Call{target, body}`): one per
   node, target, body and signing key, held from its first follower's request, asked
   (`Watch::Ask`, a signed query frame) whenever a socket is open, answered at once to a later
   follower from the last answer, held with its answer while its followers are away and across
   a view's replacement (the new instance carries its predecessor's holds until its first redraw
   asks its own), asked again on every reopened socket (an answer whose bytes match the last
   tells no follower; one that moved is the item, never a re-read), and dropped (`Watch::Drop`)
   with its last follower. Its items are `Some(answer)`, `None` (ask it yourself: the node could not run it)
   and a refused re-run as a refusal with `done: false`. An ask the program refuses ends it; a
   stale anchor (asked again at once, then at the program's next block), a locked session or a
   node error at ask time keeps it held, told once as a refusal with `done: false`, and asks it
   again at the program's next block or on a reopened socket. A view hears
   every request it has on one feed through one joint, so one block's change and answers land in
   one redraw. `chain.heads` (`heads`: one WebSocket
   `/v1/heads` per node, each follower holding the newest head, on the
   same terms), `live.publish`/`live.subscribe`/
   `live.tracks` (`kernel/live.rs`: a request on the connection's live
   session, opened again on a lost session or a reconnect, its items the
   node's objects and announces), `voice.open` (`kernel/voice.rs`: the offer, then the call's
   state and data-channel text from its own thread, `crates/voice-call`), `clock.ticks`, `host.session`,
   `host.route`, `host.return`, `host.offset`, `host.visible` answer many times with
   `done: false`. After each item a node subscription parks on the
   `drained` watch until a redraw takes the queue
   (`Replies::subscription_item`), so a slow view holds its own backlog on
   the socket. A `program.changes` or `chain.heads` the node cannot serve
   ends with the node's error (`done: true`). A cancel drops the task and
   with it the socket.

`program.describe` (`kernel/describe.rs`) is the odd one: it fetches the
program's current code blob, compiles the `ducktape.describe` section once
per code id, runs it on the blocking pool in an import-free fuel-bounded
instance, caches every answer by (code id, op hash), and
answers `None` on any failure but a transport one, which becomes
`rpc_client`, the answer as for any node call.

`blob.manifest` (`kernel/node.rs`) reads any blob the same way, through
the blob store (`blobs::kept_bytes`), and answers the blob's size, whether it carries
a view (its `ducktape.view` section, or the blob itself when it is a
view-only entry, known by its manifest section) and that view's manifest
as the loader reads it. The bytes stay on the host.

`blob.get`, `file.save`, a phone's file keep and `sound.play`
(`kernel/node.rs`), what a `duck://` file or blob link reads (`node/artifact.rs`:
a file's path is stated at the head, its object and chunks read by id),
and the pictures and video a view names by their blobs
(`runtime/pictures.rs`) read through the blob store too: a blob read once is kept on disk under its id and read from there
after, by every view, every seat and the next launch. A blob's bytes never
change, so nothing is evicted.

`blob.section` (`kernel/node.rs`) reads a blob the same way and answers
one custom section of it by name (a program's `ducktape.schema`), `None`
where the node holds no such blob and no section where the blob carries
none by that name, so a view reads a program's interface without the rest
of its code.

`link.read` (`kernel/node/link.rs`) reads what a link holds, a range at a
time, bounded by the host's `view_bytes`: a `duck://` file or blob off the
node its chain names (`artifact::range`, `kernel/node/artifact.rs`), or an
`http(s)` link fetched from this machine, at a public address only. The
view gets the bytes from the asked offset, the status, type and total, and
where the next read starts. Any other link is refused `malformed_request`.

## 5. The app's own state

The shell's state is a set of entities (the shared ones in
`crates/host/src/session/`, the desktop's windows in `shell/entities/`), each written
by its own methods and by nothing else, each compared before it notifies;
the layers observe them and draw; the controls call their methods. What
crosses entities goes by observers and events, or by one-way calls
(`Windows` into `Nets`, each window's `Desk`, `Overlays`, `Spotlight`, and into
`Toast`, `Prefs`, `Account`, `Notifications`, `Session`), never back
into the caller. The cycles:

```
shell control ─► entity method ─► its compared state ─► the layers observing it re-render
                                        └─ observers / events ─► another entity's method (Windows.active from a Desk,
                                                                   Seats from Windows, Nets and every Desk, Windows from Nets,
                                                                   Rail from LeftNetwork)

loader / roster thread ─► runtime::changes_channel ─► Rail::refresh (rows, compared) ─► the layers reading the rail
                       └─► a seat's wake ─► Seat::turn ─► its pane's tree
```

No clock beats for the whole app: each timer belongs to the entity whose
value it moves (`Toast`'s 3.6 s
dismiss, an open menu's 1 s ages in `layers::Chrome`, a `Seat`'s clock
items and busy frame), so with motion off an app with nothing moving
draws nothing.

- **Session** (`crates/host/src/session/node.rs`). `SessionState`, compared
  before it notifies: the endpoint being typed, the
  node reached (`connected_rpc`, `network`, `chain`, `other_chain`),
  `connecting` and the node it reaches for (`reaching`: the address the
  attempt was started with, not the field's text), `link` (`Link`:
  `Connected`; `Reconnecting` through a restart, a refused connection or a
  proxy's 5xx; `Disconnected` when the node refuses this app, the device is
  offline, or the heads socket ended until Retry, decided by `Link::after`
  from the error), the failure under the address field. The
  entity owns the connect attempt and the follow of the node's `/v1/heads`
  socket as `Task`s (dropping one cancels it: a new attempt drops the last,
  disconnect drops both), a `StatusSource` (a closure answering `/v1/status`,
  asked at connect and after a lost link) and a `HeadsSource`, each made for an
  origin by the `Reach` every `Net` takes from `Common` (`Reach::nodes`, the
  node's own `/v1/status` and heads socket; a shell's tests reach `still`
  nodes, which never answer, and hand each node they mean to answer a source
  of their own),
  writes `Chain` from each head and each status answered (`height`, `heard`,
  `block_seen`, the node's status) and
  `Screen`, and pushes the network into `Account::take_up`. Strictly one
  way — Session → Account → Screen — because an entity read under its own
  `update` panics: `Account` never reads `Session`.
- **Nets** (`shell/entities/nets.rs`). One app process holds every
  network this device knows at once, and `Nets` is the one owner of a `Net` for
  each (its own `Session`, `Account`, `Chain`, `Rail`, `Notifications`, `Seats`),
  keyed by chain, connected whether a window shows it or not (`sync_recent`) and
  held until the device forgets that network, its key held until a window shows
  it (`show`); `Windows` only asks it for a `Net`, hears each one it holds (one
  it drives before driving it) and says which its windows show (`hold`), and a Recent
  network whose node does not answer keeps its Net, which connects again
  when the person opens that network. A console shows one
  Net (`home`): switching to any node of a network already held moves the
  console to its Net, or brings that network's own console forward, and
  moves that Net to the node picked (`switch_by`, `reach`), and Open separately gives a network a
  console of its own (`open_apart`). The Nets held are a slice of their
  own (`Nets::slice`), from which the network rail reads each network's unread
  count and whether it is connecting (`chrome_drawn.rs`, `NetworkTile`), and
  Spotlight, `DeskSeats` and the sidebar slots read the same list.
- **Known** (`crates/host/src/session/known.rs`). The one owner of the
  networks this device knows, for every Net and window: `KnownState`, the
  nodes reached (most recent first, the boot node first) and the rail's
  order, as prefs.json keeps them. Every write of them (a node reached, a
  sign-in noted, a forget, a move) goes through `Known`, which writes
  prefs.json, reads it back and notifies only when it moved; every list of
  networks and every `Session` reads it, so a forget on one Net reaches
  each window's rail at once. `Known` also keeps the last network mark by full
  genesis, never by node address or display name. Only the program bound to the
  `profile` role may supply `host.network_mark` on its connection. `Seats` routes
  its digest or explicit clear to that session. A mark from a past connection
  does not follow the person to another network. Forgetting the last node drops
  the reference. The app keeps no second copy of the picture: the same blob
  store and fitted raster cache draw the rail, the phone header and drawer,
  and Settings. Off-network the store reads the verified blob without a node;
  missing or undecodable pictures show the initial. `network_mark` sizes the
  initial, the tile its caller fills, to the slot; a drawn picture stands alone
  at that size with nothing behind it, so the picture's own shape, transparent
  corners included, is the slot's shape. Logo in the current
  network's settings opens the role's view, if it ships one. The view alone
  reads profile entries, checks editing rights and submits edits.
- **Account** (`crates/host/src/session/account.rs`). `AccountState`: `key`
  (the seat's `KeySeat` for the network, copied only by `seat_moved`),
  `account`, `busy`, `error`, `approve`,
  `link_code`, the passkey step, `welcome`. Every path that makes an
  account (the account step, a passkey, a founding) lands it through
  `arrived`: the desk, and `Welcome`. Each sign-in call is a `Task`
  it owns (`seating`, `call`, `link`, `passkey`), and a step's secrets (the
  recovery phrase) live in the entity and go with the step.
- **Events.** `SessionEvent::{LeftNetwork, Toast, Connected}` and
  `AccountEvent::{Toast, Welcome, Approved}`: `Windows` subscribes
  (every desk cleared and what is open over it closed, the console
  brought forward, a new account's rooms (chat) opened with Help in front
  of them, "Add a device…" closed),
  `Toast` shows the toasts, `Rail` clears its badges on `LeftNetwork`.
- **Desk** (`shell/entities/desk.rs`, one per window: `Slice<Layout>`).
  The panes as `ui/layout.rs` lays them out — which program is where,
  their frames, stacking, focus, the keyboard's hold — moved by its
  methods (`select`, `open`, `split`, `focus`, `cycle`, `fill`,
  `set_frame`, `hold`, `release`, `close`, `popin`, `resize`, `seed`,
  `clear`), each a compared edit that frames what has none and settles;
  `moved_by(PaneMessage)` names the method for a pane message that stays
  on the desk. A drag calls `set_frame` on every pointer move (compared: a
  pointer that stays put notifies nobody). The desk's size and its seed
  come from the pane layer's next-frame callback (`PaneLayer::shown`:
  `resize`, then `seed` with the program in front), never from a draw.
  The desk also keeps the window's history (`crates/host/src/history.rs`:
  the visits the person made, across every pane, each a pane and the place
  its view named, bytes only that view reads). An edit that brings another
  pane in front is an arrival (`Arrival::Front`, or `Arrival::Link` where a
  link was handed to it, whose place its view names next), a view's
  `host.navigate` names its places (`navigate`: a `Visit` adds a visit, a
  `Replace` returns to the visit of that place in the pane's unbroken run
  and drops every visit made since, or rewrites the current visit where the
  pane named no such place there; a pane that has named none stands on its
  view's root), and `back` focuses the pane
  of the visit before and hands its view that place over `host.return`.
  The pane in front draws Back in its title strip while the history leads
  back. The phone's `Stack` keeps the same `History`, stacked: one page
  shows at a time, so a seat's last visit leaves by its view's root.
- **Geometry.** `ui/layout.rs` is pure: `Layout` per window holds `Pane`s
  (frame, `instance`, `program`, z, title), focus, fill (the window in
  front covers the desk; frames untouched) and the desk size; operations
  (`split`, `cycle`, fill, place, measure). Sentinel programs:
  `EMPTY` (an empty pane shows the program finder), `HELP` and `MEMORY`
  (debug mode's Memory window, `layers::MemoryPane`).
- **Windows** (`shell/entities/windows.rs`). The OS windows: each one's
  handle, root view and own entities (`WindowEntities`: its `Desk`, what
  is open over it, its Spotlight, its `Front` — derived from the desk by
  an observer —, where the bar's well is, and the `Net` it shows), the
  `Net` each console shows (the console in front's `home`, each parked console's, a
  `candidate`'s; `Nets` holds every one), which window is the console in
  front and which is in front, and the program in front (`active`: the focused
  pane's, wherever it is, from an observer of every desk, or the one a
  pick or a link just opened), and `Popped` (the pop-outs' windows and
  the one in front, derived from the same observers, which the console's
  chrome lists beside its own desk's). Its methods are what crosses
  windows: `open` (an OS window, deferred) / `raise` / `forget_closed` /
  `quit`, `close_pane`, `pop_out` and `pop_in` (a pane keeps its
  `instance` on the way out and back), `open_program` (a tab, a pick,
  Spotlight or a link asking for a program: a program the desk does not
  show and a pop-out does brings the pop-out forward), `select_view`,
  `open_help` / `help_asked`, `open_link` (read against the `home`
  network's chain: this chain's link routes its view (a files link to a file whose
  extension a view's manifest `opens`, or to a part of that file named
  after it, routes that view instead with the whole path; a conversations
  link routes the first listed view whose manifest on this chain `takes` its
  resource's `{program}/{kind}`, seated at `manifest::Taken::route_for` that view's
  manifest level (from level 71 the kind first, `room:<id>`, so it never reads as
  a route of the view's own; then `kind:id` parts, seq), and one no view takes
  routes conversations' view;
  `runtime::opens`), a chain a `Net` holds opens in that network's own
  console, brought forward or opened beside the one in front, as a banner's
  row of it does (`open_in`, `front_console`), a known network's chain the
  account may visit is entered as a guest (`visit_as_guest`), any other
  chain's opens the seat and says why, an unlisted view toasts, a web link goes to the OS;
  the route is for one seat: the one `open_program` brings forward, or,
  for a view's link into its own program, that view's own, with nothing
  brought forward),
  `switch` (a node from a switcher: a network a `Net` holds comes forward in
  its own console, moved to the node picked; a node of an unknown network
  is asked for its chain first, and a network no Net holds is reached as
  a `candidate` and, once it answers, moved into the console,
  `console_answered`), `open_apart` (Open
  separately: that network in its own console beside the one in front),
  `leave`, `open_notice`, `sync_appearance`
  (the theme, and the OS's dark word back into `Prefs`), `swap_console`
  (the launcher and the desk are one window, resized in place; from an
  observer of `Screen`). A window's activation makes it the front and
  drops its desk's hold on deactivation; the notification centre hears
  which pane is in front from the same observers. Anything opening over a
  desk lets go of its hold; "Add a device…" closing tells `Account`.
  Links a banner posts and pages the passkey flow asks for arrive off the
  window thread on the `Posted` channel (`entities::posted`, drained in
  `shell/launch.rs`).
- **Toast** (`crates/host/src/session/toast.rs`): the notice up; `show` starts its
  own 3.6 s timer to `dismiss`. **Prefs** (`prefs.rs`): appearance,
  motion, the OS's dark word, the notice settings; each `set_*` writes the
  file, then the slice. **Notifications** (`notifications.rs`): the
  centre's counts and which views ask; `open`, `mark_all_read`,
  `clear_read`, `permission` (the free fn also reloads `Prefs`),
  `not_now`, `refresh`. **Rail** (`rail.rs`): the bar's rows off the
  roster's changes channel, each view's badge (`set_badge`), and where a
  link opens (`opening`): by the views' manifests, whose link facts the
  host indexes as each manifest is read (`list_view`), and
  `Opening::Waiting` while a network is in hand whose program list, or for a
  conversation or a file whose views' manifests, are not read yet, the shell
  holding the link until the rows move.
- **Halo** (`crates/host/src/session/halo.rs`): this computer's halo of the
  network, on a desktop alone (`OsServices::halos`). It starts once the
  network and the account are known and `Prefs::halo_on` holds for the chain
  (on unless switched off), hears its process's steps from the shell
  (`HaloTold`) over one channel it keeps for its life (every Net of one
  network hears the same process; a dropped Net leaves it, and the last to
  leave ends it), hears the chain list it over the halo's own `/v1/listed`,
  claims the node for the account when its Register asks that account, and
  reads what the owner rules there (halo `node`, `hosting`, `placements`,
  and `grants_of` for the programs a node can host). Each switch in Settings › Networks sends the owner's op
  (`attach`, `allow`, `place_on`, `unplace`) and reads back; a refused op
  keeps the rows and says why. A process that ends on EndpointLost starts
  again; any other end is Stopped (`HaloStop`: Unstarted, Exited with the
  halo's last line, or Unlisted), shown as a plain sentence with that line
  under it, until the person presses Start. A halo whose `/v1/listed` fails
  is stopped as Unlisted for every Net hearing it; an asked stop that ends
  after the switch is back on starts it again.
- **LocalNodes** (`crates/host/src/session/local_nodes.rs`, in `Common`, on a desktop
  alone: `OsServices::local_node`): the one owner of this computer's nodes'
  lifetime, each a process apart from the app that outlives it, and of keeping
  them on the release: it reads the release's `ducktape` at launch and for each
  founding (`current`), and when that is not the one in place it stops every
  node it runs (`Why::Update`), has `place` put the new one there once none
  runs (`Updating` until then), and starts them again on it, so a node always
  runs the `ducktape` in place; a refused stop leaves it unplaced and starts
  the others again. At launch it starts every workspace's node the person did
  not stop; `ducktape start` adopts one already running. It
  watches each to its end and decides what follows in `step`, a pure state
  machine: an end the app asked for is the answer of its `ducktape stop`,
  which asks the workspace's hold and so also reaches a node the app never
  heard running, and follows why it asked (a stop the person made stays
  stopped across launches, a restart starts it again, a stop for the release
  waits until it is placed,
  a removal answers teardown; a refused stop answers the founding or teardown
  waiting on it), and an end nobody asked for follows
  the node's own record (crashed while serving starts again, failed is shown
  with its log and left stopped, asked from outside is a stop the person
  made). Founding asks it for the release's node (`current`), then to run it
  (`run`), adopting a node already running there, and teardown to
  remove one (`node_removed`). Settings › Networks shows each network's node
  on that network's page (`shown`, matched by the workspace's descriptor) with
  Stop, Restart or Start, and the login switch under Every network on the
  list, both read again whenever the page opens (`reread`). While a node runs and the person has not answered
  (`Prefs::login_asked`), the console's desk asks once whether the OS should
  open the app at login (`asks_login`).
- **Seats** (`crates/host/src/session/seats.rs`, with the desktop's
  `DeskSeats` in `shell/entities/seats.rs`). Observes `Windows`, `Nets` and each
  window's current `Desk` and `SidebarSlot` by entity, refollowed whenever
  `Windows` or `Nets` moves, since a console switching networks gets new ones
  (`reconcile`): a new view pane gets a `Seat`, placed in
  its window; a gone pane's seat is told `hide`, its last intents routed,
  and dropped. A pane keeps its seat when it pops out to its own OS window
  (`WindowKind::View`) and back. It observes the session, the account and
  the prefs and hands every seat its props. A seat's `Intent`s route
  (`Seats::route`): `Badge` → `Rail::set_badge`, `Title` → the desk
  holding that pane (by its layout instance) `Desk::set_title` (a
  pop-out's `layers::Strip` also names its OS window "<program> —
  <title>", compared before it sets it), `Showing` → that desk's
  `Desk::set_showing` (the route an Artifact pane reopens and the strip's Copy
  link names, `Pane::link`), `Notified` →
  `Notifications::refresh`, `Seated` → every desk holding the view
  settles (a window placed before its view came widens to it), `OpenLink`
  → `Windows::open_link`, from that pane. `Seats` holds `Windows` weakly.
- **Where a new window opens** (`Windows::open_window`, `src/shell/address.rs`).
  The first window is the host's own; every window opened beside it is the
  host's to open (`OsServices::open_window`), asked with the window's
  address: a view's or an artifact's pane by its duck link, the app's own
  windows by a `ducktape:` address (ducktape:desk/CHAIN for a console,
  ducktape:settings/PAGE (last for the page left open),
  ducktape:help, ducktape:memory, ducktape:spotlight, ducktape:add-device,
  ducktape:consent, ducktape:account, ducktape:notifications; a menu of the
  bar is its console's). The desktop answers with an OS window, which
  `Windows` opens. On the web, Settings opens over the current console:
  `Windows::open_settings` asks the host before creating a pane, and
  `NewWindow::OverCurrent` directs the request to the current window's
  `Overlays`. Its `OverlayLayer` draws the movable dialog and its controls;
  closing it leaves the desk and the last selected page in place. Other
  pop-outs go to a tab of their own and leave no window in `Windows`.
  A launch handed such an address (the
  page's path, a later launch's arguments: `Windows::hold_links`) opens that
  window again once the desk is up (`Windows::open_address`), so a page
  opened on one shows what the window showed. A link a view asks to open is
  never read as one, so no view opens the app's own windows.
- **Start** (`shell/launch.rs::run`, the part after the host is up in
  `shell/boot.rs`). Makes the entities over the host's `Shared` (the
  `Common` entities and the first network's `Net`; `Entities::new`), the
  tray (`tray.rs`: an entity observing the home network's `Session`, `Chain` and
  `Notifications`, drawn once at start; its picks go through
  `tray::picked` to `Windows`, the notification centre and
  `notify::pause`) and the console (`Windows::open(Console)`), then
  wires what arrives from outside: open-URL requests and the links a
  banner posts (`Windows::open_link`, `Windows::posted`), a later launch
  of the app (`profile::Profile::serve`: `Windows::launched`: the console
  raised, a handed notice row opened through its network's notifications
  in that network's window, `--node` opening that node's network, then
  `Windows::open_link` for each link), what moving an earlier release's
  profiles in said (`Windows::moved`: a network a copy of that release
  still runs is left to it, its links and banners handed over its socket,
  and one moved in opens again with its windows), a window closing
  (`Windows::forget_closed`), the AX door (`Windows::served`,
  `Seats::settle`), the Quit action (`Windows::quit`). The entities and
  the tray live until the app quits. In the Headless layout
  (`Windows::headless`) the console shows only until the desk:
  `Windows::settle_console` pops each of its panes to a window of its own
  and closes it (on the web, only once its in-tab Settings closes).
  Without a console, the current program or dialog can itself host Settings:
  `WindowRoot` mounts an overlay layer while a program shows the dialog.
  `open_seat` opens every program in its own window,
  `Windows::show_spotlight` opens the launcher as a window of its own
  (`WindowKind::Dialog(Spotlight)`: a popup on macOS, an undecorated
  normal window on Linux, gone when it closes or loses focus, as tall as
  its rows up to `SPOTLIGHT_SIZE`; a program with a window of its own is
  listed once, marked open (`SpotRow::held`), and ↵ raises that window,
  ⌘↵ opens another window of it, `Windows::open_another`). Nothing brings the
  console back on the desk: an artifact opens in a window of its own
  (`Windows::artifact_window`, raised when its page is already open);
  On desktop, Settings is a pop-out like any program's, addressed by its page
  (`layout::SETTINGS`, its pane drawing `OverlayLayer` alone over the one
  Settings `Overlays` that `Windows` keeps, on the console's network and
  moved with it when the console switches network, so it cycles, carries the
  header and opens another as a program window does); whatever a
  pop-out's header opens that the pop-out does not draw itself (all but
  its own menus: Settings, "Add a device…", the network switcher) moves
  out as a dialog's foreign overlay does, Settings to its window and the
  rest to a dialog of its own; Account, Notifications, "Add a
  device…" and each consent ask open in a dialog window of their own
  (`Windows::in_dialog`, `WindowKind::Dialog`: one per dialog, drawn
  alone, gone when its dialog closes; a dialog opened from one moves to
  its own, and one the OS closes refuses its ask), a banner or a later
  launch brings no console forward (a launch with no link opens the
  launcher), each pop-out's header carries the network button, the bell, the node's status and
  the account (`Chrome::header`, their menus hanging in that window), ⌘N
  opens another window of the program in front, ⌘` steps through the
  app's windows (`Windows::cycle`), ⌘K in any of its windows opens the
  Spotlight dialog in Search and closes it again (`Windows::toggle_spotlight`, which
  toggles it over the console in the other layouts), where typing also finds the
  text in message and page bodies on every network the app holds, once per text in each opening
  (`Windows::search_bodies`: conversations' `TextSearch` and pages' `Search`
  through `backend::search::bodies`, the hits listed under Messages and Pages
  after the title rows, an answer for a text no longer typed left out), ⌘E opens it in Ask or
  turns an open one to Ask (`Windows::ask_spotlight`; Tab switches the two
  in the dialog), where ↵ sends what is typed, to the chip network's agent
  picked in Ask's menu while harness still lists it as `Askable`, else to
  harness's first `Askable` agent there, as a new quickchat in one quickchat `Ask` op
  (`backend::quickchat::ask`, a resend reusing its message id) and opens
  it (`Windows::ask`), the app outlives its last window
  (`QuitMode::Explicit` while headless), and
  `native::dock` keeps a Dock icon only while a window is open; adding a
  network ("Add a network…" in the Networks menu, Settings › Networks, the tray or
  Spotlight, each `NetworkAction::Add` to `Windows::act`, which calls `Windows::leave`) opens
  the console on the launcher of the network it starts: a blank `Net` comes into the console,
  and the network it left keeps its own `Net`, connected, as a Recent network's. Every list of networks (the network
  rail, the Networks menu, Spotlight, the tray, Settings › Networks, Connect, the phone's drawer
  and Settings tab) draws `ducktape_host::session::networks_of`, one row per network with its
  nodes, read off `Known`, in the order the rail keeps (`backend::network_order`, kept in
  prefs.json beside the nodes: a network reached first takes the last place, a forgotten one
  leaves, a rail tile dropped on another stands before it and one dropped below the last goes
  last, `NetworkAction::Move`), and hands its pick to its shell's
  one handler (`Windows::act`, the phone's `Root::act`). The network rail
  (`layers/chrome/network_rail.rs`) stands down the console's left in the Sidebar and MenuBar
  layouts, in place of their network button; Headless and a pop-out's header keep the button
  and its Networks menu. In any window past the launcher, a digit key switches to the network at
  that place in this order, as a click on its rail tile does, and does nothing on the window's own
  network (`desk::SwitchNetwork`, `Windows::switch_to_network_at`): ⌃1–9 on a Mac, Ctrl Alt 1–9
  on Linux, whose Ctrl 1–9 picks a window, and in a page Ctrl Alt 1–9, or ⌃⌘1–9 on a Mac.
  The switchers only switch, add and open the manager; a rail tile's
  menu also opens its network separately; the manager (Settings › Networks, a list whose row
  opens that network's page, the one `Overlays` holds by its place; the phone's
  Settings tab) also opens a network separately, sets verification and uses or forgets each
  node, and Connect forgets the node a row shows. On the phone, pressing Home's network
  title or swiping right on Home opens one drawer (`crates/phone/src/shell/networks.rs`).
  Its marks and names scroll together above Add and Manage. Each row sends `Switch` for
  the node it shows (`node_in_use`), including the checked row. Only `Session::switch`
  knows whether that means stay put or replace a pending connection. While waiting,
  Home shows the destination under the connected name; dismissing the drawer leaves that
  choice alone. A successful connection moves the check, a failed one leaves it in place.
- **Layers.** `layers::WindowRoot` (`layers/root.rs`, one thin uncached
  view per OS window) holds `Entities` (every app-wide entity and
  `Windows`) and lays the window's layers out as siblings. Before the desk
  the console draws `layers::LauncherLayer` (`layers/launcher.rs`,
  uncached: cached, the unlock screen moved by 1 LSB, and these screens
  gain nothing from the cache), which reads `Screen`, `Session`, `Account`
  and `Prefs` and picks by `Screen`: the frame with a `spin` figure on the
  left (written from its observers, or a frame after a screen change from
  a next-frame callback, as the unlock screen's pixels need; never from a
  draw), then `launcher/connect.rs`, `key.rs`, `recovery.rs`,
  `account.rs`. Its fields own what is typed: a change clears the step's
  failure (`Account::clear_error`, `Session::set_endpoint`), Enter and
  the buttons call the step's method with the field's text; what the
  entities reset without typing (a step's secrets as it goes, the address
  the session moved to) the layer writes into them from its observers. On
  the desk: `layers::Chrome` across the top, or down the left in the
  Sidebar layout (`layers/chrome.rs`, `chrome/sidebar.rs`: a cached view of
  the bar or the sidebar reading the entities alone, its menus hanging
  from their buttons: `chrome/menus.rs`, `chrome/bell.rs`; what is placed
  against it reads `chrome_inset`), `layers/panes.rs`
  drawing each pane's seat (its tree or standin) or the app's own body
  (`layers::EmptyPane`: the bare desk's figure or an empty window's
  finder; `layers::HelpPane`) under a cached `layers::Strip`, calling the
  `Desk`'s methods for what stays on the desk and `Windows`' for what
  crosses windows (`WindowRoot::pane_message`), `layers::OverlayLayer`
  (`layers/overlays.rs`, cached over `Overlays`, `Spotlight` and the
  slices its dialogs read) for Spotlight and Settings
  (`overlays/spotlight.rs` with its Ask parts in `overlays/spotlight/ask.rs`,
  `overlays/settings.rs`, their fields in
  `layers/fields.rs`) and "Add a device…" (`overlays/approve.rs`), a
  Search row's `Spot` resolved there, and the keys' handoff as anything
  opens over the desk or closes, the node's breath (`layers::StatusDot`,
  `layers/dot.rs`, a root sibling over the chrome's empty well at `DotSlot`)
  and the footer (`layers::ToastView`, `layers/toast.rs`, cached over
  `Toast`, `Session` and `Prefs`, drawn deferred over an open menu).
  `shell/windows.rs` is the geometry of where windows open, and how one
  leaves the screen (`remove`: its input let go first). Keyboard
  shortcuts are GPUI actions bound in `shell/keys.rs` under key contexts
  the windows set; each calls an entity method.

## 6. Sign-in and keys

Two different things, one after the other. The **key** is this device's,
made per network and kept by the OS. The **account** is the network's
identity that key signs for; another key already on the account admits a
new one.

```
Connect ─► /v1/status ─► keyring::bind ─► device key ─► account? ─► Desk
```

1. **Connect** (`crates/host/src/session/node.rs`). `Session::connect(origin)`
   builds the status source over `backend::RpcClient` and asks `/v1/status`,
   waiting for its answer. `connect_answered` takes a node on any contract
   whose status reads, then
   `noded_client::keyring::bind(disk, remotes, network, founded)` picks the key
   directory under `Dirs::remotes` (`<ducktape home>/remotes/` on the
   desktop): `<network>`, or `<network>+<founded>` when
   another chain already took the name (`other_chain`; the
   `network-founded` file remembers). `Account::take_up` makes the network
   current (another chain than the last leaves everything of it:
   `SessionEvent::LeftNetwork`), the chain id becomes
   `ducklink::ChainId::of(network, genesis)`, its `Network::connected` starts
   the roster read, `Account::open_device_key` and `Account::resolve` run
   in parallel, and the follow of the node's `/v1/heads` starts: a lost
   socket reads as `Link::after` its error says, and the next head recovers.
2. **Device key** (`backend/device_key.rs`, `Account::open_device_key`).
   An open reads every key the network's keyring keeps at once
   (`OsServices::network_keys`; on the desktop `device_key::open_all`) on the
   blocking pool, one open at a time (`device_key::turn`: macOS cancels a
   key question asked while another is up without showing it)
   (`rt::task::blocking`; the phone's `PhoneOs` opens its
   store the same way): it reads the OS
   store (Keychain, Credential Manager, Secret Service via the `keyring`
   crate; a 0600 file with `DUCKTAPE_DEVICE_KEY_STORE=file`), and
   `make_device_key` makes an ed25519 key only when the store answers that it holds none — unless a
   **legacy** password-locked keystore file is here (`KeySeat::Password`), in
   which case nothing is made and the key screen asks for its password. A
   store that errors is never taken for an empty one: its sentence lands on
   the failed-key screen, and nothing is made or kept over its key.
   The seat (`backend/session.rs`) is the one owner of each network's key.
   Seats belong to the app: one `KeySeats` is made with its `Common` and
   handed to every session, node and runtime connection of it, and a
   network's `NetworkSeat` is its seat there under its chain id, so two
   networks of one name hold two keys and two apps in one process (tests)
   share none. A seat is in one of
   `KeySeat::{Closed, Opening, Open, Password, Locked, Failed}`. `open_key`
   starts an open (refused while one is out or the key is locked, unless it is
   an Unlock, which replaces an open that never answered), an answer settles
   only the newest open, and an open lives only while its `Opening` does: an
   Unlock that replaces it, a Lock or the last session leaving drops it, and
   on macOS that ends its Touch ID question (`device_key::Prompt`: the one
   question an open asks, naming the network, with
   `LAContext.evaluateAccessControl` on the access control the items are made
   with, before each item is read without asking). The keys an open read go
   on to `Account::move_key`, so a move reads none again.
   `open_with` opens the legacy password key the same way; `seat_key` seats a
   key opened another way (`--live`, a founder, `ducktape-app send`), and
   `KeySeats::lock_signer` locks every network of the app.
   Writes sign only with an `Open` key; the menu, tray, Spotlight, key screen
   and a guest's signer read `key_seat` or the `AccountState::key` copy
   `seat_moved` writes on each seat move. No password, no phrase for a
   device key. The legacy file is opened once by `Account::unlock(password)`
   (`key_dir::open_password_locked`) and moved into the OS store (`device_key::save`, which keeps a key only
   where none is kept yet). `Account::lock` calls `lock_signer`, which locks
   every network's key, and each account whose key was open returns to `Screen::Unlock` (a session leaving a
   network drops only its own hold, `unseat`: the key stays seated while another
   session on that network holds it, `hold_seat`); `browse_without_key` opens the
   desk read-only. A network saved as signed in lands on the desk at once: while
   its key opens every window shows a loading state in place of the panes
   (`AccountState::desk_waits_on_key`), and a key that fails to open or needs its
   password shows `Screen::Unlock` in a console raised for it, in every layout.
   "Sign in" always opens the key afresh, and so does `host.show` `Place::Account`
   while no key is seated.
   Where the device stands is one outcome the host derives, `AccountState::standing`:
   `Standing::Checking` while the key opens or the node has not yet said whose it
   is, `SignedOut` with no key open, `NoAccount` once the node says the open key
   holds none, and `Account` with its number and name; a visitor stands by the home
   key it signs with, and is checking until this network has issued its account.
   The bar's account button and its menu, Spotlight's "Create account" and the
   tray draw from it alone: nothing while checking, "Sign in" signed out,
   "Create account" for no account, the name and the menu for an account.
3. **Account** (`backend/identity.rs` `account_of_key` →
   `Account::resolved`). A key with an account goes to `Screen::Desk`; one
   without goes to `Screen::Account`, which offers:
   - **Create**: `create_submit(name)` (`identity::create_plain_account`)
     or the passkey path: `Account::passkey_create(name)` → the host's
     `backend::passkey::create_account`, whose touches the shell runs
     (`OsServices::passkeys`, a `Touch` answered by an `Answer`). The
     desktop's (`backend/auth_page.rs`) opens the auth page (`AUTH_PAGE`,
     override `DUCKTAPE_AUTH_PAGE`) in the system browser with the request
     in the URL fragment (and the touch's `step`, `1/2`); the result comes
     back as a form POST to a one-shot loopback `Listener`, which answers the
     browser with its own Done (or That didn't finish) page (the auth page
     lives in `ducktape-industries/auth`). The browser's (`crates/web-shell/src/os/passkeys.rs`)
     runs WebAuthn in the page on the auth page's RP ID where the browser
     takes related origins, else opens the auth page in a popup that answers
     by `postMessage`. The identity program assigns the account number; the
     passkey then `AddKey`s itself with the device key's consent. A passkey
     on a phone joins through the browser's own cross-device sign-in.
     **Sign in with a passkey** (`Account::passkey_sign_in` →
     `backend::passkey::sign_in`): an existing passkey asserts, then
     `AddKey`s this device's key to its account.
   - **Join from another device** (`backend/join.rs` over
     `noded_client::join`): `link_start` shows
     a Crockford code (`new_code`); `join_from_device` posts the request to
     the relay and waits for consent. On a device already on the account,
     "Add a device…" (`shell/layers/overlays/approve.rs`,
     `Account::approve_find`/`approve_confirm`) calls `find_request`, shows
     `fingerprint` for both sides to compare, and `approve` signs the
     `Consent`.
   - **Recovery key**: `recover_submit(phrase)` → `join_with_recovery_key`
     types an existing 24-word phrase whose key consents to this device's;
     one phrase holds an ML-DSA-65 key and an ed25519 one, and the account
     is found by either. `Screen::Phrase` (`recovery_key_start` from the
     account menu) makes a new one with `new_recovery_phrase`, quizzes three
     words (`phrase_check`), then `add_recovery_key` adds the words' key of
     the device's own scheme to the account.
4. **Signing in use.** From then on every write a view submits is signed by
   the seated key (§4). `Account::lock` empties the seat; the reader key
   signs queries meanwhile.
5. **Moving to ML-DSA-65** (`backend/upgrade.rs`, `Account::move_key`).
   Every device joins with its ed25519 key (`KeyKind::Ed25519`). Once its
   account resolves, a device still seated classical opens its
   `KeyKind::MlDsa65` key (a 32-byte seed its store keeps under an alias of
   its own) and `move_key` reads the account's keys for its `Step`: `Add`
   joins the new key on the classical key's consent and the classical key
   removes itself, `Remove` finishes a move cut short, `Done` has nothing to
   do. A network whose identity does not take scheme tag 5 refuses the new
   key's frame; the device stays classical and tries again on its next run.
   The seat then holds the new key. Which key a start seats is read from
   identity alone (`upgrade::account_key`): the store's ML-DSA-65 key when
   it holds one (read with the classical key, never made there) and identity
   answers an account for it, else the classical key. A moved seat reads
   `upgrade::Step` from the account's keys against this device's classical
   key, taken from the open or else the key store and only read, never made
   there; on `Remove` that key removes itself (`upgrade::finish`), so a move
   cut short ends on the next run. Push registrations carry the key's scheme
   (`push::KeyScheme`) and sign with the kept key they registered. The account's
   recovery words keep their ed25519 key until they are typed once more:
   `classical_words_held` sets `AccountState::recovery_to_move`, the account
   menu (the phone's Account tab) offers "Move your recovery key", which
   opens `Screen::Recover` from the desk, and its submit runs
   `move_recovery_key`: the words' ML-DSA-65 key joins on the device's
   consent and their ed25519 key removes itself.

Files: `crates/host/src/session/node.rs`, `crates/host/src/session/account.rs` (the
flows; `crates/host/src/session/node_tests.rs`, `account_tests.rs` walk them, the
account's as one transition table); `shell/layers/launcher.rs`
and `shell/layers/launcher/` (screens), `shell/layers/overlays/approve.rs`;
`backend/session.rs`, `backend/device_key.rs`,
`crates/host/src/backend/passkey.rs`, `backend/auth_page.rs`, `backend/join.rs`,
`crates/host/src/backend/upgrade.rs`, `crates/host/src/backend/recovery.rs` (the work).

## 7. Accessibility and the AX test door

- **Helpers** (`crates/host/src/a11y.rs`): `Control::control(role, name)` (a role never
  without a name), `keyboard` (Tab stop, Enter/Space press, focus ring,
  pointer press does not steal focus), `focus_shown`, `Aria` (reach the
  accessibility setters of any interactive element), `text_field`,
  `disabled`, `modal`, and the class markers `AX_PRIVATE` (`private`: the
  door masks it) and `AX_WHOLE` (`whole`: the door does not truncate it).
- **Renderer mapping** (`crates/host/src/render/accessibility.rs`): `Accessible` is what
  one wire node is to assistive technology (role, name, description,
  placeholder, value, disabled, and a field's invalid, required and
  read-only);
  `accessible(node)` builds it per node kind and `announce` writes it onto
  the element through `a11y::aria`, the three field states through one
  `a11y::Patch`. `ViewTree::view_aria` is the one aria
  mapper for the nodes that carry the view's own `Interactivity`
  (Container, Image, Svg, UniformList, List, ResizeHandle): gpui's setters,
  one `a11y::Patch` for the aria gpui has none for, `on_click`, which is
  AccessKit's Click on the node too (gpui-pre runs an element's own click
  listeners for it, as a keyboard click on its bounds). A List the
  view roled or wired is a box in its place (gpui's list is not
  interactive). `ViewTree::presentation` and
  `with_presentation` (the `NativePresentation` copy across view
  instances) also live in this file for now; the struct itself is in
  `render.rs`.
- **The platform wrapper** (`crates/a11y-platform`): `A11yPlatform` wraps any gpui
  `Platform`. Each window it opens keeps the `A11yCallbacks` gpui gives it and the
  tree gpui's updates build, hands the callbacks on to the wrapped window and each update
  on while the wrapped window's adapter is active (cloned only then), and answers
  `activate`, `tree` and `act` (`A11yPlatform::window(handle)`), the way an OS adapter
  reaches gpui. It also says whether gpui wants a frame (`WindowA11y::wants_frame`: its
  frame waker, cleared as a draw begins) and tells `WindowA11y::next_frame` once a drawn
  frame is presented or the window stops presenting. The door reaches it (`ax::Door::reach`:
  desktop builds wrap their platform through `ax::wrap`, Android through
  gpui-pre-mobile's `wrap_platform`). Tests read no accessibility tree: they read what the window drew through
  the inspector (`ax/natives.rs` for the shell's own controls, `render/inspect.rs` for a view's
  nodes), which records each control's role, name, value, bounds and whether it holds the keys.
- **The door** (`crates/host/src/ax.rs`, `crates/host/src/ax/{http,tree,actions}.rs`). In every
  build but a browser's, and so is the `ax` client. Open while Debug mode is on (Settings › About,
  per profile, off by default; `ax::follow`), and only then: the desktop on a port the OS picks,
  the phone on 7777. `ax::open` binds 127.0.0.1 only, starts the `ax-door` thread, then writes
  `{port, token}` to `$XDG_RUNTIME_DIR/ducktape/ax-door.json` (else the
  cache dir) mode 0600; Debug mode turned off, or the app quitting, closes the listener and
  removes the file (and a stale one goes when its port will not bind); the `ax-door` thread parses HTTP and forwards each
  `Request` over a channel to `ax::serve` on the window thread. Endpoints: `GET /tree`
  (`?compact`, `?bounds`, `?window`, `?view`), `GET /actions`, `POST /act`,
  `POST /key`, `GET /keys`, `POST /drag`, `POST /wait` (checked again on any change the wrapper
  sees, `WindowA11y::next_change_anywhere`: a presented frame, a window opening or closing, a
  hidden window's frame demand, until the caller's deadline). Every read lets the app's queued work run, waits
  for the seats' ticks to land (`ax::Door::settle`) and for the frame each window wants
  (`WindowA11y::next_frame`); it draws only a window that isn't presenting
  (`WindowA11y::presents`: the inner window's visibility), which owes no frame, and
  reads the same AccessKit tree GPUI hands the OS (`ax::tree::snapshot`
  over the window's `WindowA11y::tree`); every act goes through GPUI's own a11y action queue (`WindowA11y::act`),
  key or mouse dispatch (`ax::actions`). Ids are `<window>:<element id>`;
  windows are `console` (the console) and `console<key>` (any other:
  `console2`, … as they open), each name kept for the window's life
  (`Windows::served`, by `WindowKey`), read on every request; a view's
  nodes sit under the `view/<program>` mark `Seat::ax_mark`
  wraps around each view (`render::VIEW_MARK`), a `render::host_id`, so a
  view's own `view/<other>` id is never taken for one. Answers carry
  `X-Ax-Revision`, which moves when a tree changed. `ducktape-app ax …`
  (`ax::cli`) is the command-line client.
- **How qa drives it.** The qa repo's rig seeds Debug mode in the profile's
  `prefs.json` (`"debug": true`), launches the app, reads the door file, and walks scenarios through
  these endpoints; element ids such as `rail/<program>` and `pane/<n>/…` are
  its contract. In-repo, `shell/panes_tests.rs`, `shell/screens_tests.rs`
  read `ax::snapshot` directly.
- **Caveat.** Activating the door switches the a11y tree on through the
  same flag an assistive technology sets, so the door proves the tree's
  shape, not that anything reached the OS. The tree stays on after Debug
  mode closes the door, until the app restarts. The plan is in
  [docs/ax.md](docs/ax.md).

## 8. Performance facts

- **Fuel.** `arm` (`runner/wasmtime.rs`) starts the fuel count full
  before every entry into a view: `init`, `tick`, `snapshot`, `restore`,
  and instantiate. The count measures a call and stops none: a view's call
  runs until it returns. There is no wall-clock or epoch budget either. A
  view that never returns holds the thread its calls run on: on the
  desktop and Android its own, so its pane keeps its last frame while
  every other view and the app go on.
  `program.describe` keeps its own fuel budget (`describe::host::FUEL`).
  `RUST_LOG=ducktape::perf=debug` logs fuel used per tick, and
  `DUCKTAPE_PERF=1` keeps the counters `GET /perf` reads (docs/perf/README.md).
- **Memory settings** (`backend/prefs.rs`): three byte counts under
  `memory` in `prefs.json`. `view_bytes` is what one view's linear memory
  and tables may grow to (`ViewLimits`, `runner/wasmtime.rs`; the meter's
  maximum on JSC and the page). Unless set it is the device's most
  (`backend::device_view_bytes`, read once a run): a whole wasm32 memory,
  4 GiB, or less where the shell's `OsServices::memory_limit` says the device
  holds less: the OS's limit on the process where it sets one (iOS:
  `phys_footprint` plus `limit_bytes_remaining` from one `TASK_VM_INFO`
  read), else physical memory (Android: `/proc/meminfo`'s `MemTotal`;
  desktop: `_SC_PHYS_PAGES`). Settings sets it (desktop:
  Appearance › View memory; phone: Settings › Memory), and `Slice<Prefs>::set_view_bytes`
  applies it to every view seated after; one seated before keeps its bound.
  The other two are read once per run (`backend::memory_bounds`).
  `picture_bytes` (64 MiB) bounds a seat's picture store
  (`runtime/pictures.rs`), the app's one cache of decoded pictures
  (`render/pictures/rasters.rs` `Rasters`, shared by every view and window:
  each raster keyed by its blobs, or by its view's program and hash, and by
  its raster fit and atlas limit. Two explicit dimensions ask for the box's
  device resolution, even beyond the window when only part is in view.
  A raster never needs more than its source; an SVG is rasterised within
  the picture budget. Moving the image changes none of those keys. Decoding
  happens off the UI thread; past the bound the cache
  evicts the least recently drawn raster no tree draws, whose atlas tiles
  leave every window, and refuses one with no room beside what the trees
  draw until room frees), each entry charged its bytes and its own size, and
  what one picture decode may allocate (`render/picture_resources.rs`). `svg_raster_bytes` (256 MiB) is a
  per-window SVG raster budget (`render/svg_limits.rs`: the host
  rasterises a view's SVG itself (resvg) in the colour it paints in, each
  raster charged its frame and atlas tile plus its entry, evicting the
  least recently drawn rasters no frame shows, whose atlas tiles leave
  with them through `drop_image`). Loads
  run on at most `loaders()` threads, the parallelism the OS reports. The wire bounds a
  frame's nesting (`view_wire::MAX_DEPTH`, 64) and an element id's
  (`view_wire::MAX_ELEMENT_ID_DEPTH`, 64).
- **Memory by owner** (`crates/host/src/memory.rs`). `memory::read` lists
  what each owner holds: each seat's linear memory (grown, and resident
  by `mincore`) and picture bytes, each notifier's linear memory (the
  notifiers of every network the app holds), the compiled code the
  runner maps, each seat's decoded rasters, each window's SVG rasters and
  the bundled faces, beside the OS's own figures, which the shell reads
  (`OsServices::memory`; the desktop's `src/os/memory.rs`: macOS's
  `phys_footprint`, its graphics ledger and its VM regions by tag,
  Linux's resident pages and `/proc/self/smaps` by mapping). gpui counts
  no atlas bytes, so GPU memory shows as the OS's regions. Compiled
  code and the bundled faces are file-backed clean pages (`clean`):
  their resident figure counts the page cache and is not part of macOS's
  footprint, so a reader never sums them with the rest. The door
  serves it at `GET /inspect/memory[?regions=1]`; the region walk runs
  only when asked. Debug mode's Memory window shows the same rows
  (`layers::MemoryPane`, from the account menu while `Prefs::debug` is
  on, switched in Settings › About): drawn uncached, it reads on each
  frame the window draws and asks for no frame of its own, and it walks
  the regions as it opens and on Read regions again.
- **Window-thread work.** Instantiation, a view's wasm calls (`init`, `tick`, `snapshot`,
  `restore`) and each frame's decode run on the view's own thread
  (`WasmtimeRunner::with_view_threads`; in place under `WasmtimeRunner::new`).
  The frame's sanitize (`shape`), `merge` and `ViewTree::replace` run on the
  window thread inside `Seat::turn`, while holding the seat mutex, between
  draws and never inside one; GPUI layout and paint follow in the next
  frame, lock released. A swap's snapshot, restore and first frame are
  begun from the window thread too (`seat::swap_in`); the loader thread
  takes the mutex only to park the prepared code and to install a load. The entities' `Task`s (`spawn_on_runtime`) are polled
  and dropped on the window thread inside the kernel's runtime (HTTP bodies decode there). A call draws only the
  layers observing the entities it moved, and nothing beats for the whole
  app: a head that leaves the height where it was moves nothing drawn.
  `Roster::rail()`,
  which locks every seat, runs once per roster or seat change
  (`session::Rail`), never at a draw: the bar, the pane strips, the
  empty panes, Spotlight and Settings read the `Rail`'s rows.
- **Off-thread.** View loads, roster reads, node I/O, describe, banners and
  key opening are off the window thread (§2).
- **Measured.** A `view_load` info line per network load
  (`seat::LoadTiming`) and the fuel debug line, both on `ducktape::perf`.
  With `DUCKTAPE_PERF=1`, `crates/host/src/perf.rs` also times and counts the shell,
  each window and each view's load, tick and render stages, served at
  `GET /perf` and logged as a `perf_summary` line every 10 minutes and at
  quit ([docs/perf/README.md](docs/perf/README.md)).

## 9. Glossary

House words, and where one word means several things.

- **blind host** — the app: it hosts views without knowing the programs.
- **node** — the `noded` process the app talks to over `/v1`
  (`crates/noded-client`). Not a `wire::Node`, which is one element of a
  view's tree. `kernel/node.rs`'s `Node` is the client + network pair a
  view's request goes to.
- **network / chain** — `network` is the bare label signed into frames;
  the **chain id** is `<network>#<salt>` from the genesis
  (`ducklink::ChainId`), used for links, the view store and the notify log.
- **contract** — `noded_client::wire::NODE_CONTRACT`, the contract this build was made
  against; it gates nothing. A node on any contract is read: the messages every client
  reads (`/v1/status`, the frame it signs, the receipt) keep their layout, and a new shape
  is a new route (an older node answers 404) or a capability the node advertises (core
  AGENTS.md). Also "the
  kernel contract" (§4).
- **roster** — the node's program list as the programs role answers it
  (`backend::views::programs`, kept in a `Roster`: the app's one is
  `Network::roster`, one per network, and a test builds its own). "Registry"
  is a network's `seat::Registry`, its seat map. **bare** — a roster entry whose
  blob is the view itself.
- **program** — in code, a program's name as the roster lists it,
  interned to `&'static str` (`runtime::intern`) and used as the view's
  key.
- **view** — a program's UI: the wasm in its blob's `ducktape.view`
  section. A **view instance** is one running copy of it
  (`runtime::View`); "view-owned" means the wasm decides it.
- **seat** — four meanings. (1) `seat::Mounted`: the per-`(program,
  instance)` slot a view is loaded into, in `runtime/seat.rs`.
  (2) the **seated key**: the signing key in `backend/session.rs`'s
  `KeySeats`, one per network's chain (`seat_key`, `seated_signer`; `AccountState::seating` while it
  opens). (3) "unseated": a pane that left the desk for its own window
  (`shell/windows.rs`). (4) the element id `seat` of the pane area
  (`shell/layers/root.rs`). Also `runtime::Seat` (`seat/entity.rs`): the
  entity one pane's view lives in, made and dropped by `Seats`, stepping
  its view from its wakes (`turn`).
- **slot** — `seat::Slot`, what a seat holds (Loading … Ready … Failed).
  Also the **pane layer** in `render/`: the pane box a view's tree, its
  tooltips and its deferred draws are clipped to (`deferred::Layer`). Its
  deferred draws, by priority up to `VIEW_CEILING`, and its tooltip are drawn
  by the pane's portal (`deferred::Portaled`, the clip's last child); a named
  dialog drawn in place draws its own deferred draws in a portal of its own,
  its layer's last child, so they sit under its node and inside its focus trap.
  The sidebar's chrome slot draws its layer over the whole window instead
  (`ViewTree::set_over_window`, `deferred::over_window`), at `CHROME_LAYER`,
  over every window and under the host's band, so its popups fit the window
  and lie over the panes beside it.
- **generation** — the seat's load counter; a finished load installs only
  if it is still current, and `Seat.generation` names the
  view instance it drew. Unrelated: the `generation` the identity program
  answers for a key (`passkey::generation`, `Reply::Generation`), which an
  `AddKey` names.
- **tick / redraw / turn** — `View::tick` is one wasm call; `View::redraw`
  is one host step (deliver, maybe tick, route requests); a **turn**
  (`Seat::turn`) is the seat's step, run on a wake and never by a draw.
- **frame** — three meanings. (1) `wire::Frame`: what a tick returns.
  (2) the signed node **frame** (`noded::Frame`, `landing::Landing`,
  `signed_query`). (3) a GPUI frame.
- **snapshot** — three meanings. (1) the wasm `snapshot`/`restore` export
  pair a swap uses. (2) `ax::snapshot`: a read of a window's AccessKit
  tree. (3) `tray`'s rendered-menu snapshot.
- **presentation / NativePresentation** — host-side native state copied
  into a fresh `ViewTree` across view instances.
- **authored path / AuthoredPath** — the wire ids of a node and its
  identified ancestors, root first: the key for all retained native state.
  **native_id** — the GPUI `ElementId` lowered
  from a wire id.
- **handler / message (wire)** — u32 ids the view attaches to callbacks;
  the host echoes them in `wire::Event`. Fresh per view instance.
- **activation** — the view's transient user activation, as the web has
  it: when the host last received a real press or key aimed at its tree
  (`ViewTree::activate`; tooltips forward it to their source tree), carried
  to `view.activation` by the seat's turn, fresh for `ACTIVATION_EXPIRY`
  (5 s) and taken by the first gated call (`View::take_activation`):
  `link.open`, `link.window`, `link.pane` and the clipboard are refused `needs_gesture`
  without it.
- **widget command** — a `host.widget` request acting on a native control
  (focus, next/previous, scroll, cursor, a field's edit); its **target** is
  a whole authored path, as the view SDK names it from the frame it
  lowered (`ViewTree::input_command`, `crates/host/src/render/commands.rs`).
- **method / capability / operation** — a request kind is
  `<capability>.<operation>`; `Capability` is the typed part before the dot
  that a manifest must declare; `wire::methods` holds every request and
  reply type. **door** means only the AX test door.
- **kernel** — the host-side router in `runtime/kernel.rs`, not an OS
  kernel and not the node. **Replies** — its per-view answer queue.
  **in flight / admit / settled** — a running request's slot
  (`Replies::admit`), counted so the host knows the view is still owed a
  frame. **backlog / park** — a subscription waiting after an item until a
  redraw takes the queue. **refusal** — a `wire::Error{code, message}` reply
  with a snake_case code.
- **intent** — what a view asked the app itself to do: `Intent::Badge`,
  `NetworkMark`, `Title`, `OpenLink`, `Notified`, `Seated`; routed by `Seats::route`
  (`crates/host/src/session/seats.rs`) to `Rail`, `Known`, `Windows`, `Notifications` and
  the desks.
- **props / session** — the session facts every view gets on
  `host.session` (`wire::methods::Session`, built by `runtime::props`).
- **route** — two meanings. (1) the path part of a `duck://<view>/<route>`
  link, held for one seat by `runtime::route_to` until that seat's view
  first subscribes to `host.route` (`take_route`). (2) a closure-local name for a cloned
  authored path in `render/`.
- **link** — a `duck://` URL (`Roster::parse_link`, `Link`), or, in
  sign-in, "link from another device" (`join_from_device`). Unrelated.
- **standin / stage words** — the native placeholder drawn where a view is
  not (`seat/standin.rs`, `stage_words`). **Screen** (`crates/host/src/session/screen.rs`)
  is which screen the console shows; `layers::PaneLayer` (`shell/layers/panes.rs`)
  draws the pane area. Unrelated.
- **override** — `DUCKTAPE_VIEWS_DIR`: a developer's `<program>_view.wasm`
  files replace the network's views, unverified, logged.
- **console** — a network's main OS window (`WindowKind::Console`):
  the launcher first, then the desk. `Windows::console` is the one in
  front, showing `home`; every other network's open console is parked. Also the AX door's window names
  `console`, `console2`, ….
- **launcher** — every screen before the desk (Connect, key, phrase,
  recover, account), in the console at launcher size, while `Screen` is
  not `Desk`.
- **layout** — `Prefs`' `Layout`: Menu bar (the chrome across the top),
  Sidebar (down the left) or Headless (no console once on the desk; every
  program in its own window, the launcher on a global shortcut, the tray
  for the rest; macOS and Linux).
- **desk** — the area beside the chrome (under the menu bar, or right of
  the sidebar) where panes float
  (`ui/layout.rs`); also `Screen::Desk` and the `desk` key context.
- **pane / window** — `layout::Pane` is one floating frame on the desk
  holding a view, the program finder or Help. User copy, GPUI actions and
  `layout.rs` comments call it a **window**. **window** therefore means
  two things: an OS window (`WindowRoot`, `WindowKey`, `WindowKind`) and
  a pane.
- **instance** — a pane's unique u64 (`Pane.instance`), the key for
  `Seats`; its seat keeps it (`Seat.instance`), the seat's key in the
  runtime registry and the one a link's route waits under.
- **split / cycle / fill / measure** — pane geometry operations in
  `ui/layout.rs`. `split` adds a pane.
- **rail / RailRow** — the program list the menu bar shows as tabs and the
  sidebar as rows, each program's windows under it (the desk's, then its
  pop-outs'): the views no group holds by their manifest's `order`, then
  each group by name. A view whose manifest names a group
  (`RailRow::group`, view-wire's `manifest::group`) is listed in the
  sidebar under that group's row (`rail-group/<group>`), closed until a
  click opens it, the groups opened kept in prefs.json (`open_groups`); a
  closed group still lists its views with a window open. The group
  `Settings` (`RailRow::in_settings`; the programs role's view is put in
  it) is no row, tab or tile: the account menu lists those views, Account
  settings first, and each opens as a pane on the console's desk as a
  program's tab does (`Windows::open_view`). A phone's Home
  shows the group as one tile opening a page of its views (`Page::Group`,
  `crates/phone/src/shell/group.rs`), the menu bar draws the group as one tab where its first view's tab stood (`rail-group/<group>`), whose menu (`Popover::Group`) lists its views and opens the one picked as its tab would, and Search names a grouped view's
  group beside it
  (`Roster::rail`, read into `session::Rail` once per change the roster's
  channel reports). The name is from an older side rail and survives in
  AX ids (`rail/<program>`, `rail/<program>/<instance>`, `rail-search`) that
  qa depends on.
- **overlay / popover / scrim** — the one thing open over the desk
  (`Overlay`: Spotlight, Approve, Settings, Network, a bar menu); a
  **popover** hangs under a bar button (in the sidebar, over a footer
  button); a **scrim** dims the desk and makes
  the overlay modal.
- **Command** — the command line: the empty pane's program-finder field
  and its `Mode` (Program | Chat), in `shell/layers/empty_pane.rs`.
- **entity / Slice / Observed** — the shell's state is gpui entities
  (`crates/host/src/session/`, `shell/entities/`), each written by its own methods. `Slice<T>`
  (`crates/host/src/session/slice.rs`) is a shared value whose one write compares first:
  setting an equal value notifies nobody. `Observed<T>` is how a layer
  holds an entity: making one subscribes, so a view cannot read what it
  does not observe. `Entities` bundles the app-wide ones; `Windows` holds
  each window's own (`WindowEntities`).
- **layer** — one of the sibling views a window's root (`WindowRoot`,
  `shell/layers/root.rs`, thin and uncached) lays out: `LauncherLayer`,
  `Chrome`, `PaneLayer` with a `PaneView` per pane, `OverlayLayer`,
  `StatusDot`, `ToastView`. Each counts its renders (`renders.<layer>`,
  docs/perf/shell.md) and draws only for what it observes; the cached ones skip
  their render when nothing they read moved.
- **ink / Ink** — the design palette per appearance and the widget kit the
  shell screens are built from (`shell/ink.rs`); `ink.ink` is the text
  colour. **board / canvas** — the external design mockups the screens were
  ported from; not GPUI's `canvas()`.
- **figure / spin** — a **figure** is an ASCII-art 3D drawing
  (`shell/figure.rs`); **spin** is the widget that tumbles and drags it
  (`shell/spin.rs`). In `runtime/kernel.rs` "spin" means busy per-frame
  work on the window thread.
- **keyring** — two meanings. (1) `noded_client::keyring::Keyring`
  (bound by `backend/key_dir.rs`):
  the *directory name* under `<ducktape home>/remotes/` holding this
  network's keys (`<network>` or `<network>+<founded>`). (2) the `keyring`
  crate: the OS credential store `backend/device_key.rs` uses.
- **device key / seated key / reader key / legacy key** — this device's
  per-network key in the OS store (ed25519, then ML-DSA-65 once moved); the one seated for its network in `SIGNERS`;
  the throwaway key that signs queries while locked; a password-locked
  keystore file from before keys moved into the OS.
- **passkey / touch / ceremony / auth page / relay slot** — an account
  key held by an authenticator; one WebAuthn step; the browser page that
  runs it (`AUTH_PAGE`); the auth host's one-shot mailbox `/r/<id>`, which
  two devices joining by code pass messages through.
- **notice / banner / centre / tag / permission / in front** —
  what a view or a notifier posts (`notify.post`); the OS banner the host
  may raise; the per-chain log (`notify::Center`); a view-chosen fold key;
  the person's Allow/Silent/Block choice; the focused program on the active network.
  On desktop, “While Ducktape is in front” defaults to Show. Hide suppresses
  banners for that program on that network. Show leaves the other banner rules in place.
  A pushed conversation message has a link but not its thread. The centre
  holds it out of read-place matching until the device's own notice names
  the part. The same program, tag and message link identify one row in
  either order. Filing it keeps an explicit open and applies the part's
  current read position before updating conversation and item counts.
  `host.read_parts` subscribes to the requested timelines and threads in order.
  `host.start_read_display` records the starting boundary for new-content marks
  once, independently of read positions. Neither acknowledges a notice. The
  sidebar asks `slot.oldest_unread` for one outstanding original link on a
  particular item. This reads the centre's index without opening the row.
- **notifier** — a program's headless half, in its view's own module
  (`notify_init`/`notify_tick` and a `ducktape.notify.manifest` section), or
  in code packed before that a module of its own (`ducktape.notify` in its
  code blob): what becomes a notice is decided there, by the program. The
  app runs one per listed program on each network it holds, off the window
  thread, as a `View` with no tree seated by the shell's runner by the
  entries `runtime/notifier.rs` names (`Entries::Notifier` in a view's
  module, `Entries::View` for a module of its own); a roster read
  starts, keeps or replaces it, a connect or leaving the network stops it,
  and a program the person blocked runs none.
- **opens on device / store turn** — a notice marked `opens_on_device` is
  one whose text only this device can read (a sealed post): a carried one
  goes to its program's notifier (`notify.opening`), which words it here
  (`notify.opened`) before the host raises it (`runtime/notify/opening.rs`),
  and is raised as carried when no notifier answers. `store.turn` is one
  instance's exclusive turn on a store key across every instance and
  process of the program on the device (an OS file lock beside the store
  file), which keeps one owner of the device's MLS state.
- **key.mls / key.mls_turn** — the host holds this device's MLS member of a
  program's groups (mls-keys' `Kept`, `runtime/keys.rs`) in that program's
  own store file and secrets, under `seal/device`, `mls/key` and
  `mls/state`, so a member chat-view kept opens as it is. `key.mls` serves
  one call for the program's own view alone (a view it frames asks it through
  `host.frame_ask` instead); a call that changes the member is
  refused unless the asking view holds `key.mls_turn`, which reloads the
  member under the same `store.turn` lock and saves it once as the
  subscription ends.
- **door file / rig / walk / reveal / mask / settle / compact / offer /
  delta / nearest** — AX-door words: the `{port, token}` file; the QA
  harness launching the app; one QA scenario run; the private-mode read of
  a masked node; `•••` over `AX_PRIVATE` text; waiting after an act for the
  seats to land and the frame it caused; nodes with a name, value, state or action; one
  (id, action, label) triple from `/actions`; what an act changed; near
  ids returned with a 404.
- **field words** — **generation** (the view's text, as adopted by the
  engine), **revision** (the host's count of the engine's changes),
  **claim** (a key the view hears instead of the engine), **Replace**
  (the view's ask for an edit, carried over the edits since the revision
  it read).
- **pictures / hash-only frame** — the seat's image and SVG bytes
  (`runtime/pictures.rs`): bytes cross once, later frames name them by
  hash; `adopt` moves them out of the tree into the store, each held once
  (`Arc`) and shared with every tree the seat draws (`render::PictureBytes`).
  Past the device's `memory.picture_bytes` setting, each picture charged
  its bytes and its entry, the store
  keeps what the current tree names and evicts the rest, and the view is
  sent `Event::Resync` so it sends what it draws again.

## 10. Where to start

- **Add a kernel method.** The request and reply types live upstream in
  `view_wire::methods` (the programs repo); bump the pin in `Cargo.toml`.
  Then: a new operation under an existing capability gets an arm in
  `kernel::answer` (or in `clipboard`/`notify`/`store::answer` if it
  belongs there); a node-backed one gets a handler in `kernel/node.rs` and
  is spawned with `spawn_asked` (or `spawn_consented` for an op the
  person confirms first), answering through `Replies`; a subscription writes through `Items`. Add
  the method to the module doc in `kernel.rs` and a case in
  `kernel/tests/node_methods.rs`, which stands up a fake node on a local
  socket.
- **Add a native screen or overlay.** A screen: a `Screen` variant
  (`crates/host/src/session/screen.rs`), its state and the methods that move it on
  `Account` or `Session` (`crates/host/src/session/`), a row in the transition table
  (`entities/account_tests.rs`), the drawing as a `LauncherLayer` method in `shell/layers/launcher/` built
  from `ink` pieces, routed from its render (`shell/layers/launcher.rs`).
  An overlay: an `Overlay` variant (`shell/entities/overlays.rs`), opened
  and closed by `Overlays` methods from the control that opens it, drawn
  as an `OverlayLayer` method (`shell/layers/overlays/`, routed from its
  render). Give every control a role and name through
  `a11y` and an element id the door can address; add a walk to
  `shell/screens_tests.rs` or `panes_tests.rs`.
- **Change what a seat hears or what one of its calls does.** The
  view-wire's scenarios (`view_wire::scenario`, programs
  `crates/sdk/view-wire/scenarios/`) are the contract both halves replay:
  `shell/entities/windows_tests/scenarios.rs` replays every scenario up to
  this host's level on the shell, each seat's calls through
  `runtime::answer_for_test` (the seat's own `View::answer`) and the slot's
  feeds read off `kernel::slot`. A behaviour change adds a scenario at a new
  level in programs, then bumps the pin here.
- **Debug a view that will not load.** Read `app.log` (path from
  `backend::app_log_path`; state dir): every load logs one
  `view_source` line per outcome with stable fields, plus a `view_load`
  timing line once a fetch began, and the standin's title names the
  `Failure`. A drawn view that newer code has not replaced says why in a
  bar over it (`seat::Notice`): its swap waiting (`view_source` state
  `Waiting`), or the newer code failed. Check in order: is the program in
  the roster (`NotListed`); does the node hold the blob (`Unreachable`);
  does the section exist (`Slot::Empty`); do the bytes hash
  (`HashMismatch`); does the manifest parse (`Refused`); did `init` or a
  tick trap or send a frame the host refuses (`Trapped` — a panic message,
  or the node, `node at [1, 1]: …` or `Field `search` at [0, 2]: …`, is in
  the sentence; `Wire` when the view was built against another wire, and
  then the sentence names both). To bypass the
  node, point `DUCKTAPE_VIEWS_DIR` at a directory of `<program>_view.wasm`.
  `RUST_LOG=ducktape::perf=debug` shows per-tick fuel.
- **Run against a node.** Start a node from forge's `core`
  (at the rev README names), then `cargo run -p ducktape-app`;
  `--node <url>` opens that node's network. Keys go to the OS store;
  `DUCKTAPE_DEVICE_KEY_STORE=file` and XDG variables point a scratch run
  elsewhere (`backend/app_dirs.rs`).
- **Run the AX door.** Turn on Debug mode (Settings › About) in any build, then
  `ducktape-app ax tree` (or `actions`, `act <id> <action>`, `key`, `keys`,
  `drag`, `wait`, `perf`); the client reads the door file for port and
  token.
- **Inspect a running app.** On the same door, `ducktape-app ax inspect
  tree [--in W[:V]]`, `find [--id --role --label --text --in]`,
  `press <id> [click|aux_click|submit|dismiss]`, `type <id> <text>`,
  `wait … --deadline-ms MS [--gone]`, `scroll <id> (--by X,Y | --to start|end
  --deadline-ms MS)` and `screenshot [--window W]` read
  each view's own tree as the host holds it (`ax/inspect.rs`,
  `render/inspect.rs`), never the accessibility tree. Ids are
  `<window>:<view>/<authored path>` for a view's node and `<window>:<element
  id>` for the shell's own controls and fields (`ax/natives.rs`). Wherever
  an id is asked for (`find --id`, `press`, `type`, `scroll`), the whole id
  or its last segment (after the last `/` or `:`) names a node; one that
  names more than one answers 409 naming each. An id two nodes share is
  read as neither, and asking for it answers 409 naming both. A press sends a view node's own handler event, with no pointer and
  no position; a native control is pressed by a pointer at the middle of
  what the window shows of it, and one something covers answers 409.
  `type` sets a native field's text as assistive technology's SetValue does.
  `scroll <id> --by X,Y` sends one wheel through the window's own input
  dispatch at the middle of what the window shows of the node (409 when
  covered or not shown); `--to start|end --deadline-ms MS` wheels until a
  wheel moves nothing on screen, rows a view sends on request included.
  `press` and `type` first wheel a clipped node into view (409 when a
  wheel brings it no closer). Both kinds of node record where they were
  drawn while the door serves (`ax/shown.rs`). A `wait` that times out
  answers 408 with the tree it last read. `listeners --x X --y Y
  [--window W]` (`GET /inspect/listeners`) answers who handles a pointer
  event there: every drawn view node and shell control hit at the point
  (gpui's own hit test, so a covered one drops out), innermost first, each
  with the pointer listeners the host registered for it and their handler
  routes, plus the selection scope or claim the pointer router finds there.
  gpui keeps its frame's listeners private, so kit widgets' own listeners
  are not listed, and the answer's `scope` says so; nodes with listeners
  and no id of their own have no draw record and are named in `unplaced`.
  `screenshot` is gpui's `Window::render_to_image`, which gpui builds only
  with `test-support`; any other build answers 501 and the OS's own
  screenshot stands in.
  `memory [--regions]` (`GET /inspect/memory[?regions=1]`) answers the
  app's memory by owner beside the OS's own figures (§8).
- **Frame PNGs.** `dev/screens/png.sh FRAME OUT [WxH] [light|dark]` draws a
  whole frame a view test exported through the headless wgpu renderer
  (`render/tests/snap.rs`), with no node, no model and no display. Linux
  only; see `dev/screens/README.md`.
