# Architecture

The app's boundary contracts: what crosses each seam between its parts and
the rules a change keeps there. Everything inside a component is read from
its code, where each module opens with a header saying what it owns;
[README.md](README.md), Layout, says where each crate and module lives. A
change that moves what a sentence here names fixes the sentence in the same
change (AGENTS.md, Docs move with the code).

What accessibility holds, and how it is judged, is [docs/ax.md](docs/ax.md) and performance tracking
is [docs/perf/](docs/perf/README.md).

## The app is a blind host

The app reaches a node, reads the programs its network runs (the roster),
takes each program's view (a wasm module in its code blob), seats it and
draws what it sends. Every screen inside the app's chrome is a view a
program shipped. The app ships one view alone, the default Spotlight, since
⌘K opens with no node as well (What lays Spotlight out); with no node there
is no other.

The host reads and draws SVGs from views and attachments in
`crates/host/src/render/svg_check.rs`. Both a picture in its own colours and
an icon in the text colour get pixels only after the whole draw succeeds.
Where panics unwind, one in the reader or renderer loses only that picture.
On the phone and the web a panic aborts, so the renderer itself must handle
filters that extend past their layer. The host and GPUI use the same renderer.

## Between a view and the app: three channels

Three things cross between a view and the app, and only these three. Their
types live upstream in `view_wire` (programs `crates/sdk/view-wire`), pinned
in `Cargo.toml` at the sdk line, and a live shape only grows.

- **The wire.** A view sends `wire::Frame`s: an element tree of
  `wire::Node`s or patches to the tree the host holds, a style table the
  nodes name by id, requests and cancels. The host sanitizes the tree and
  the table (a frame naming a style no entry stands for is refused) and
  draws them with native GPUI controls. Of patches it judges and asks what
  they moved, never the rest of the tree
  ([docs/perf/view-draw.md](docs/perf/view-draw.md)).
  Events go back as `wire::Event`
  values carrying the view's own handler ids. A view answers a key or a press
  in a later frame, and that answer may move the focus. So a key it takes,
  one it claims or consumes, and a press on what hears a click, by a key, a
  pointer, a finger or a reader, keep what is typed after them until the
  answer has landed (`ViewTree::keep_keys_waiting`,
  `crates/host/src/runtime/seat/keys_wait.rs`). A phone's keyboard stays up
  and types on in the field it was typing in until then too: the answer to a
  finger's press may give that field its keys back, and letters go on coming
  after a key (`Window::still_types`, `vendor/gpui/README.ducktape.md`). An
  answer that has a place measured before it gives a field the keys, as a list
  does that opens over its control, goes on until the view has answered the
  measure (`render::MeasuredFirst`). A key it only hears keeps nothing.
  Opening a pane keeps them too: what is typed before its view drew what it
  opens with waits for that, only where its code is at hand, as another
  pane's that runs the program is (`Seat::keep_keys_for_its_start`). Its
  first tick only asks where it was opened, and one that draws nothing, as
  of a view that first reads the words kept for the reader's language, waits
  for the next (`View::is_opening`). It waits no longer than this device
  answers (`View::goes_on_soon`): the keys go where the focus is once the
  view asks the network alone, and at any press of the mouse.
  What one touch of the keyboard writes reaches the view in one
  tick, however many edits the system makes of it: iOS takes a Hangul
  syllable out and puts a fuller one in, and a view told of each would draw
  an empty field between them (`Seat::turn_once_written`,
  `crates/host/src/runtime/seat/entity.rs`).
- **The kernel contract** (`crates/host/src/runtime/kernel.rs`). The fixed
  set of methods every view may call, each `<capability>.<operation>`, the
  kinds listed in `wire::methods::ALL` with their request and reply types.
  A view reaches only the capabilities its manifest declares. The app
  answers host methods itself and relays node methods to the node of the
  view's network. A refusal is one of the codes in
  `wire::methods::refusal`, named by its const on both sides. The node is
  asked once and its answer, or a transport refusal, is the answer; the
  view decides whether to ask again.
- **The session.** The facts every view gets on its `host.session`
  subscription (`wire::methods::Session`: connected, chain id, signer,
  account, endpoint). A session that names a key and no account does not say
  whether the key holds none or no node has answered yet, so the host keeps
  that beside it (`runtime::Props`, built by `runtime::props` from
  `AccountState::account`). Whose a view's things on this device are, its
  `store.*` and the state a pane leaves, is read there alone
  (`roster::reader`): the device's with no key seated, the account's, or the
  key's own where a node said it holds none. The account such a key comes to
  hold carries its `store.*` set in, and what its panes left stays with the
  key. Until a node has said, a `store.*` ask waits.

A view built at another wire level runs all the same: each side reads what
the other appended, and the host sends a view only the events its level
reads. Only a view of a later level that stops is said to be made for a newer
app: one of an earlier level is read whole, so its fault is its own. The wire's scenarios (`view_wire::scenario`, programs
`crates/sdk/view-wire/scenarios/`) are the contract both halves replay;
`src/shell/entities/windows_tests/scenarios.rs` replays every scenario up to
this host's level. A change of behaviour adds a scenario at a new level in
programs and then moves the pin here.

## What the app does not know

- **No program by name.** Panes, tabs and labels come from the roster and
  each view's manifest. What a program's manifest last said is its face
  (`crates/host/src/runtime/faces.rs`), the network's one record of its name,
  icon, tint and places: every load of its code says it there, everything that
  draws a program reads it there, and this device keeps it. A seat says only
  how far its code has come. The host knows a system program only by its role
  (identity, programs, validators, profile), at the id the node's
  `/v1/status` binds to that role, so a renamed role program is followed
  with no app release. A program renamed while the app runs keeps its seat:
  every key into the seats goes through `runtime::current_id`, which maps
  the programs role's renames to the id it runs under now, and what its view
  kept under the former id, its secrets included (`secrets::carry`), moves
  to the new one on first use. A network may also put a program's code up
  under a name of its own, which no rename says. The code states the id it was
  written as (`program::requires`), which is what its view, other views and a
  link made elsewhere call it by, and `crates/host/src/runtime/names.rs` says
  which program an id names: a view's own first, then the one of that name,
  now or before a rename, then the one whose code states it. The kernel relay
  leads each request there once, before anyone is asked to approve it; links
  and the types a view takes are read by it; and `Session::runs_as` tells a
  view the ids that differ, for what it writes where the app reads nothing.
  Any code may state any id, so what a person has of a program follows a
  rename alone. The app links no program, only the crates of
  the roles it asks, which hold what every program in a role is asked
  (programs `docs/roles.md`), so a network may put a different program there;
  `tools/dep-gate.sh` refuses a program's own crate anywhere outside tests. A
  program that this repository's code does name, by its role or its id, stands
  in `tools/known-programs.txt` with the file and what for, and one program's
  own contract, which no other in its role answers, stands there by itself.
  `tools/programs-gate.py` refuses any other it can read in the text, and its
  preamble says which it can't. What takes knowing a feature's program is done
  by a program of that network, the one in its `sidebar` role (below).
- **No payload.** `program.query` and `op.submit` carry `Call{target, body}`:
  the app signs and forwards `body` and returns the program's bytes as they
  are. `op.bulk` carries several such steps, signs them as one `$bulk` frame
  and returns each step's bytes; `op.submit_each` carries several acts that go
  under one yes, each in a frame of its own. `program.describe` makes an op readable by running the program's own
  describe module, sandboxed, and, for an op it carries for another program, that program's.
  What an op takes away is its program's to say as well (its warning module): the app words no op
  of a program, and asks the person where that module says to. Something a program keeps, which an op
  names, is called on that card as its program calls it, asked by the `link_previews` every program
  answers and read by the interface its code carries.
- **No program state.** The app's entities hold the node, the key, the
  account, which screen shows and where panes sit. What a person does inside
  a program lives in that program's view.
- **No private key in a view.** Writes are signed in
  `crates/host/src/backend/session.rs` with the key seated for the view's
  network; a view never sees a key or a password.

## The other seams

- **Shell and host core.** The host core (`crates/host`) is shared by the
  desktop shell (`src/`) and the phone shell. `crates/host/src/contract.rs`
  is the one interface a shell implements and the one it is handed back:
  `OsServices` and `Inbound` from shell to core, `Host` and `Boot` back.
  `tools/dep-gate.sh` keeps the core free of every shell, OS and key crate.
- **Shell and sidebar view.** The program in the network's `sidebar` role draws
  the sidebar on the desktop and the main screen on the phone. Both shells tell
  it windows, the rail with each program's face, openings and unread items through
  `crates/host/src/session/slot_feed.rs`. On the phone its manifest's `places`
  are the dock's first cells: a pressed cell is a `host.route`, and the lit cell
  is the place the view names in `host.showing`. With no such view, or one that
  names no places, the phone shows its own Home. Whichever of the two is the
  dock's first root carries the network drawer. The view hears the phone's Back
  before the phone does. On a network known to name no such program
  (`has_no_sidebar`) the desktop lists the programs itself, in a bar across the
  window's top, which also stands in for the sidebar in a window too narrow for
  it (`src/shell/layouts.rs`, `drawn`); nobody chooses the bar. Until a node
  answers, the role is read off the program list this device kept
  (`Rail::slotted`), so the app opens on that view with no node in reach, on the
  phone at the place it was left at (`Kept::main`).
  That program's notifier, which runs on every connected network whichever is in
  front, does there what the app cannot without knowing the network's programs:
  it files its notices, finds what the person looks for, says whom they can ask,
  and sends their questions (`runtime/kernel/slot/errands.rs`). The app draws each and offers only what that
  notifier answers. What a new window opens beside the app's help is that view's to
  say, in its manifest (`Rail::starting`). A new account is greeted with that help only once
  the view has read what it shows (`Windows::welcome`): until then, and only while nothing else
  is open or opening there, the view may open a page of its own network with no press, which the
  kernel lets nobody else do (`slot::greets`), and the person begins there and not at the help.
  The view also says in its manifest which program lists the notices
  this device holds (`Rail::notices`): the app seats that program's view under the
  bell and in the phone's Notifications tab, or the copy it carries
  (`assets/notices`) where none is named or the network lists none of that name.
  The whole contract is in programs `crates/sdk/view-wire/README.md`, "The program
  in the `sidebar` role".
  That view also carries what the person chose about the app itself, its language,
  its colours and its shortcuts, between their devices (`slot.choices`,
  `slot.choices_taken`).
  The app owns those choices (`crates/host/src/backend/choices.rs`): it counts
  each, and takes one of another device only where that one is later, so every
  network the person opens carries the same ones. Everything else in
  `prefs.json` stays with the device, and so do these where no sidebar is drawn.
- **Shell and the programs' own rows.** The shells name no page of a program. A
  view says in its manifest which rows it puts in the app's menus (`menus`: the
  account's, the network's page, the node's, this computer's) and what it adds
  to the app's help (`help`), and `crates/host/src/runtime/menus.rs` gathers
  them for both shells (`Rail::placed`), read from the faces this device keeps,
  so they stand before a view has run and with no node in reach. A page added to
  a view is in the menu with that view's next code. The app's own rows and
  sentences are of the device and the shell: signing in, keys, Lock, the
  networks and nodes it knows, windows and shortcuts. A view built before those
  lines still stands in Settings by its name and its places, and on the
  network's page by the validators' places, or by its name where nothing else
  opens it; this computer's rows are then the places of the halo role's view.
- **The view over every screen.** One view of a network may stay in front of
  every screen of it: the one the view in the `sidebar` role names in its
  manifest (`over_all`), where the network lists it and the view was built at the
  wire level that has the place (`OVER_ALL_LEVEL`) or later. An older one knows
  of no such place and would draw its page over the whole window, and a network
  takes its programs up one by one, so it may name a view before that view's new
  code is there. The app seats it once in each console and once on the phone,
  over the whole of what the screens have, and knows no more of it: what it
  draws, where it stands and when it shows is the view's. Both shells read whose
  view that is off one rule (`Rail::over_all`). The desktop draws it over the
  panes and under the app's own menus and dialogs
  (`src/shell/layers/over_all.rs`), and nowhere without screens shared by many:
  the Headless layout, the launcher and a window of one program. The phone draws
  it under its sheets, and leaves it out while the screen beneath has a sheet or a
  dialog of its view's up (`ViewTree::is_covered`), which a person can't tell from
  the phone's own, while they type there, where the keyboard leaves room for one
  of the two, and while the page that asks how the device checks its person has its
  answers at its foot (`Root::checks_have_a_foot`). A press beside what
  the view draws is of the screen beneath. It may move the keys only while they
  are in it, or where the person's last press was in it (`KeysHome`): what is
  dragged takes no keys itself. As it lets go of them they go back to what had
  them on the desktop, and on the phone to the screen beneath and no field of it,
  which would bring the keyboard up. A link to a place of its program opens in
  it, and the screen stays; a pane that shows that place already comes forward in
  its stead, and the program with no place named, or asked for in a pane or a
  window, opens as any other. A view that stopped is not drawn, and its links
  open in a pane, as they do on the phone where a sheet leaves it out.
  The key for asking an agent calls that view while it follows `host.over_all`, which
  is how the app knows that the view answers one, and opens Spotlight's Ask otherwise
  (`Windows::asks`). It does either only while a network the app holds takes questions
  (`Nets::asked`).
  On a web page and on the iPhone, a page of the web that a view shows lies over all
  the app draws, and so over this.
- **The page of an empty tab.** What stands in an empty tab is a page of the view in the network's `sidebar`
  role, which names it by a route of its own (`spots` in its manifest). `Rail::empty_tab` says which page that
  is, and `DeskSeats` seats the view once more in each empty tab and sends the route there once. That seat is
  answered as the sidebar is, as no window's sidebar (`slot::Seated::Tab`), and is not kept current while its tab is
  out of sight. The pane itself stays `Content::Empty`: what the page says of its title or its place never lands
  on it, so the tab is called New tab, stands in no list, and a program opened in the panel takes it. A link the
  page opens with no place named opens in its tab (`Windows::slot_window`), and where what it names stands in
  another pane already, that one comes forward and the empty tab closes (`close_the_empty_tab_of`). What the page
  shows and how it fits its pane are the view's. The app draws a list of the programs there (`EmptyPane`) only on a network
  whose sidebar names no page, and nothing until it knows which of the two it is.
- **Coloured code.** The app carries the grammars that colour code on every network
  and on none (`crates/host/src/code.rs`). The program in the network's `languages`
  role adds languages of the network's own, and more names for those the app
  carries, in custom sections of its code
  (`crates/host/src/runtime/kernel/languages.rs`; `grammars/README.md`, "A network's
  own languages"). A module the network wrote runs as a view does, seated and
  metered; one the app carries runs unbounded.
- **Finishing a visit.** Only the view knows when the person is done, and only
  the host knows what they opened. `host.navigate` `Done` takes a press or key
  like `Back`, and no target. On the desktop a pane made for `LinkPlace::Window`
  carries that link (`Pane::window_link`) across moves. Another press on the
  link can find the same window. `Done` dismisses that pane alone, even after
  it came back to the desk. A pane opened by hand stays, and one that floats
  goes back as a tab behind what is read (`Lands::Behind`), where
  `host.unfloat` brings it in front. The browser owns its own tabs. On the
  phone only the current visit reached by `Arrival::Followed` goes back on
  `Done`.
- **Back.** Each desktop window and the phone's stack keep one history
  (`crates/host/src/history.rs`), and no view keeps a trail of its own. A visit
  is a seat and the place its view named there (`host.navigate`). A seat handed
  a route, a link's or the one it was left at, stands in a visit that waits for
  the place its view names next, so one press is one visit whatever seat it
  opens; one brought in front by hand stands where it stood, and a pane moved to
  another window brings the place it stood at along. A visit also keeps where
  its scrollers stood as it was left (`crates/host/src/runtime/seat/visits.rs`),
  and Back stands them there again as their content arrives, until the person or
  the view scrolls them (`crates/host/src/render/stood.rs`). Where the view
  itself steps back to a visit (a `Replace` naming its place), those it draws
  anew stand there and one that stayed on screen stays as it is. What Back or
  such a step leaves lies ahead, and Forward returns to it the same way, down to
  where its scrollers stood, until the person goes somewhere new. Desktop
  windows have Forward, on the keys and on a mouse's side buttons
  (`src/shell/keys.rs`); the phone has none but a browser's.
  `host.before` tells each view whether a visit is before the one it stands in.
  With one, Back is the window's and returns there. With none there is nowhere
  to return to, and the view leaves its pages one by one down to its root.
  On the phone each screen stands in the history once, where the person last came
  to it, as a window does in the list of Alt+Tab (`History::has_each_screen_once`).
  A link into the page shown moves within it and leaves the way back as it was,
  also where the view finds only later that it is that page. A page opened again
  that stands beneath goes from there and comes on top, so Back leads to where it was opened
  now, and never to the same screen twice. A screen is a page of a program,
  whichever of its seats shows it (`History::shows`), and the shell's own pages
  keep the same rule (`Root::push_page`). That page is the name a view gives
  under a finger, without what a link marked on it (the views' SDK, `Stands::visit`).
  A step out to the page that holds the one shown, a thread's room or a room's
  list, closes the one shown, and which page holds which is the view's to say
  (`Replace`). On a desk the order of the visits stays, each where it was made.
  On the phone the screen a link was followed on is before the place it led to
  (`Arrival::Followed`), so a room opened on Desk goes back to Desk, and a
  program's row pressed on a network's page back to that page, which stays
  beneath the stack (`Root::beneath`). A program opened by its icon, by a link
  that names no place in it, as an icon's is, or by a link from outside the app
  has nothing before it, until a link in it led on to another page of its program
  and the person came back: that page may be one the view would leave this one by,
  so Back is the window's then and leads to the view's root.
  On the phone what a view has open over itself shuts first, as its root then
  hears Back (`on_back`). On a desk, Back and Forward go through the visits of
  the pane that has the keys and no other's, as in a browser's tab, so they never
  turn to another tab or take the keys to the pane beside it (`History::stand_in`).
  A pane a link opened has nothing before it. A frame the view holds as part of
  its own screen (`body`) is asked before the view is, so a sheet open in a
  room's messages shuts and the room stays. A frame under a sheet or a dialog of the
  view's is not asked, one inside it is (`Seat::back_goes_to`).
- **A browser's Back.** A tab has a Back and a Forward of its own, a button, a
  key or a swipe, and they leave the app where they find no screen in it. They
  walk the same history, never one of the page's: the tab's list mirrors how
  many screens the app has each way and holds nothing else
  (`contract::TabHistory`; the page's half is `crates/web-shell/src/tab_history.rs`,
  whose README section says how). The desk (`src/shell/entities/tab_steps.rs`)
  and the phone (`Root::steps`) tell it the count as it changes, hear each step
  the person takes there as `Signal::Walked`, and answer it with the count then.
  A step is a screen, so one press of Back shuts what covers the screen, or
  presses the Back button of the launcher's step, or returns to the visit
  before. It takes a menu or the list of networks with it, which are no screens.
  On the phone the tabs and the main view's places are roots, and one step leads
  from any of them to the first (`Stack::back`).
  On a desk it goes on into the other panes once nothing is before the person
  in theirs, where ← stops, since past the last visit it leaves the app
  (`History::back_in_window`). A tab loaded again takes its visits up with its
  desk or its stack, in the same record; no other app keeps them, and a tab
  newly opened has none. Where a browser draws the way itself, as Safari does
  under a finger, the phone does not slide the screen a second time.
- **Opening.** A view hears where it was opened once it has asked for its routes,
  a tick after its first tree, which is of its home. A seat that has drawn nothing
  of that view yet, also where it takes another view's place, draws none of it
  until the view has gone where it was sent, and says it loads only once that is a
  wait (`Seat::on_its_way`). Nor does it tell the shell the
  title and the place the view says of its home, so no row of the sidebar comes for
  a place nobody opened (`Seat::says_where_it_is`). A frame sent to another place, a
  program the phone opens at one from another screen, and a tab of the desk that a
  link brings up from behind another draw nothing of the last one meanwhile
  (`Seat::goes_elsewhere`). A frame is drawn again once its view heard
  where to go. A view keeps the page it leaves up until it has read the next, so the
  phone waits longer, or the screen would slide in with the page left and the next
  one slide over it: until the view names the place (`host.navigate`), or has ended its
  frame and waits for nothing it asked on the way, since a place that is gone and an
  act are never named. It hears where to go before the phone draws it, and a view out
  of sight goes there and names it without drawing it, so what it says there counts
  only once it is drawn (`crates/host/src/runtime/seat/way.rs`).
  The program's name stands where a view named nothing, in a pane's strip and in the
  phone's own title row. Over a view on its way to a place it is unseen until the
  load is a wait, or until that view stands whole and named nothing, so what is
  named at once is read by its own name alone (`Pane::name_is_out`,
  `Seat::names_while_it_loads`). Over the words that say why no view is there
  nothing else can name the place, so it stands with them (`Layout::stopped`).
- **A link to an open item brings its tab forward.** On the desk a view can navigate its own
  pane (`Here`). From elsewhere, or when the view asks for a pane in front (`Beside`), the desk
  first looks for a pane of that program showing the item on that network. A link naming the
  item itself finds it directly. Otherwise `Windows::ask_item_of` asks the program's view for
  the item of the route (`host.items`), preferring a free view. The route still goes to the
  chosen pane: two links to one item can lead to different places in it.
  A new item from search, a sidebar row, a link or a notice opens in the panel with the keys.
  Pressing in a panel gives it the keys; pressing in search, the sidebar or a view over the desk
  leaves that choice alone. `pane_drag::raise` listens above the panes but below what covers
  them, so a press inside a field counts and one on a floating window does not. `Layout::open`
  fills a focused empty tab, whatever page stands in it, takes a free root of the program in that panel or opens a tab there.
  A root in another panel or a pop-out stays put. `Beside` opens a new tab next to the asker.
  The pane holds the item until its view reports what it shows. If no view has started or the
  view does not follow `host.items`, the route itself stands for the item. Once the view reports
  a different route, that route takes its place. Only the view can say two routes name the same
  item. A live call stays in its own view. A press with the secondary key held
  keeps the reader in front and opens to the right instead. A page the app itself leads to, such
  as a menu's row, is no link to an item: it takes the program's pane (`Windows::seat_page`).
- **Sidebar rows open even while a view is busy.** A row opens by route ahead of a busy
  view's answer. Each new press first opens any link still waiting for an answer, so no press
  is lost. These early visits open a pane of their own rather than borrowing a root, so the
  pane can give way if the answer names an item already open (`Windows::opened_ahead`). A pane that has arrived, is visible beside the one with
  the keys, or has been sent on stays. Only the window in front can bring another forward.
- **What somebody opened comes before what nobody did.** Views are also loaded ahead of their
  opening (`Limits::preload`), and on a phone they share one page and a few cores. So while a pane
  is looked at that has its code and has not come yet (`Seat::has_come`), nothing loads for no pane
  (`Awaited`, `crates/host/src/runtime/seat/awaited.rs`). That goes on as the pane comes, goes
  out of sight or closes. A pane that still waits for a node to send its code holds nothing back,
  and notifiers wait for no pane to come, since notices must not.
  On the desktop, after a cache miss, the one native compiler takes code needed
  by an open pane, a finder, a device request or an op's description ahead
  of speculative work.
  The host passes that priority to `ViewRunner::prepare`; a mount promotes
  the pending compile for that code, even if the original callers have left.
  An unrelated speculative compile running in the child gives up the slot
  after the child exits and takes its turn again afterward. This is only a
  compiler queue: waiting for bytes, a key, or a pane to draw does not by
  itself reserve the compiler or keep a notifier from using prepared code.
  The separate rule above for when ordinary notifiers read bytes still holds.
- **One scale of text sizes.** The app sets its own words on the scale every
  view is set on, the `design` crate's (`type_scale`): four sizes under a
  pointer, five under a finger, each on its own line height. A screen names what
  its words are, a `Step`: the desktop as `ink::{LARGE, TITLE, BODY,
  SECONDARY}`, the phone as `look::BODY` and its neighbours, what both draw by
  `letters::under_this_hand`. `Lettered::set_in` (`crates/host/src/letters.rs`)
  applies the step to a gpui element, as does `in_a_bar` in `crates/web`,
  which has no host dependency. Direct size setters are refused by each list
  a crate is linted against (`clippy.toml`, `crates/phone/clippy.toml`,
  `ops/web/clippy.toml`); letters that draw something other than words say why
  in an `expect`.
  The browser pages take size and line together from `type_scale::browser_css()`
  in the CSS `font` property. For emphasis within a step use weight or colour.
- **What stood there stays.** On the desk nothing slides in, so what a press takes
  the place of, a pane or the bare desk, is kept over the new pane until that one
  stands whole, and goes at once (`src/shell/layers/panes/kept.rs`). Whether it does
  is the seat's to say (`Seat::has_come`): its view drew and marks no part as still
  read (`aria-busy`), or, where it marks none at all, waits for nothing it has to
  read since it was opened or sent; and so did each view framed in it as a part of
  the screen and in sight. Or no view comes, and it says why. Past `LOADING_DELAY`
  that is a wait, and what stood goes: the pane's own strip is seen, over what the
  pane has or the sign that it loads. The strip turns with the screen in one step,
  sooner or then. A press that comes before that keeps the same screen up and goes
  on with the wait of the one before it, so however fast presses follow each other,
  the desk is never longer than one wait behind them. A pointer and a reader meet
  the new strip from the press on, so a tab just opened closes at once.
  What is kept is the last frame's drawing: no press, key or reader meets it, and
  the view of a pane that closed goes to the next pane of its program all the same
  (`Seat::gives_its_view_back`). Where nothing stood, as in a place just split off
  or a window of its own, there is nothing to keep. Nor is there where the desk
  stood for programs not listed yet: that is a sign of a load, whose end brought
  the pane. A pane that went to another window is drawn there alone.
- **One wait.** What stands for a thing on its way is unseen for a moment, since
  one that comes sooner needs no sign. A screen's is seen whole from then on, since
  what stood there goes with that frame; a part's fades in. Of a screen whose code is
  on its way it says so in words, in the first row over the shapes of what comes:
  how much of its code is downloaded, then that it opens. The step and the
  title bar name the screen only once its manifest has given it a name, on this
  visit or an earlier one. Until then the title says Screen, not the program id.
  A frame that fills its box shows the step too; one as tall as its contents
  shows one bar (`Standin`, `crates/host/src/runtime/seat/standin.rs`). A screen has several in
  turn: its view's load, what the view reads, a view framed in it as a part that
  loads or is sent on (`Parent::has_it_wait_too`). A person waits for them once, so
  they share one `Wait` (`crates/host/src/motion.rs`) from the press until the
  screen stands whole (`Seat::wait_until_it_has_come`), and once one of them was
  seen the next is seen from its first drawing. The name in its tab goes on with the
  same wait, and so does a screen pressed before the last one was seen
  (`Kept::draws`). A view says which parts of its tree are such
  signs (`aria-busy`), and no view knows what stood before it. What a view covers
  its signs with while they are unseen says the same of itself, so it goes on with
  the same wait. In the very frame that ends the wait the one is gone and the other
  is seen: a way that only waits (`moving::only_waits`) has no frame of its own after
  its delay. What is read later, in a screen that stands, is a wait of its own.
- **One press, one movement.** What brings a screen moves it, and nothing else
  does. A view's own page change slides where the view was on the screen already.
  Where the shell brings the whole view in, the page it comes to stands in its
  place as the stand-in goes, and so does a page that comes as the sheet it was
  pressed in goes down (`crates/host/src/render/page_motion.rs`; the phone's own
  pages, `Root::moved`). A sheet that comes as another goes takes its place under
  the same scrim (`crates/host/src/render/sheet.rs`). Between two pages that a name
  flies across, the one left is gone before the one entered comes, so no words
  stand over others (`motion::fades_while_a_name_flies`). A name flies only to the
  page shown: where a view keeps the page it covers in its frame, out of sight, the
  names on that one go nowhere and the page shown slides (`Flight::between`).
- **Host and view runner.** `crates/view-runner` is the contract between the
  host and whatever runs a view's code (wasmtime, JavaScriptCore, the page's
  WebAssembly); its README holds the rules every runner keeps.
- **Device and networks.** A device tells networks apart by genesis, never by
  name: a name is what a person calls a network, and two may share it. Each
  network has one record in prefs.json
  (`crates/host/src/backend/networks.rs`) that holds its nodes and everything
  this device keeps for it, so a new fact about a network is a field there and
  goes when the network is forgotten. Records are found by chain id, which is
  the name and four bytes of the genesis, so a network with a known one's id is
  refused where it is met (`keyring_of`, the same file). A network's keys live
  in the one directory marked with its genesis
  (`crates/noded-client/src/keyring.rs`) and stay when it is forgotten, since
  they may be the only way into the account. A passkey's handle names the whole
  genesis (`crates/host/src/backend/passkey.rs`), as no one can rewrite it
  later.
  A network may answer its own accounts alone (valset's `QueryPolicy::Closed`).
  A key on none is then answered by identity and by the node only what joining
  takes, so everything the app does before it has an account (naming a new one,
  adding this device to one, signing in with a passkey) asks that and nothing
  else. An account is made there by invite alone, and the step that would ask
  for its name says so in place of it (`Account::uninvited`,
  `crates/host/src/session/account.rs`). If the invite ends while the name is
  being typed, the same step offers to open a new one. On submission identity's
  client looks up the account first and checks the policy only for a new account
  without an invite, so a lost answer can still lead to the account it made.
  The network may make an account before
  any answer reaches the device, and an invite is used up by it, so the call
  that makes one belongs to no step: no way off the step drops it, and its
  answer is noted for that network whatever is in hand by then
  (`Account::make_account`, the same file). The app tells its views of an account
  once a block has carried the op that made it or put this device's key on it:
  identity's client (`crates/noded-client/src/identity.rs`) asks the confirmed
  layer alone. Before that block only the node's forecast shows the account,
  under a number the block may not give, and what a view asks is answered as if
  there were none. What a network takes from a key on no account is asked with
  whether it is on one (`Account::resolve`), so that step comes up knowing it.
  While this device reads its own key the views ask the node nothing, so that it
  is settled first who reads (`Session::hands_over`,
  `crates/host/src/session/node.rs`). Where that read may ask the person, as a
  Mac's Touch ID does (`OsServices::keys_may_ask`), the app reaches a node before
  its key opens, and anywhere it does before it has an account, so there what it
  asks is refused at first. Said to a reader that only stands in
  for a key yet to open, that is no word of this device, and a view hears of it
  as of any other thing that waits for that key (`NetworkSeat::stood_in`,
  `Error::StandIn`): what it last heard stands, and so does a message it holds
  for the network. A read that cannot say who asks, since the way to the node
  ended while it proved the block it signs over, is not asked at all
  (`Client::pass`, `crates/noded-client/src/lib.rs`), or the node would refuse
  this device as a stranger. No read asks again for itself: every
  client of a network tells whose key its node refused (`NetworkSeat::client`,
  `crates/host/src/backend/session.rs`), whatever was asked over it, and the
  session alone has everything asked again. It keeps who has read since the
  last time, the account each key held as it began to, and whom of them the
  node refused, and once another key or account reads it hands its runtime the
  node again, as at a first connect (`hears_as_its_reader`,
  `crates/host/src/session/node.rs`). A refusal does not say when its read was
  asked, so it counts as one from when its key began to read: one that comes
  after the app learned the key's account has everything asked again as well.
  What is followed from then on joins no follow asked before
  (`Network::another_reads`, `crates/host/src/runtime/roster.rs`), since a node
  refuses a follow for who asked it, whenever it comes to it, and that ends it
  for all who joined. A key that comes onto an account by words, a code or a
  passkey lands on the desk with the account's name (`Account::joined`,
  `Account::passkey_done`), so nothing refused to it as a stranger stands there
  meanwhile.
- **Host and node.** `crates/noded-client` speaks the node's `/v1` wire.
  Every message is core's `node-wire` crate, which the node links too, and none
  is written here. However many programs are followed, a node costs this
  process one session (`crates/noded-client/src/session.rs`, over
  `node_wire::follows`): every follow, every lane listened on and every reader
  of the heads is on it, whoever finds none waits for the one opening of it,
  and at a quiet block it hears one head. Where this device also has a link of
  its own to the node (`crates/reach`), the node is asked over that from when the
  link stands and the node has answered over it (`takes_over`,
  `crates/noded-client/src/net/native.rs`), since what stands before a node's
  address can hang and still take connections. Once the link falls, whichever
  answers first is asked, as before it stood; a link that another takes the
  place of has fallen too, however briefly none stood, and the node is asked
  again over the new one. The session goes along each time:
  another opens there first, the heads go on without a break, and each follow and
  lane is asked again (`goes_on`, in the session's file). What can be asked twice
  goes along too: a read still unanswered and a socket still opening are asked
  again where the node is reached then (`Net::read`, `Net::socket`), so nobody
  waits on an address that hangs beside a link that stands. What may have been
  done already ends where it began: a frame sent, an upload, a call on a lane. So
  does the follow that waits for one write (`Client::changes`), which would miss
  it between the two. A page has no link and
  asks the address alone. A connection nothing answers on says
  nothing, so that the way to the node is gone is learned in two ways. A call that was sending
  learns it, and tells it for the whole process (`Client::way_lost`), so every
  client of that node asks over new connections and what it followed is opened
  again. And a socket ends by itself once this computer loses the address it
  left from (`ending_with_its_address`, `crates/rt/src/net.rs`): Apple's kernel
  ends it, and Linux's says which address went to whoever listens. A page's
  sockets are the browser's to end. A page sends an upload as one `Blob`
  gathered first (`post_stream`, `crates/noded-client/src/net/web.rs`), never as
  a stream: browsers take a stream over https alone, and WebKit 27 says that it
  takes one and then fails the request, so nothing asked beforehand can tell.
  The connections this process's requests go over
  are its own to that node too (`Session`, in the same file), kept
  however long they rest, so a press after a pause opens none. Over HTTP/2,
  spoken wherever a node offers it, requests made at one moment share one, and
  it is pinged as a live connection is (`live_wire::KEEP_ALIVE`), since what
  stands before a node (Cloudflare, after 400 seconds) ends one it hears
  nothing on; one whose ping is not answered is given up. No ping goes out
  while a computer sleeps or the OS holds an app still, so whatever stood may
  have ended unheard by the time either is over, and what ends then differs.
  A computer that wakes (`Nets::woke`, `src/shell/entities/nets.rs`) ends all
  of it, and it opens anew: those connections, what is followed and the live
  session (`Session::computer_woke`, `crates/host/src/session/node.rs`). A
  phone's app that goes behind and comes back (`Session::lifecycle`, in the
  same file) lets go of those connections alone (`Client::connects_anew`) and
  hears the heads anew. What its views follow stays as it stands, since the app
  is often gone for a moment and a follow that ends has its view read again.
  Both ask each halo link to a node whether it still carries, and let go of
  those to other computers, what was heard on them going on through the node
  (`links_may_have_ended`, `crates/reach/src/lib.rs`). The session whose
  connection fails lets go of those connections too, as it does at once where
  the network under it is gone.
  Its `NODE_CONTRACT` names the contract this build was made against and gates
  nothing: the messages every client reads keep their layout, and a new shape
  is a new route or a capability the node advertises. So one release serves
  every network, and no release job asks a node before it publishes
  (`ops/signer/signer-tools-test.py`).
- **This computer and the network it leaves.** The app owns no part of how a
  computer leaves. The network takes it out by one op of the program that
  keeps its list of computers, sent by the computer's own keys, and each
  program clears what it kept of it; core takes the node off this computer
  (`node_home::removal`), as `ducktape leave` and `ducktape remove` do with
  no app. `src/backend/teardown.rs` calls both through core's own library, so
  a node is asked by its own key and at its own address whatever network the
  app is connected to. Where only the app's halo is here, it is asked at the
  halo's own door (`halos::Door`). A halo with no link to its network holds
  what it is asked there, so the halo's own word that it is away, or the end
  of its run, ends the asking, and the plan is shown without the network's
  answer. `crates/host/src/teardown.rs` is what the screen adds:
  the plan a person confirms, and the order of the few steps, which only
  `Walk::next` says. The links of a network of one close before its node
  goes, since that node alone can carry the news; a node beside others goes
  once the epoch that counts its votes closed, which core waits for; the
  app's own places (`What`: keys, the device key, the halo it runs) go last.
  A step refused or in doubt stops everything after it, and trying again
  reads the plan anew, so what did run is not sent twice. What did not read
  is said before the person confirms, never taken for an answer: a node
  folder that does not say its network may be this one's, so it goes only
  where the person ticks it, told what that may cost. What the node, the
  network or the OS said of a failure is the log's: `Why` is all of it a
  screen can tell, in the screen's own words. The order guards the others
  and never locks the person in: wherever a step waits, was refused or is in
  doubt, `Walk::insistable` says what going on without it leaves behind and
  `Walk::insist` goes on over just that. Past the links the node still goes
  only while it is the network's last; past anything else the network is
  asked nothing more, so in the end only this computer can keep a file. Once
  the network let the node go (`Told::LetGo`), its deletion is this
  computer's own, and nothing offers a way past while it runs. A folder is a
  node's only while something a node or a halo wrote is there, so one that
  keeps just its person's files starts no node and goes to no founding. A
  folder its person made, whose node the app only took over
  (`Workspace::stays`), stays; its node leaves and stops all the same.
  `walk_tests.rs` holds a walk at every step in every such state, and a new
  step joins it there.
- **What a computer says beside the chain.** A view hears what another node goes
  on saying on a halo lane with `lane.follow`
  (`crates/host/src/runtime/kernel/node/lane.rs`): the connected node opens the
  stream there and passes the bytes on over its session, reading none of them,
  and the app knows neither the lane nor what is said on it. The app has a link
  of its own to that computer sought meanwhile (`crates/reach/src/computers.rs`,
  which alone knows which links hold), and what is asked once it holds goes over
  it, past the node. The view asks one thing and is told nothing of the way. The
  two ends of such a link learn each other's address, so the app seeks a
  computer the network lists, and no other. Where the node is reached by its
  access info, the app shows that computer the seated account's word for this
  device, and a key seated anew ends the links of the one before. On a network
  opened by its link an account holds the key this device links by, so the app
  shows nothing, and another key to link by ends the links of the one before.
  The list, and the word where one is shown, are asked for one link alone: once
  it ended, or none opened, the next thing asked of that computer has the list
  read and the word given anew. What `lane.call` asks says nothing of who asks,
  which the node judges, so it goes by the node alone. A browser has no halo,
  and hears all of it through the node. A view follows the lanes of its own program, and another program's only
  where the manifest of the code the network lists for it shares them
  (`shared_lanes`): that is asked as the stream is, which waits for that code to
  be read, and not again while the stream stands. The app signs the ask as the
  seated account, in words good for that network, lane, node and ask alone
  (`program::lane_follow`), so whoever is handed them reads nothing else with
  them, and the lane's program judges who hears. A stream is no record: it opens
  again from its first byte, once the node answers where the way to it went, and
  at once where a link of this device's own ended, and what became of what was
  said is the chain's to tell.
- **When a write goes.** A network's outbox (`crates/host/src/runtime/kernel/node/outbox.rs`)
  signs a write on the newest head it heard and sends it as soon as it is held:
  it waits for no next head, and for no answer about the writes sent before it,
  which are asked about beside it. The writes no node took yet go one after
  another in the order they were held, and so do the questions about the others:
  each has its turn before any has a second, however many heads come meanwhile.
  A node took a write once it answered so. One whose answer was lost, or that an
  earlier run of the app left, is looked up and sent again in its place in that
  order. While no node answers at all the turn stays with the write that has it,
  so what waited for a network that was away lands in the order it was written. A
  write that gets no answer from a node that did answer a look-up of it is alone
  in that, and the next one goes.
- **Where a write waits.** What an outbox holds is on the device too
  (`outbox/shelf.rs`) until it ends, so what was asked while the network was
  away goes out once it is back, also from the app's next run after a quit or a
  crash. One run of the app has the turn to keep a network's writes there, for
  as long as it lives: another holds its own in memory until the turn is its. A
  frame is on the device before any node is sent it, so the next run looks it up
  and never signs a second in its place. Where the device refuses to keep it, it
  is not sent while an earlier state of that write is there; one the device has
  nothing of goes all the same, so a full one stops no other write. A write whose
  key is not open waits for that key. A view hears what waits for it whichever
  run it was asked in as `op.held` begins; one that was open as the turn came
  hears of a write taken over from another run only as it ends. A network the
  device leaves is sent nothing more, also once it is joined again
  (`runtime::forget_writes`), but for the farewells its views say as it leaves:
  they go out in that run or never.
- **How a write ends.** A write ends applied, refused or in doubt, and
  `crates/noded-client/src/landing.rs` decides which. It is signed again only
  when the node's answer covers every block that could have carried the frame
  before it (`/v1/tx/find`) and none does; when the node no longer keeps those
  blocks the write ends in doubt, with the frame's id, and is never sent again.
  A refusal is a 400 whose body decodes as a `Refusal`, and nothing else is:
  any other page or status is a lost connection, reached for again. A frame a
  node may hold is in doubt whenever it is let go of, whatever error let go of
  it. A guest's write is a frame of its home network, so that network's outbox
  holds it and follows it to whichever node the home moves to: first until a
  home block carries it, then until crosspond there records what became of its
  packet. It ends as the linked network's program ended it, and in doubt when
  the link closed first. A guest names its home by the chain its key is seated
  for and keeps no connection to it.
- **What only its person may sign.** Three layers, each of which asks the one
  below and knows nothing of the one above. The device checks who holds it and
  signs with a key that only that check opens, which is this app's part
  (`OsServices::person_keys`). The account says which of its keys sign only so,
  its guards, and identity keeps them, whatever each device checks by. A program
  refuses an op of its own that counts, a vote or an
  approval, unless a guard signed the frame, and asks identity for that and no
  device. So no program needs this app to work or to be safe, and the app
  decides nothing here: it asks identity for the account's guards, and the op's
  program whether the op counts, which its warning module says beside its words
  (`describe::Said::counts`). Such an op always has a card, and a yes to it has
  the person checked (`crates/host/src/runtime/kernel/node/asking.rs`): once for
  all that the card names where the device's own guard signs, once for each act
  where a passkey does, since a browser signs one thing at a time.

  What signs then is this device's own guard
  (`crates/host/src/backend/guard.rs`), a key that the shell's security chip
  gives up to its person alone, or a passkey of the account. By a face, by a
  finger, by the passcode or not at all is theirs to choose, on a page that is
  the app's own (`session::checks`), since all of it is the device's or the
  account's and no view can say it truer: each shell draws that page its own
  way, and the phone opens it once by itself. The chip holds each key to what it
  was made for: one that a face alone opens is another key than one the passcode
  opens too, so a change between the two names a new key and takes the old one
  off in one op. A change goes in one order (`guard::changing`): the person is
  checked, the keys change on the network, and only then is the choice kept, so
  one that was turned down leaves all as it was.

  A check stands for five minutes (`guard::STANDS`), so nobody who just opened
  the app is asked again for an op; no op that counts goes by on it unseen,
  since each still has its card. What changes who can sign, or how they are
  checked, asks each time (`guard::ANEW`), but for the first choice: the phone
  asks for it as it opens, which checked them just now. A check that fails is no
  dead end: a card says what is left (`consent::another_way`), the passcode, the
  face again, or another device of theirs, where the op goes as a request. What
  the chip can check is looked at again each time the person is back at the app
  (`guard::look_again`), since the system says nothing of a face enrolled
  meanwhile. The device's own is forgotten only where the chip shows that it
  ended, and nobody is checked but at a press of theirs: recovery words whose
  check was cut short wait for the next one. Where the device's own guard is
  gone, or is there and nothing the device has now opens it
  (`contract::CheckedKey::opens`), and no other device is at hand, recovery
  words that are a guard name a new one, as they add a device or on a page of
  the app's (`pages::APPROVE_HERE`). Words are no way to approve one thing. A check that
  ends without the person, by their Cancel on it or on the card after it too, is
  `no_check`, whose sentence a view shows (`guard::refused`): only their no on
  the card is `consent_refused`, of which it says nothing. The frame is signed
  while the person is there (`noded_client::landing::Landing::signed_by`) and
  held by the outbox like any other write. Signed again, it is by the everyday
  key, which the program refuses, so nothing that counts goes out unasked
  however long it waited. A device that checks nobody asks on another where one
  op was asked for (`op.submit`): it sends the op as a request to whoever fills
  the role `approvals`, from the place the view shows (`host.showing`) or, where
  it names none, from its program's first screen, and answers the view
  `asked_elsewhere`. An op that answers a request is asked nowhere again: it
  waits on each device of theirs already. Several (`op.bulk`, `op.submit_each`)
  and an op nobody could be asked for are refused `guard_elsewhere`, with the
  names of the keys that sign. What the app signs with nobody at hand, a
  farewell or an old key's move, is never signed by a guard.

## The entity graph

The app's own state is a set of gpui entities. Each owns one fact, is
written by its own methods and nothing else, and compares before it
notifies. Layers observe entities and draw; controls call their methods.
What crosses entities goes by observers and events or by one-way calls,
never back into the caller, because an entity read under its own update
panics: `Session` writes `Account`, `Account` writes `Screen`, and
`Account` never reads `Session`.

What is drawn reads and writes nothing. A `render`, an element's prepaint and
its paint change no entity's fact, and mark no view that was drawn already:
while a window draws, gpui tells no observer of a mark and asks for no frame,
so what changed there is shown by whatever happens to draw next. A test in
which that happens fails, and names the line that did it
(`vendor/gpui/README.ducktape.md`). A fact a drawing reads is an entity's, or a
global's that is observed, and is told where it changes; one kept beside them
(a `Cell`, a `static`) tells nobody. What only a drawing knows (a size it
measured, what is in sight) is an event, or a call deferred until the draw is
over. One frame may draw a view more than once, and a view out of sight goes
along with what moves it and is not drawn again. So such a call goes by where
the whole frame has what was drawn (`Window::drawn_bounds`, as `once_whole` in
`crates/host/src/render/layout.rs` does), never by where a drawing had it. What
a scroller's handle says of its place is that already. Every window is drawn
anew (`App::refresh_windows`) for a fact every drawing reads, as the look, the
language and the text size, and for no other: `clippy.toml` refuses it, and
each place excepted says which fact.

One app process holds every network this device knows. What every window
shares is `Common`; each network's entities are its `Net`; a window draws
from both (`Shared::of`). Both are built in
`crates/host/src/session/mod.rs`, and the desktop's window entities in
`src/shell/entities/mod.rs`; those headers name what each entity owns. An
arrow points from an entity to one it is built over: one it holds, calls or
hears.

```mermaid
flowchart LR
  subgraph Common
    Toast
    Prefs
    Known
    Wakes
    LocalNodes
    Endings
  end
  subgraph Net
    Session --> Chain
    Session --> Account
    Session --> Screen
    Account --> Screen
    Founding --> Session
    Founding --> Account
    Founding --> Screen
    Founding --> Teardown
    Teardown --> Session
    Teardown --> Account
    Teardown --> Chain
    Halo --> Session
    Halo --> Account
    Rail --> Session
    Notifications --> Session
    Offers --> Session
    Seats --> Session
    Seats --> Account
    Seats --> Rail
    Seats --> Notifications
    Seats --> Trails
  end
  Account --> Prefs
  Seats --> Prefs
  Account --> Known
  Session --> Known
  Halo --> Prefs
  Rail --> Wakes
  LocalNodes --> Prefs
  Founding --> LocalNodes
  Endings --> Teardown
  Halo --> Endings
  Toast --> Session
  Toast --> Account
  subgraph Desktop
    Nets --> Net
    Nets --> Common
    Nets --> Windows
    Windows --> Nets
    Windows --> Net
    Windows --> Common
    DeskSeats --> Windows
    DeskSeats --> Nets
    DeskSeats --> Seats
    SlotFeed --> Windows
    SlotFeed --> Nets
    SlotFeed --> Prefs
  end
```

On the desktop `Nets` is the one owner of every `Net`, one per chain, for
the app process's lifetime: it makes, connects and drops them. `Windows`
never does; it asks `Nets` for a `Net`, hears each one held, and keeps for
each OS window its `WindowEntities`: the `Net` it shows, its `Desk`, its
`Overlays` and the entities derived from them for drawing. A window's root
draws from those and rebuilds itself when they are made anew for another
`Net`. A view's seat is reached through `Seats`, which `DeskSeats` tells
which panes the desks hold.

Several networks are open at once, so nothing pressed in a window is ever
asked of the network in front. Each press carries its own network (`on`): a
view's link comes through that network's `Seats`, the chrome, the bell and
the tray hold the `Net` they draw. The one in front stands in
only where no window was pressed: the command line, a launch's links. The
key pressed for Spotlight carries its window the same way: `Windows` opens
it over that window, whatever the window shows, and closes it there on a
second press. A summon that names no window (the app's address, the tray)
opens it over the window in front, else over the front console, which it
raises. With no console open, and in the Headless layout, that summon opens
it in a window of its own. It is open over one window at a time, since what
is typed in it is one state. A row that lands on a console raises the one
open as it runs, and with none open the row opens it. The rows that arrange
a desk's windows are offered over the console alone, the one window with a
desk. Which network is in front, which ones show, and which one is being
tried for a window are `Windows`' (`src/shell/entities/consoles.rs`) and are
read there: `Nets` keeps no copy. A network is signed in when its `Screen`
says so, and a console keeps only the shape its own window was last given.

A console's window has one of three shapes, and `Form` (`consoles.rs`) alone
says which: the launcher until the network is signed in, then its desk, or,
in the Headless layout, the control center, the sidebar's column in a small
window. Crossing from one to another resizes the window in place
(`Windows::swap_console`). A window is drawn only as it is to stay: the resize
is asked for before the new shape's first frame, on a Mac the window keeps its
picture (`Window::hold_picture`) until it has the size, and the root tells its
`Desk` the room it has as the size comes (`tells_the_desk`, `layers/root.rs`),
so the frame that has the one has the other. A window whose pane goes to one
that still opens keeps its picture until that stands
(`Windows::keeps_its_picture`). A desk hears nothing while its window keeps its
picture, and whoever ends that has the window's size asked for anew
(`Window::bounds_changed`), which tells it. The control center holds no program: whatever lands
on its desk goes to a window of its own (`Windows::settle_console`), and so
does a dialog opened over it, while its menus rise from its foot. One serves
every network, since its tiles switch it
(`Windows::leave_one_control_center`), and closing it leaves the programs'
windows as they stand: the status item's Open Ducktape brings it back. Its
place is kept apart from the desk's (`Arrangement::control_center`), and it
grows and shrinks with the text size (`control_center_zoomed`, `windows.rs`).

A visit owns the link it was started for, and both end together.

A network asked for by name, from the switcher, Spotlight, a menu or a notice,
comes in front through one decision, `Windows::switch_console_to`: one with a
console of its own has that one brought forward, and any other takes over the
console in front or gets one of its own, whichever `notify::OpensIn` the press
carries. A notice's press carries one only from the button that names it; the
notice itself follows the person's setting (`Settings::other_network`), read as
they click. `Center::offers` gives a banner that button for the place the
setting is not, from the one fact the windows tell it, which network the console
shows (`Center::console`). In separate windows a notice opens a window of its own
whatever the setting, and an open control center follows it, so there is no
button, and the setting is not listed.

What a notice says it came from is decided once, beside the name every list gives
a network (`names_beside_notices`, `session/networks.rs`): that name, and nothing
while the device knows one network. The centre puts it on each banner
(`Notice::network`), and the push registrar keeps it for the pushes that come with
the app closed (`wake::calls`). A shell shows it on the line its OS has for that,
and after the title where there is none (`Notice::headline`); it is never part of a
title, which the device's list keeps as the program wrote it.

Whose network a link names is read by one function on the desktop and the
phone, `Rail::opening`, before anything about this network's programs: a
link of another chain is `Elsewhere` whatever is listed here. A reach ends
in one named outcome, `Connected`, `NotReached` or `Elsewhere` (which carries
what the node answered, so it is asked once). A session holds one network for as
long as it lives, so reaching one leaves none: `LeftNetwork` is said by
`Session::disconnect` alone, where one is in hand. A link opened while none is
waits until the next one reached lists its programs.

A notice (`Toast`, `crates/host/src/session/toast.rs`) is only words, and
nothing is decided on one. Whoever raises it says which kind it is: what
failed stands until there was time to read it or the reader dismisses it, a
node not reached at most until one is reached for again (`Reaching`), a thing
still failing at most until whoever said so says it is mended (`Toast::failing`,
`Toast::mended`), and what was done passes. The time to read it runs only while
somebody can: not with the app in the background, nor on a desktop with no
window in sight (`Toast::in_sight`, which `Windows` says). What stands
takes room of its own, since the host cannot see which of a view's parts a
person types in or presses, and any it covered could be one; what passes takes
no room and no press.

A network's views are open until the person closes them. When the console goes
to another network in the same window, `Windows` keeps the desk and the sidebar
of the one it left beneath the one shown (`Covered`): its views stay seated,
hidden, and go on hearing, and coming back shows the same ones. They end when
that window closes, when the network is left or forgotten, or when the layout
gives every view a window of its own. A window of its own goes with the network it
was opened out of (`Windows::left_in`). One that shows the app's own (Settings,
Help) needs no network and no key (`Layout::needs_programs`): it stays when the
network is left, and shows before this device's key has opened. While a console is
on its key step, the views' windows of its network say that it is locked, and
Unlock there brings that console forward (`RootSources::key_step`): the console
alone takes a password and tells a refusal. A phone holds one network, so changing
it there leaves the one before: its views close, its node is let go and its
programs stop (`Net::leave`).

What is open on a console fills the desk, or shares it. The desk is a tree
(`src/ui/layout/split.rs`): each branch divides its room side by side or one
over another, and each leaf is a place, holding every pane opened in it and
showing one. The panes of a place keep their order (`Place`), and a strip shows
them as tabs wherever there is more than one to turn to (`Layout::tabs`): what is
opened in front stands after the one shown, and closing that one shows the one
before it, or gives the place's room to its neighbours where it was the last. The
strip's menu closes all of its tabs at once (`Layout::close_tabs`), and gives a
pane a text size of its own (`Pane::text_size`, `src/shell/text_size.rs`), which
goes with it into a window of its own. A pane stays
in its place until a person moves it, so no pane stands over another or moves
about by itself, and a line between two is moved or pressed twice to make them
even. A view says how narrow it can
be used (its `MIN_WINDOW_WIDTH`), and its pane is never narrower (`Pane::least`):
the ones beside it make room, and a side is taken only where all of them still
have what they need. A desk too small for its places, or
one pane of it shown alone, shows the one with the keys, whose strip then has the
tabs of every place until it shows them all again. Where even
the whole desk is narrower than the view needs, the view keeps its width and is
scrolled sideways (`seat_element`).
Where more than one place shows, a line in the accent the person picked goes
round the one with the keys, on the lines it shares with the others, so nothing
moves as the keys go from one to another (`Layout::round_the_keys`).

Whatever the network names is carried to a side of a pane, where it takes half of the
pane's room, or to the pane's strip or middle, where it is one more tab of that pane, the
same way wherever it is shown. A node of a view says the address it stands for
(`Interactivity.resource`), and words say it with the link they are marked by;
the app says it of its own tabs, tiles and rows. That address is all that
crosses. The window's hand (`crates/host/src/render/pointer/carry.rs`) lifts it,
`Layout::offer` says where it may land, `CarriedLayer`
(`src/shell/layers/carried.rs`) draws that from the moment it is lifted, with
nothing under it lighting up or saying its tip, and letting it go opens it there (`Layout::open_at`). The place shown is the place it
takes, or the strip it joins, drawn a little within its edges, whatever is open
already: a pane of it in sight stays and a second opens, and one that lay under another is brought out.
A tab let go along the strip it is in takes the place of the tab it is over
(`Landing::in_place_of`), and the place shown stands over that one: each strip says where it drew
its tabs (`Rows`). No view learns that a desk
is shared and the app never learns which program a row is of, so a program
written later is carried with nothing added here. Only a window that takes what is carried
has a hand: a phone, a pop-out and a window of its own have none.

The same things pressed with the secondary key held (⌘ on a Mac, Ctrl elsewhere) open to the right
of what is read, which stays and keeps the keys. What the key means is said once, in `Holding::opens`
(`crates/host/src/runtime/view.rs`): with Shift as well, a pane in front. A view decides none of it. The
tree opens the address itself where the element pressed says one and hears the click, or where the
words pressed are its link (`ViewTree::opens_aside`), and the view hears no press. A view that opens
one from a press of its own (`link.visit`, `link.press`), or a notice off the list, is held to the same
rule whatever place it names. `Layout::open_aside` finds the room: a tab of the pane that stands there,
else half of the pane that is read, else, where two do not fit, a tab behind it. So a second press never
splits again. The app does the same for what it draws, a program's name in the bar and a row of Search.
A pop-out has no desk to share, so there it is another window (`Windows::open_link_aside`), and a phone
shows its page as it does any other.

A link a view opens with `LinkPlace::Card` on a press or key, or a menu route marked `card`,
opens over what the person is doing. The window (`Overlays`) or the phone (`Stack` and its sheet)
keeps a fresh seat, outside the desk, tabs and saved history. A link to a call already in progress
still goes to that call. A control center and a floating window are too small: `Windows` opens a
separate dialog, kept above a pinned float. The shell names the program and network above the
view (`Rail::card_names`): the same name and, where ambiguous, id as on a consent question,
and the network's name unless it needs its id to tell it apart. The shell keeps native web pages
out of the way and gives the card the keys only while it is in front. A consent question stands
above the card without discarding it. Closing the dialog window refuses the question. The view
gets the body of the frame, with its height fitted to what it
draws, and from wire level 140 `InCard` before it first draws. It gets no handle on what is under
it and sends no result back. Closing the frame, Escape, Back and the view's `Done` leave the
original screen in place. A new card replaces this one. A link out of a card opens without a
source pane, even for the card's own program. Following the link closes the source card; a
refused link leaves it in place. A menu, Settings or Spotlight replacing the card discards what
was typed there too.

On a Mac the app draws the strip at the top of its windows, under the system's three buttons
(`OsFacts::draws_the_title_bar`), and has asked the system to leave that strip to it
(`app_owns_titlebar_drag`), which else takes the window along before a tab under the pointer is
carried. So the app says itself what moves the window, in one place for every screen that can stand
there (`TitleBar`, `src/shell/title_bar.rs`): a press on the strip that nothing on it took, once it
strays. A part of a screen names no handle. One that takes a press for its own prevents its default or
stops it, as a control does already, and what is carried or selected has the press in the window's
hand. Two presses there do what the person has the system do with a title bar, and on a pane's strip
beside others show that pane alone. Where a pane's strip is the window's top, a name with no tab beside
it carries its pane by its words, and the room beside them moves the window; everywhere else the whole
strip carries it.

A pane nobody sees is not drawn, and nothing else of it stops while its network is
heard. Beneath the one its
place shows, behind one shown alone (`Layout::covered`), and in a desk or a window
that shows nothing, a pane keeps its view, hears and tells what it does in front (its
title and place, notices, what a widget command asks), and its trees are let
be: the newest stays with the view, and the seat takes it in as the pane comes
into sight (`Seat::rests`), with nothing read again. A view that reads
`Event::Drawn` is told it rests with the next thing it hears, makes no tree
from then on, and makes one as the pane shows; an older one goes on making
them. Two things take a tree in all the same: a widget command, which may name
a part only the newer tree has, and a device, a track, a sound or a page in the
pane or a frame in it, or a voice call in that frame, from the tree that places
it until the one that ends it. What is heard or sent opens as that tree arrives
(`ViewTree::run_placed`), not as it is drawn.

A follow that was lost with the connection begins again only for a view that is to be
current (`Seat::is_to_be_current`), or a laptop that slept would read all that is open
on it again as its lid opens. A pane nobody sees rests from there until it is next
seen: it keeps its state and hears nothing, and the node keeps none of its answers up
(`Wanted` in `crates/host/src/runtime/kernel/node.rs`). As it shows it starts over or
takes newer code, where either waits for it, and else its follows begin again with what
it missed read again. Never at rest are a view that plays, records or sends, the
network's sidebar, whose marks tell of all the others, the view it keeps over every
screen, which comes up by what it hears, a notifier, and Spotlight's, which reads no
network (`Seat::apart`). A first word that a view at rest asks for is answered all the
same, since a step of a person's work may wait for it.

A phone's view has no turn at all while the app is in the background, so nobody who comes
into a call then is in its tree. A room placed whole (`Node::Voices`) needs none: the app
follows the room itself and plays whoever comes up (`crates/host/src/render/call/voices.rs`).
It holds the speaker open with nobody up too, since iOS stops an app in the background
that neither plays nor records.

What a person asked of a view is done whatever becomes of its screen. A post is
many turns of its view (a file put, a name, a seal, the write, the record of how it
ended), so the app keeps the view going, not one request of it. A view that is
out of sight, or in a window nobody is at, takes a turn for what was done in it and
for each answer to what it asked (`View::has_work_unseen`), and waits for no draw
to do so. Nobody asked anything of a view that was never drawn, so its first frame is
drawn before it goes on (`View::was_drawn`); which window is in front has no say, since
a person presses in one behind another too. In a frame out of sight its news waits
until it shows (`Seat::hears_news`), so nothing it hears there has it ask on for ever.
News that waits
holds back no answer: what the view asks meanwhile of the program it comes from is told
past it (`Running::is_taken`). A pane that
closes is gone from its desk at once, and its seat goes on, drawn nowhere and held
by `Seats` (`leaving`), until nothing is under way in its view or in one framed in it
(`Seat::is_unfinished`): then it leaves its state and ends (`Seat::end`). An ask is
under way until its answer, however much it says on the way there (a file goes up).
`kernel::pane_use` says which requests need that pane. A file the person picks, a sound
that plays or a call ends when the pane closes. Sharing text needs the pane only when
the app hands the text to the system sheet: the view has nothing to cancel after that.
Once the pane closes, both kinds are refused with `request_closed`.
Two things more end with the pane: the wait for
a turn another view has, which lasts as long as that view likes (`spawn_turn`), and a
call into the view that does not return, which only its close ends (`View::stop`). An
app that ends, and a phone's app behind another, do cut what is under way, and the view
reads that off its state when it starts again. So does the end of a network this app
does not keep, whose seats go with its last window (`Nets::drop_unheld`).

A pane's place (`SeatPlace`) belongs to its seat, not to the view instance drawing it,
and follows the seat when its program is renamed. Only `host.showing` names the page.
After the turn that hears a destination answers, the host forgets the delivery: a route
that performs an act without naming a page does not change where the pane stands.
**Try again** and a replacement that starts clean replay a destination whose turn did
not answer, or else reopen the named page. A key change reopens the named page, never
an unfinished delivery from the old instance. A newer unread link or history return
wins. Closing the pane forgets its place. Taking up a dead runner's snapshot ends its
old delivery. Only the kept state decides whether the destination is owed one resend.

What a widget command asks is done with the frame it came with, before that frame is
drawn, where nothing of the draw is needed for it (`ViewTree::is_done_before_the_draw`,
`Seat::run_commands_before_the_draw`): the keys given to a field, to a named container or by
a handle, the caret of a field, and an edit of a text the field holds already (its
generation). So a line that comes with the keys has its caret as it comes, a message box
empties as the message it sent comes to stand above it, and the keys are given in the order
they were asked for: of two views that ask, or of a view and a dialog that opens in another,
the later has them, however fast the computer draws. What that frame brings is made for its
command, as the draw would make it: a field (`ViewTree::mount_before_the_draw`), and the
dialog around what takes the keys, which gives them back to what had them before
(`ViewTree::open_before_the_draw`). The rest waits for the draw and is done after it
(`Seat::run_widget_commands`): a scroll, the keys given to the next stop or the one before,
and an edit or a caret in a text that frame brings to a field that stands, since the draw is
what gives it. Commands of one view keep the order they were asked in, so what is behind one
that waits, the keys too, is done after it.

A notice is of one network, from the program that posts it to the row a person
reads, and carries that network's chain (`Notice::chain`). Whatever raises, files,
counts, withdraws or opens one asks the notice, never which network is on screen:
a banner is still in its queue, and an OS still lists it, after the person went to
another network. What an OS hands back of its list, a phone's at each return to the
front and as a notice is tapped, goes in the log of the chain it says, and nowhere where
its link is of another network (`Center::carried`). Whether the OS or the notifier told of
a change first, it has one row, known by the change's number (`Notice::change`), which a
push says and this device's own banner carries, never by its words or its time. By that
number a phone rings once for both too (`crates/phone/src/os.rs`'s `Teller`). A row the
OS told first waits to be filed (`Entry::pending`): it takes in the row an earlier change to
the same thing has, and is read as a filed one is, where it is opened, read on another device
or taken back. A banner with no such number is of what a program posted here, whose row is
there already. A list hears the rows of the chain its own network is bound to, which never
changes.

A view asks for a notice and the host decides (`crates/host/src/runtime/notify.rs`).
What a view hands over (`notify.post`) goes in the centre, its chain's log on this
device, and reaches the screen as a banner only by the person's word on that view: with
none yet, its newest few rows are kept and the view's window asks for one, though a
call still rings; blocked, it is dropped; silent, it is filed alone. Then the device's
banners switch has its say. A later notice under a tag takes the banner before it and
folds into its row with a count. A notice with an `until` is never raised past it, and
its banner comes down then. What goes up and comes down is asked of the OS in one order.
Where an OS shows more of a notice than its words, as an iPhone does the face of who said
it, that is read before (`Banners::read_first`), each notice by itself. It goes up no more
if by then the person read it, it was taken back or went stale, or a later one took its
row. A view reads away only what it posted itself (`notify.seen`, `notify.seen_all`).

Where the OS asks the person whether the app's notices show (`OsFacts::os_asks_notices`: macOS,
a phone, a browser; Linux asks nobody), that one question is the only one: no window asks, and a
view with no word shows its banners. The push registrar (`crates/push`) has it asked once the
person has an account, since nobody is called or written to before; a browser takes the question
only within a press, so there the bell offers it. macOS refuses every banner
while its question stands, so the desktop's wait there for the answer (`src/os/macos.rs`), and a
call that still rings shows then. What the person refused, Settings says first on its
Notifications page, with the press that changes it; to close macOS's question is to refuse.

What posts them with no pane open is a program's notifier
(`crates/host/src/runtime/notifier.rs`): the headless half of its view, carried in the
view's own module, one per listed program on every connected network. It decides what
becomes a notice, for whom and in what words, and the app only runs it and carries what
it asks. It is started with the roster and stopped as its program leaves it, its code
moves, the node changes or the network is left. Those of a network start one after
another, that of the program in its `sidebar` role before all others: it answers what a
person types and presses in the app itself. Of the others, one whose code this device does
not have yet waits until no pane of that network waits for bytes of its own
(`every_pane_has_its_code`, `crates/host/src/runtime/seat.rs`), and they are asked of the node
one at a time: on a first visit the line is for the screens in sight, and a pane opened
meanwhile shares it with one download at most. One whose code could not be read is started
by the next read of the roster, which the next block brings where no node could be asked.
One that ended by itself, its code not loading or trapping, is started again only by other
code, another connection or the views starting over, since the same code would end again.
Since nobody looks, it may declare nothing a press admits (`UNATTENDED`), and two things alone are
signed for it. By `key.keep`, what keeps the person's own devices together for its program, as
identity's ops on the device's entry, the group of the account's devices and the secrets they share
(`Signing::keeps_devices_together`): an older device so lets a new one in while the program is open on
neither. By `device.sign`, its program's own ops, where that program is in the network's `mls` or
`encryption` role (below). The person's word on a program is about
its notices alone, so a blocked program's notifier runs on for whatever else it does, and
the centre drops what it posts.

The same module may carry one more part with no tree, which answers the code of other programs on
this device (`crates/host/src/runtime/answers.rs`). A view or a notifier asks a program by its name or
by the role it fills: `device.ask`, or `device.wait` where the answer may be long in coming, which a new
connection does not end. The first ask starts that part, and it runs until its code or the connection
moves; the one that follows it hears whatever is unanswered. One that ended by itself refuses what it was
asked, and the next ask starts it again. The app reads neither an ask nor an answer. It says which program
asks, and it puts the answering program's question to the person (`device.confirm`) in a card of its own
over the pane that asks, on the press the ask came with. Without a press or a pane that is a no. The part is
held to what a notifier is (`UNATTENDED`).

A program that hands a person's keys from one of their devices to another does its part while the person is
elsewhere, so its own ops are signed with no press and no card (`device.sign`, `sign_for_program` in
`crates/host/src/runtime/kernel/node/asking.rs`): those of the programs in the network's `mls` and
`encryption` roles, and of no other.

A notice about a change to what concerns the reader is no view's: the notifier of the
program in the network's `sidebar` role files it finished (`notify.filed`), its words, the
link it opens and the program and item it is filed under, and the host reads nothing of
the network for it. No other notifier may, since one that files names any program and says
which change it is, and how far the person has read, on every device of theirs, goes by that
number; and it is refused for an account the reader is not. What it filed under a tag is read away when it
says that was taken back (`notify.unfiled`), under whichever program. A sidebar from before
those says `notify.told` or `notify.change`, whose words stand alone under its own name,
with no item and no link of their own. It is filed read where the person read it on any of their
devices; one that another device only received stays unread and raises no banner. Its row is of the
time it was made, which the notifier says with it, so a device that was closed shows how old it is and
not when it heard of it, and a read one a week old goes; where the network does not say, the row is of
the time it came.

The app's own notices, an update ready or installed, are the device's and no view's: no
word on a view is asked, each stands in the centre beside every network's rows under the
program `HOST`, and opens Settings › Updates. An installed update, or a ready one that
is dropped, takes the ready one's row out.

The app keeps what a device holds, and a network's program says what a person is
shown of it. The centre says its rows as they come, change and go
(`crates/host/src/runtime/notify/held.rs`) to the view the shell seats as the list and to
the notifier of the program in the `sidebar` role, and to no other, that program's own view
among them, since they carry the words of every program. The list orders and groups them and
says which are read or let go of; the app does that to its rows, takes their banners down and
opens what one is about (`SeatsEvent::OpenHeld`). The notifier says which of them the
computer's menu bar lists (`notify.menu`); the app draws those over one row of its own for all
of them, which stands alone where the notifier says nothing. A row about a key for another network is
said to that network's programs alone.

How far a person read is one record for all of their devices, which the
notifications role keeps and only those devices open. The notice centre
(`crates/host/src/runtime/notify/`) holds this device's copy of it, and
whatever shows something as unread, a list, a dot or the badge, asks the centre
alone. What the person reads here is owed to the record; the notifier that
follows what is owed carries it there and brings back what the other devices told
(`crates/host/src/runtime/kernel/reads.rs`), as the app opens on a device that
was closed. Which program's notifier that is, the network says by the views it
deploys: the app names none, and one carries at a time on a network. That
another device received a notice says nothing of whether the person read it.
How far a conversation is read says what shows as new in it, and not what the
person looked at: a press on its row passes every post of it, and a room opened
at its foot those above the screen. So the record says beside it which of the
posts it passed nobody looked at (`ReadPlace::unseen`). Those show as new
nowhere, and the notice of one stays listed and counted on the badge of every
device until its own post was on the screen of one of them, or the notice was
opened or cleared (`crates/host/src/runtime/notify/reads.rs`). Of a room read for
long only the last looks are kept, so a device that was closed all that while may
list a notice that was read elsewhere; it never loses one nobody saw.
An alert the person saw here is told by the same carrier to the node their
network's push role sends from, sealed to that node
(`crates/host/src/runtime/kernel/seen.rs`): it holds an alert back a while where
another of their devices is up, and wakes none of them for one they saw.

A Mac's widgets are no view of the app: macOS draws them from an extension of its bundle
(`packaging/widgets`, the iPhone's widgets over the same `crates/wake-extension`), with the app open or not, and
that extension reads each network by itself, as this device's reader. What it reads with is the push registrar's
to keep (`crates/push`), as on every device: a row and a reader key for each network in the device's list, and which
notices stand unread here, in a keychain group the two share, which signs nothing and holds no device key. The
registrar never asks the person for the device key it enrolls that reader with; where Touch ID was not answered yet,
the network waits for the answer the app is given. `src/device.rs` starts it, for a device no push reaches;
`src/widgets.rs` keeps beside it what the views lend to open sealed words (`contract::Lending`), and has the widgets
read again once any of that was kept and as the person leaves the app. What is unread the extension knows from the
app alone, since how far a person read is sealed for their devices and a Mac takes no push: the app's windows may be
closed, but once it is quit, that one widget stands as the app left it until the app runs again. A network with no
address of its own shows in no widget, the iPhone's included: the way to its node is opened inside the app
(`crates/reach`), and an extension has none.

Two facts decide which networks the desktop holds, each with one owner. The
networks the device keeps (Recent: each network it joined, until the person
forgets it) are connected in the background whatever the windows show, so the
switcher's unread counts, Search, Ask and notices cover them. The networks open
on screen are `OpenNetworks`' (`src/shell/entities/open_networks.rs`), kept in
open.json beside the prefs, front first: a network a window shows joins once it
connects, one no window shows any more leaves, and a launch opens each of them
again, the one in front in the main window. A background connection never adds
to or reorders them, and windows.json keeps only each network's window layout.

What a network counts and tells is for the account of this device's key there,
so a network no window shows has its key open too. The person answers once for
all of the device's keys, and `KeySeats` (`crates/host/src/backend/session.rs`)
holds that answer: the network a window shows asks for it, and every other one
opens its key as the answer comes (`Account::ride_the_answer`). A refusal or
Lock takes the answer away, and the next one given opens them all again. What a
view read with a key goes with that key: its instance ends (`Mounted::rekey`), and
the next starts at the place it showed, a view framed in it at its link's, so
Unlock finds each pane where Lock left it. A network no window shows never asks: a
key that would ask for itself waits until a window shows its network.

The app outlives its windows on every desktop, whatever the layout: with the
last one closed it still holds its connections, notices and the nodes it runs,
and only Quit (the status item, the menu bar, Ctrl+Q in a window) ends it. A
later launch, or the Dock icon, hands itself to the copy running, which opens
the console with the panes and place it closed with.

A window opens because a person asked for one. Started by the OS at login, the
app has not been asked: `Windows::waits_to_be_opened` says so, and only `Windows`
sets it. While it holds, nothing a start does by itself opens a window: not a
node that answers, not a seat that locks (`Windows::console_comes_up`), and not
a network open at the last quit (`Nets` reopens none and changes nothing in
open.json). The first press that opens the app ends it, wherever it is made: a
later launch, the status item, a link, a notice or, in separate windows, any
window asked for. Every window of the last run comes back then, with the network
pressed in front, and a locked seat shows its key step. Spotlight, or Settings
where programs share a desk, opens alone and leaves the rest waiting. The
status item says meanwhile whether the network in front is reached.

The reader's languages are one global, `ducktape_host::locale::Languages`,
which only `locale::choose` sets: the language chosen in Settings, else the
OS's. A view is told them, as it is told the look and the size of its room, by
its seat's turn alone, so each global a turn reads for its view wakes the seat
as it moves (`Seat::on`), else a view at rest keeps the old one. Han characters
are drawn with the faces of the first of them that writes in Han or Hangul
(`fonts::draw_for`), since one character differs from language to language.

The app's own sentences are data. Each crate that says something keeps its own in
its `pack/`, a file a language, English and Korean, and its build script
(programs `crates/sdk/sentences`) gives code each by its name: `phrase!(left,
by)` is the sentence before anyone reads it, `say!(t, left, by)` what it says to
one reader, with its values and their names checked as it compiles. A label, a
notice or a sheet takes `Words`, a state or an error a `Phrase`, and the layer
that draws it says it (`said(t)`), so it follows a language chosen later. A
sentence is whole: none is joined from parts, for no two languages join them
alike. A count is one in the English already, `{n, number}` or a plural, for
another language may have more forms of a word than English. `Words::as_is` marks
text that is no word of the app's: a name, a number, an answer someone else wrote.
What no type can hold, the unit tests in `crates/locale/src/bare.rs` read out of
the sources and the packs: gpui's own calls take any text, and so do `as_is` and
`io::Error::other`, and none is given a sentence in one language or an error
whole; every pack says the same sentences in every language the app brings, and
code that ships says each. A page's script (`crates/av/src/**/*.js`) answers with
a code or the browser's own words, never a sentence, and the Rust that called it
words the code.

What a view's manifest shows (its name and description, its group, its places,
its rows in the app's menus, its help, what it makes) is a `Phrase` too, though no pack of the app has it: the manifest
brings each text in every language its view has (`view_wire::manifest::says`,
`Phrase::shown`), and the layer that draws it says it to its reader. A program, a
group or a label is known, sorted, folded and asked for by its English whoever
reads, so nothing kept or sent moves with the language; the sidebar's and
Spotlight's views are told both (`SlotRow::also`, `Creatable::said`), and a search
takes either. A group that several views name reads as the first of them that a network
words does, else as the first that has it in the reader's language (`Phrase::alike`).

A language of the app's is added by its files alone, `pack/<tag>.json` in every crate that
has a pack: which languages the app brings is read from the files of its own
(`crates/locale/build.rs`), and Settings lists each by the name it has for itself
(`this_language`). It comes to everyone with the app's next update.

A network may word what the app says for itself, with no update of the app: another name for
one of its programs in the English and Korean the app brings, or a whole language it does
not. The view in a network's profile role hears which languages the reader wants, down to
the first the app brings (`host.words_wanted`), and hands over what its network says for
the app's sentences and for what the manifests of its own views show
(`host.network_words`, `runtime/kernel/worn.rs`), and the app knows no program by it.
`Known` keeps it for each network, in `words.json` (`backend/words.rs`), until the
network is left. The app speaks the language wanted most that it brings or any network has.

Whose words are said is one rule, `Networks` in `crates/locale/src/network.rs`. What a
view's manifest shows is its own network's to word, wherever it stands (`InPack::chain`),
and a sentence of the app's own is the network's in front of the person, which the window
in front or the phone's session tells (`Known::stands_in_front`). That network's line
stands over the one the view or the app brings, and no other network's does, so no network
renames anything on another. Only where neither brings the language is every other network
heard after it, the first on the rail before the next, so the app's menus keep their words
from network to network and with none reached. One whose numbers do not read is left out.
Settings offers every language some network has.
`ducktape_locale::network` holds the lines being said and checks each itself: a line
is said only over the very English it was put for, whose values it fits, and of the
app's own sentences only for one that stands under `a_network_may_word` in its
crate's `pack/en.json`. The rest stand under `no_network_may_word`, and the build
refuses a sentence under neither. None that
allows, deletes, leaves, stops, installs or signs, or says who or what asks for
it, is open: with it one network could word the button that acts on another. Neither is
one that says whether the person's camera, microphone or screen is on. Nor does
anything that stands in such a sentence keep a network's words, a program's name in
the question whether to remove it among them: a `Phrase` is said there without them,
and `Words`, said already, remember how they read without them.
What asks for a yes speaks `Tongue::asking`, the app's own words alone, down to
its Close: a consent card is drawn from words made in each language the app
brings, and `crates/locale/src/bare.rs` refuses a dialog, a sheet or a bar that
asks in another tongue, unless it names it among those that ask for no yes.
`/app/sentences.json` of the web app lists what is open.

A layer that draws takes `Tongue::of(cx)`, and a derived slice
`locale::read(reads)`, which derives again when the language moves. Where the
app speaks with no window at hand (a notification's button, the updater's
banner, the phone's launcher, the web page's `lang`) the shell keeps the choice
`OsServices::speaks` hands it, and `OsServices::tongue` answers it for what the
host says off its window, such as why a file page did not open or that what a view read
went unanswered. A push that comes
with the app closed is worded by `crates/wake` in the choice the push registrar
kept for it (`wake::speaks`), and what was said sealed is opened there with what the
views lent (`contract::Lending`). The app's own notices are opened with the same, by whoever
words them: the notifier asks for it (`notify.unseal`) before it files one. A desktop with no
widgets holds what it was lent only while it runs. Views hear the same languages as the view wire's
`Event::Locale`. Code decides on a state or an id, never on what it says.

A fault's own words (an OS error, a node's answer, what a parser met, a trap)
stay as they came, inside or under a sentence of the app's own:
`noded_client::Error::said` and `noded_client::words` hold those for a node, a
network and a file, and `ducktape_av::Status::failed` takes a system's error as
an error, never as a string. What the app itself refuses is a sentence of its
pack inside that sentence too, so an error that can carry it holds a `Phrase`:
`words::own` takes a system's words in, and an `io::Error` carries the app's as
`ducktape_locale::Told` (`words::Told`), through a sound's decoder as through a
file. Where a system's player hands back one language, the film keeps why its
last read failed beside it (`crates/av/src/movie`).

`noded_client::SignError` and `noded_client::programs::Unanswered` have no
`Display`, so the compiler refuses one written into a sentence, and its `Phrase`
is handed on. `noded_client::Error`, `backend::blobs::Fetch`, `runtime::Failure` and
`words::Told` have one, in English, for the log and for the refusal a view gets
beside its code. The compiler does not keep that English out of a person's
sentence, so a sentence takes `said()`, or `words::why` of an `io::Error`. The
log, the command line, the local gateway and a diagnostic posted for others to
read are English.

## What lays Spotlight out

What a text finds and how it is listed are two facts. What each network
found is that network's, and the app's own rows are the app's
(`src/shell/entities/spotlight.rs`, `Found`, one source each). The one list
of it all is laid out by a view the person picks in Settings › Spotlight: the
app's own (`assets/spotlight`), or one a network they are in lists, which is a
program's view that declares `Capability::Spotlight` and nothing beside it. A
network that chose it would fight the others over a screen that shows them
all. Under each name that page says first what a person gets, in the view's own
words: the description in its manifest, the carried one's
(`carried_spotlight_says_of_itself`) as a network's
(`SpotlightOffer::says_of_itself`). The app adds only what it knows itself: how
new versions come, or why the one picked does not run here.

`SpotlightView` (`src/shell/entities/spotlight_view.rs`), one for the whole
app, runs that view. It hands over what was found (`spotlight.found`) or,
while the person asks, whom they can ask and where their question stands
(`spotlight.ask`), with a number for each row, and the list the view laid out
last (`Laid`) stands whole until it has laid out the next. A syllable that
still lacks a letter most often finds nothing, so nothing found while the
field composes is not handed over: the list before it stands until the next
letter finds something or the syllable is done (`OverlayLayer::list_moved`).
The view says where each row stands (`Node::SpotlightRow`) and draws what
stands around them. The rest is the app's: it draws the row over all of that,
tells a screen reader of it where the view put it, so the rows are read in
their order, runs it on a person's press, and keeps the field, its Search |
Ask switch, what a row runs and what is typed for an action, none of which the
view is told. An agent's list (the app gateway) is not the view's: it stands
by how well each row fits, whatever the person picked. Opened as a page, by a
link to its program, such a view has nothing to draw and its seat says so
(`Listing::only_lays_spotlight_out`); its page on the phone offers no Open.

What a person types to an agent is told to no view that lays Spotlight out: the
app keeps it and hands it to the notifier of the network asked
(`slot/errands.rs`). The line that names that agent stands between the field and
the view, and is the app's (`overlays/spotlight/ask.rs`), so no view can name
one agent while the question goes to another. An agent is a row like any other,
and running it picks whom the question goes to. A view says that it lays asking
out by following `spotlight.ask`: as it opens, or a turn later, once it has
heard that the app answers it (`host.methods`). One that follows it without
looking has an app before level 120 say that it is too old. The seat tells the
shell when that begins (`Seat::lays_ask_out`). Beside a picked one that does
not, or not yet, or that stopped, the app runs its own for that alone, so
whatever a person picked they can ask.

What a network holds is found by that network's own finder, never by the app:
the notifier of the program in its `sidebar` role, which runs whether or not
the network is in front. The app tells every finder the text typed
(`slot.typed`), and each hands back the rows it found and the text they are for
(`slot.found`), those found by name apart from those found by what is written
in them, each under its program (`crates/host/src/runtime/kernel/slot.rs`). Whom
it asks and how it orders them is the finder's to say, so a program nobody here
has heard of is found with the rest. That nothing matches is said of what was
looked through: from the connect until its finder listens a network is still
searching (`Network::finders_to_come`), and one where nobody finds, since that
notifier's first turn did not follow `slot.typed`, it could not be read or
stopped, or no node is reached, counts as not looked through
(`Source::missed`). The app's own pages
are its own to name: it lists them in Search itself and tells a view of them
(`host.pages`), by a key only `host.show` reads.

What a network answered last stands until it answers the text typed
(`Source::earlier`), none too, so no row goes and comes back as a person types;
an emptied field starts over. Enter waits for the list of the text typed and runs the picked row, only
where the person can see it. The first row, which nobody went to, runs only once
the text typed found it, and an act (Star · Reading list) only once every network
has answered that text in full, since the thing it is done to stands before it and
may still come (`Laid::has_the_row_enter_runs`).

An outside session looks for a text of its own, not the one typed, so it asks the
finders beside the person (`slot::find`): its text stands in `slot.typed` under a
number of its own while the session waits, and each finder answers it once, whole.
All are asked once none is still on its way (`Network::finder_settles`). Nothing
the person sees moves. The wait ends as each finder asked has answered or ended,
never by a clock, and only connected networks are asked, since one whose node
does not answer has nothing to end it. The session is told which networks
were not looked through whole, or an empty list would read as "no such thing". It
is given names alone, never what a message or a page says: what a grant lets a
session do is find a thing and open it before the person.

The view is shown what every network found and whom the person can ask there, so
nothing it is shown may leave it. It is seated on a network of its own that
reaches no node (`Seat::apart`). What it may draw is an allow list
(`crates/host/src/runtime/view/spotlight.rs`, `beyond`), shut to whatever the
wire adds until somebody opens it. It holds nothing that would stand over the
app's rows or hide one, and no address a person could carry off. A version that
asks for another capability is not taken.

New versions come only from the network the view was picked from, as it lists
them. The last one that opened is kept on this device
(`crates/host/src/backend/spotlight_view.rs`) and goes on once that network is
left. The app's own stands in while the picked one has no version here, and
Settings says why; a picked one that stops is said to have, with a button to
the app's own, never swapped by itself. The pick is one of the person's
choices, the same on each of their devices, which their networks' sidebar
views carry (`slot.choices`): so such a view can read which one is picked, and
could set it.

## The keys

Every shortcut of the app is a row of one table (`src/shell/shortcuts.rs`): what
it does (`Does`), what it is called, and the keys it comes with on each kind of
keyboard, a Mac's, another desktop's, and each of the two in a browser's page.
`Held` is the keys in force: the person's where they chose some, and else those a
row comes with, less any key a chosen one took. It is made again as the prefs
change (`keys::follow`), and everything reads it: `src/shell/keys.rs` binds the
keys, says where each is heard and what it runs, and Settings › Shortcuts, Help,
the menus, Search, the tips and what a screen reader is told say them. So no key
is written down anywhere else, and a changed one is right everywhere at once.
A key stands in the table as every platform hands a press on, which makes one
symbol of Shift and a key that is no letter (~ of Shift and `), so a press is one
key wherever it is compared. The system alone knows keys by their place, and
`write_chord` turns the launcher's key into that.

What a person changes is kept for each shortcut and each kind of keyboard apart
(`shortcut/linux/search`), as one of their choices, so two changed on two
computers both stand and a Mac's keys never reach a Linux computer. The key that
opens Search from another app is the system's to hold (`src/tray/shortcut.rs`),
which every computer has its own of, so that one stays on its computer
(`Prefs::launcher_shortcut`). The keys that edit text, move and pick are no rows,
and Settings lets none of them be taken.

What a view hears for itself is the view's to say, in its manifest's `shortcuts`:
some acts that every view shares, bold, italic, code and find, and what it alone
does, each with its name, the keys it comes with, and whether it is heard while
the person types. The app knows no view and none of those names. A rail hands on
what its network's views say (`Rail::shortcuts`), Settings › Shortcuts lists all
of it beside the app's own (`Listed`), and what a person changes there is kept as
the app's shortcuts are, under the program's id
(`shortcut/linux/ducktape-industries/sketch/pen`), or under the act alone, since
it has one key in every view. The keys in force are settled by one rule for all of
them (`crates/host/src/shortcuts.rs`, `Settled`): the page draws by it, and each
view is told by it the keys of what it says (`View::sync_keys`), before its first
frame and as they change. The view listens for them itself. One that says nothing
is told of none and is listed nowhere. Shortcuts of two programs may have one key,
so before a key moves the page names all that have it and what each keeps
(`Settled::holders`).

A press goes to a text field, then to what of a view has the keyboard and claims
the key (`consumes_keys` in the wire, or `consumes_keys_at_rest` for a shortcut
that is not heard while a field is typed in), and then to the app. So a view's
shortcut never clashes with the app's: where both have a key, the app's row says
what it is in that view. Whether the person types is told with each key
(`KeyDown.typing`), since the host alone knows it as the key is pressed.

A key goes up the view's own tree. A menu, a dialog or a sheet is drawn in a layer
over the view, and the keys in it are still in the node that holds it there: they
have not left that node, which hears each key the menu lets go up
(`crates/host/src/render/deferred.rs`, `Window::set_floats_from`). Where several
nodes on the way claim one key, the innermost has it, and a dialog that can be
dismissed claims Escape (`ViewTree::shut_by_escape`).

A press of a shortcut always reaches the element that hears it. Where nothing
drawn has the keys, they are the window's own outermost element's
(`Window::rest_keys_on`, `src/shell/layers/root.rs`), and on a Mac a key held with
⌘ ends what an input method is composing and is the window's
(`vendor/gpui-macos`). ⌘W closes the nearest thing: what is open over the desk,
else the tab with the keys, and the app's window only once no tab is left
(`WindowRoot::on_keys`, `src/shell/keys.rs`).

## What failed

Whatever the app could not read, open or start is a state of its owner, not a
line in the log. It holds why, said once, in a sentence a person can act on
(`Failure::said`, `ProgramList::why`), of the network they know; the
transport's own words go to the log. That a network is away is said once.

What a network wears is its logo, or, where none is known of it, the app's own
mark over a window and in its middle and a letter in the network's place
(`crates/host/src/render/network_mark.rs`). What the account this device holds
there wears is the picture its network shows it with (`noded_client::identity::picture`):
the one on its card, or, where it set none, the one the network lends it
(identity's `Faces`). Where the network lends none it wears the pattern its name
makes, as the views draw every account. Both are
`Worn` (`crates/host/src/render/kept_picture.rs`), and `Known`
(`crates/host/src/session/known.rs`) alone owns both, each under its `Wearer`:
the digest in the network's record, the file among the blobs this device keeps,
and the picture decoded, in memory, at every size it is drawn, so whatever draws
it has it in that very frame. As the app starts the kept files are read off the
UI thread, and no node is asked. The network's profile names its logo on each
connection (`Session::network_mark`), and identity the account's picture each
time the app asks it whose this device's key is
(`AccountEvent::Pictured`): on each connection and at every write of identity's.
Another than the one shown takes its place, and is kept, only once it is read and
decoded, so nothing comes between the two, and one that cannot be read, or that the
network did not say, leaves the last where it is.

Nothing stands in for the picture of an account nobody has spoken of yet, or
while the kept one is read as the app starts: its place is plain ground until the
picture is drawn. The pattern is drawn once the network said that it shows the
account with none, or named one that cannot be drawn, and stands from then on
until a picture is there to take its place. The record keeps what was last said
(`NetworkRecord::face`), and lets go of it with the account it was said of, as
`Known` does of the picture and of every read of it under way.

The window the app opens with has that mark over it, of the network it opens on,
in the middle, while what this device kept of the network's programs is read
(`Roster::recalls`), which asks no node; it is covered, with no mark, until that
network's kept logo is read. Then the screen is uncovered under it
from the top down, so its rows come one after another whatever program draws
them, and the mark goes to where the mark stands in that screen (`MarkStands`,
`crates/host/src/render/opening.rs`): the network's tile on the rail or in the
phone's header where programs are listed, or the middle of a screen that has
nothing to show yet: one that waits for the node, or the phone's Home until its
first program's tile is there or it shows how the network's main view comes
(below). From the middle it goes to that place then. What
wears the mark says where (`Landing`). It is one mark all the way: a logo that lands
while it is on its way shows where it comes to rest. Only the drawing takes
time: the screen takes presses from the frame it is there, whether the node
answers or not, and nothing waits for the mark.

Whoever opens the app for the first time, before any network, meets the intro
(`crates/host/src/intro.rs`): five pages about what ducktape is, one view both
shells lay over their first screen. `Prefs` alone owns whether it still waits.
It does until its reader goes past it, opens an invite, or this device keeps a
network, and it is kept nowhere before that, so an app that ends midway shows it
from its start again. The reader turns the pages; time moves only the drawing. Its
figures are `crates/intro`'s, drawn on the graphics processor away from the
thread that draws the page, into textures the window's renderer samples in
place (`crates/gpu-canvas`), so nothing is read back or copied. Where no such
device is found, or it refuses any of them, the pages stand without them. A
browser's shell is built without it (the host's feature `intro`).

While no program is listed yet, the same mark stands in the programs' place, in
the middle of the desk or of the phone's Home
(`crates/host/src/render/app_mark.rs`). It never moves there. It stands alone
while the app waits for the first read, or for the one a person asked for with
Try again (`ProgramList::Coming`, `ProgramList::AskedAgain`), and over why and
Try again where a read failed; the app's own later reads change nothing there.
On the phone it gives way as soon as the network says which view is its main one
(the role `sidebar`), but for a list that failed or is asked for again: that
view's tab is there once its code was read, and until then Home draws what the
tab will, the mark in the header and the view's download over its shapes
(`Root::home_gives_way`, `crates/phone/src/shell.rs`), so nothing moves as the
tab takes its place.
A device that a network opened by its link let in, and that finds no way there
of its own, can ask nobody for them, so each end of its way there is such a
failure (`Network::out_of_reach`), and Try again looks for that way. From that failure until a read lists the programs (`Rail::unread`), the
network's place on the rail or in the phone's header is an empty outline, the
bar says nothing, nothing stands over the page, and the panes that show a
program are off the desk (`Layout::on_the_desk`, `src/ui/layout.rs`, which
alone answers what is drawn, covered and in front). The panes are back once a
read lists the programs; the app's own (Settings, Help, a file) stay throughout.

A network this device knows opens as it last knew it, before its node was heard.
Until the first answer nothing says that it is connected (`Link::Unheard`): the
dot is grey and breathes, and the rows wait. Where this computer runs that node
and the node has yet to serve, the sidebar's head or the bar says that it starts.

In use, a node that is away is quiet words: the app reaches for it again by
itself. They say as much as this device found out and no more, and what a person
may try where that would help (`Silence`, `crates/host/src/session/silence.rs`,
the one place that words it): that it was asked again and did not answer, and
when it last did; that the node's computer is not found where nodes are looked
up, so it is asleep, off or offline, and when it last answered; that it was
found and a network on the way lets nothing through; that nothing says where it
is; or that this device is offline. The session reads them off how the way to
the node goes (`Session::explained`, over `reach::Direct`) and the last answer
off this run, else off the network's record (`Session::last_reply`). The first
ask follows a closed link at once, so a node that restarts is asked while it is
still down, and from here it looks like a computer that is off: what a second miss
found takes the place of "Reconnecting" and brings nothing up by itself. A
look-up nothing answered while the device was offline says that and no more of
the node (`Reaching::Offline`), and once an ask finds the device back online, the
way is looked for anew.

Which computer fell silent is said only where one alone keeps the network: the
network's members and its validators are the same one key, and that key gave the
last answer. The session asks for that computer's name beside the ways there
(`Session::ask_computer_name`), of the account that holds the key or the one
halo pairs with it, so the way in never waits for a name. It is kept for the
session alone. Otherwise the words name the network.

They stand beside the bar's dot and in the phone's header. In the sidebar's head
a turning mark beside the network's name opens them over the foot of the rows,
and a cross puts them away; what a look-up found out stands there by itself.
Words stand by the mark only where they are a word or two ("Reconnecting", "No
reply"), so the name keeps its room. No row and no window moves for them. The sidebar and the bar's dot say too what becomes
meanwhile of what a person writes (`Silence::meanwhile`): what this device has
not sent yet, and no more, since a write on its way may have arrived. A view asks
for them as `host.network_away`, none while the node answers: an empty pane says
them in place of its program, and a room beside the messages that wait
(`methods::Held`), so no program words a reason. One rule tells that from a node only a
person's press brings back (`Link::given_up`), one that refused the app, one of
a network opened by its link that this device finds no way into (`Link::Unled`,
which carries its reason) or one this computer runs that stopped or failed: the
network's mark breathes while the
app reaches for the node, and is still, over why and that press (`Link::away`,
`Link::press`), where it does not. In the sidebar the mark
steps out of its tile to say so over the rows, and goes home at the press
(`src/shell/layers/chrome/refused.rs`); on the phone's Home it stands under the
mark in the header. The bar says it beside its dot, which breathes by the same
rule and is red and still where the node cannot be reached
(`status_bar::pulse`). No window on the desk moves for either. A window without
that chrome (a pop-out, a dialog, the launcher past Connect) says a refusal over
its page, under the title bar. A pane that draws its view says nothing of it,
and one whose own code alone is missing says that it opens by itself. That
something opens by itself is never said of a node only a press brings back. Red
is for what a person has to mend.

Whether this computer runs the node a session reaches is one fact with one
owner, `LocalNodes` (`crates/host/src/session/local_nodes.rs`): the session asks
it (`LocalNodes::down`) for the network at its loopback origin, and
`Link::Down` is its answer, which a head heard from the node overrules. So the
key step, the bar, the sidebar, an empty pane and Settings say one thing, in the
words `crates/host/src/session/down.rs` holds. A node runs, in all of these, from
when it answered and not from when its process is there (`NodeRun::ComingUp`,
then `NodeRun::Running`). The app asks each node it started once, at the address
the start answered, and core's node takes that as it begins to serve: its keeper
holds the socket from before it. No clock is in it, and a node that never serves
leaves the ask waiting. `LocalNode::serves` reads whose answer it was off the
node's signed word (`/v1/access`), since another program may have the port, and
off the node's own record where nobody signed. What brings such a node back is
one press everywhere (`Session::poll_now`): a stopped node starts as it is; one
that failed, or has yet to answer, is first given the channel's node, where that
is a later release than the one it holds, and then starts. One that has not
answered by then is stopped before it starts, whatever its record says, since a
node that served and then hung still says there that it serves. One that answered
meanwhile is left to run. While a node comes up that press stands beside what
goes on by itself (`Down::waits_for_a_press`), since the app cannot tell one that
hangs from one that takes long. Core's `node_home` does each of these,
for the app (`src/backend/local_node.rs`) as for the `ducktape` command. The app
replaces a node on that press and at no other time. This computer's nodes are
read as the app opens and as the network's answers stop or come, so one of the
app's that the OS's service manager brought back shows as running, and one whose
keeper runs it again comes up anew (`Event::Answers`). A node its person started
without the app is only read (`LocalNode::apart`); it is this network's by its
name, its founding and the port it answers at, since another copy of its folder
holds the same key.
The URL a node is known by is the one this device first reached it at, and for a
node of this computer it is a name: a run that finds another program on the
node's port answers at a free one, and the next asks for its own again. So each
read of a home whose node runs tells that node's clients where it answers, by
its key (`ways::answers_at`), and they ask there, as whatever shows, copies or
hands on its address does (`endpoint::address_now`). That is held while the app
runs and written nowhere: the home says it again.
The same press takes it over (`LocalNode::take_over`), and a link to its folder
under `nodes` is what says from then on that the app runs it.

A key whose opening waited for a node (`Unopened::Node`) blames the network and
not the key (`src/shell/entities/waited.rs`).

The state names the event that leaves it, and no clock is one:

- **The network is reached again.** A connect, or the first head once a node
  could not be asked. A connect puts every drawn view on the new connection at
  once (`View::goes_over`, `crates/host/src/runtime/view/lifecycle.rs`), whatever
  becomes of the list of programs and of the view's own code, which are read
  after it. `On::asked` (`crates/host/src/runtime/roster.rs`) asks a
  read again there, so its caller hears what a node said or that the network
  went. A follower that keeps a feed of its own waits on the same watch
  (`Network::reached`): for another connection and, once a read reached no
  node, for the next block. The
  file an artifact page shows says that no node could be reached and is
  loaded again there by the page's follower; the page's other reads wait
  (`artifact::read`, `crates/host/src/runtime/kernel/node/artifact.rs`). The
  halo of Settings, too, is claimed again there (`Network::when_reached`). A
  view whose code could not be asked for has the next block read the list
  again, which asks for it again (`Roster::asks_at_the_next_block`), and so
  does a program's notifier (`Notifiers`,
  `crates/host/src/runtime/notifier.rs`), which nobody would see missing. What
  a program was asked by another's code (`Answerers`) is refused then, for its
  asker to ask again.
- **The node answers.** A feed of a program's writes, of what a view watches or
  of the heads ends only where the node itself refuses it. One that did not
  open or was lost asks the node's status and is opened again once that is
  answered, its view told to read again (`Client::misses_until_answered`,
  `crates/noded-client/src/lib.rs`). Until then each question a view watches that
  heard nothing yet is told that no node was reached, so the view says so and
  does not load on; its watch goes on and brings the answer. One that holds an
  answer keeps it (`Pushing::tell_the_unanswered`,
  `crates/host/src/runtime/kernel/node/standing.rs`). Between two asks it waits
  as a connection itself needs to (Time, below): the network's own block time,
  which every client of one address knows once any of them heard it (`Session`,
  `crates/noded-client/src/session.rs`). It is kept with the network
  (`NetworkRecord::block_time_ms`), so an app that opens before its node is up,
  or before this device is online, goes on by itself, the session's heads as
  every view's feeds. Where no block time was ever kept, a view's feed waits
  until the session's own ask is answered.
- **The node lists its programs.** The app starts by the list it kept from the
  last visit, which may name code the node has let go of since. That is said to
  nobody: the view's stand-in stays until the node's own list, which is on its
  way, asks for the code it names, or says why it could not be read
  (`Mounted::wait_for_the_list`, `crates/host/src/runtime/seat.rs`). What this
  device holds of that code is drawn meanwhile: where a code's sections lie
  stays known until a list without the code is taken up
  (`Components::take_layouts`, `crates/host/src/backend/views/components.rs`).
- **The program writes.** `runtime::writes` follows one program, as the halo
  this computer runs is claimed once it asks its person (`session/halo.rs`).
- **The person presses.** Try again, beside the one place that says why: it
  reaches for the node, whose link says so until it answers
  (`Session::poll_now`), and reads again. In a pane it stands only where no
  other event brings its view (`Failure::asks_again_by_itself`). One press is
  for all that did not come: the next block reads the list again, which asks
  again for each view nobody has opened, whose name and icon the sidebar draws,
  and for each notifier (`Roster::asks_at_the_next_block`).

Only an answer about the thing itself is kept, which no later read finds
otherwise: that a module reads no such op, that a program ships no such section.
That a node or a runner could not answer is never kept (`Fetch::Unreachable`,
`view_runner::Unanswered::Runner`), nor that a node does not hold a program's
code yet, nor that what came of it was lost here. Each is told to whoever asked
for that read, and the next read asks the node (`Components::prefetch`,
`crates/host/src/backend/views/components.rs`). A view is read before anyone
opens it, and where that failed, the pane that opens it asks the node again
(`mounted` in `crates/host/src/runtime/seat.rs`), and the next block asks for
the rest, as after Try again. Code asked for together fails apart: only an
answer the connection cut off fails what was still to come in it.

A node heard again after a minute or more of silence, whatever ended the
connection, has the views start over (`Session::answers`,
`Network::views_start_over`): each view that a person sees, and the sidebar, is
replaced by a new instance of the code it runs, or of newer code if the network
has it, the way a deployment replaces it (`swap_in` in
`crates/host/src/runtime/seat.rs`), any other one as it is next seen, and one
that failed loads again. What failed, a view or the list of programs, stands as
on its way from that moment, not as failed until the answer comes. The new
instance starts from the state the drawn one hands over, so its place stays, and
it asks the network for everything else again; a write that was not sent yet is
its network's outbox's and goes on. The facts of the host that the drawn one was
told, who reads here, what this app does and what its embedder hands it among
them (`HELD_BY_THE_HOST`), the new one hears before the tree that takes its
place is made (`View::first_frame`), so that tree has all that the drawn one had
by them: a view framed in it, whose link it makes of who reads, goes on with
what it read. Each text field goes over as it stands, so the person writes on in
it: the keys, the caret, a syllable they are composing and the undo stay, and
the new view is told what they wrote since that state was taken
(`ViewTree::take_presentation`, `ViewTree::mount_field`). A press, or a key the
view takes, made while the new instance is being prepared is answered at once by
the view it was made in: the new instance is let go of, however far it is, and
prepared again after it (`View::replacement`,
`View::has_an_act_only_it_can_answer`), so that one which never answers takes no
press from anybody. A view waits with it while only its running instance can
finish something: a call, a camera or a microphone, files the person picked, a
request whose answer it has not heard yet (`Seat::finishes_before`). A notifier
that ended starts again there too (`Notifiers::start_over`), and one that runs
goes on: what it follows is asked again by the network once the node answers
(`crates/host/src/runtime/kernel/node/standing.rs`). Until the node is heard,
nothing starts over.

What a view follows through its node names how a connect opens it again
(`Follow` in `crates/host/src/runtime/kernel/node.rs`), and a seat that is
starting, replacing or handing over its view holds that one `Step`
(`crates/host/src/runtime/seat.rs`), which `step_ended` alone ends, whether it
landed, failed or lost its pane. The end of a seat whose pane closed ends what runs
for it (`Mounted::leave`) and stays on it (`Mounted::closed`) until the seat is
given back: the view's state is asked first (`Mounted::leave_state`), or as the
step that runs ends. A pane opened at that place meanwhile waits for the state
(`left::Coming`).

A card the shell opens over a window has no place on the desk. The shell says
so when it seats the view (`Placed::card`, `Mounted::card`), before the first
start. A card neither starts from a pane's state nor leaves one for a pane on
close, on quit or when the app goes into the background.

What a pane showed outlives the app the same way. The quit hook asks the state of
every open pane, and of each closed one still at work (`Seats::quit`), and waits
until it is on disk. A phone ends
an app behind without a word, so there each pane is asked as the app loses the
front (`MayEnd`, `Seat::put_by`), and what was kept is forgotten when it is in
front again. The next launch reopens the route it was at, and its view starts
from that state, whether or not a node answers. The state waits until a view
starts from it, however many times the app goes before that, and until that view
draws it is still what the pane leaves (`View::from`, `Seat::holds`). Its copy on
disk ends only once the view drew with the app in front (`Seat::drew_in_front`),
or its pane closed after it drew or failed, so an app that ends between the two
opens with it again. A pane closed before that leaves it waiting where it lies. A
state is a pane's to take up: one made ahead for no pane (`Preload::Seat`) takes
none, and starts again for the pane that claims it where a state waits
(`Mounted::starts_again`). Whose state it is, is known before a node answers: the
account a node last named for this device's key is kept with the network
(`NetworkRecord::account`, and its `Holder`, the key it was named for and its
name), and both the key to open and the account it holds stand on it until a node
names one again. A key a node says holds no account leaves its panes' states
under itself (`store::left_beside`). No view starts before it is known who
reads there (`Account::reader_to_come`, `On::session_of_its_reader`): a key still
opening could be anyone's, and with no key open nobody reads until the desk is
shown without one. So no view behind the key step is refused what Unlock opens.

What a pane left as it closed is there for the next pane at its place, and how
long depends on the view (`Close::of_a_pane` in
`crates/host/src/runtime/left.rs`). A view built at wire level 95 or later keeps
what a person wrote in its own store and never in its state alone; the view
SDK's README asks that of every view (`programs/crates/sdk/view/README.md`,
"never only in its snapshot"). So its closed panes' states end with the run and
the next start clears them, and a view that keeps unsent words in its state
alone loses them at a restart. A view built before level 95 was never asked:
what its closed pane left is kept sealed as well, until a pane starts from it.
Without a key store it lies there as it was.

A closed pane's view that goes on leaves its state once it is done, and that state goes
by when its pane closed: it counts until another pane closes at that place, or one
starts from what this one left, so it brings back neither older words nor ones another
pane has (`Close`). A pane opened there meanwhile starts without it, since it says that
what the view is at is under way, which is so of that view alone: two would send one
post. It finds what was written in the view's own store, and not where the page was
scrolled to. Only a view from before level 95, whose state is the one copy of what was
written, leaves it as its pane closes as well (`Mounted::leaves_meanwhile`).

### When a screen or the app itself stops

A screen that stopped says so in its place (`crates/host/src/runtime/seat/standin.rs`), and a
run of the app that ended badly is asked about once, as the next one starts
(`crates/host/src/crash/last_time.rs`). What a person does about either is one card
(`crates/host/src/crash/asking.rs`). It copies all the app knows of the stop, for whomever they
choose to show it to. Where the fault lies in what this app's publisher builds, the app itself
or a program under `PROGRAMS` whose code names its commit, the card also shows the report
that would go to them, and sends that very text to `REPORTS` once the person presses Send
report over it. A network's own program is only copied, since the publisher could not mend it.

What became of each crash's report is known in one place (`crates/host/src/crash/sendings.rs`),
which every pane and window asks, so a crash is asked about until it was sent and no longer. Two
stops are the same crash where the same builds of the app and the program stopped at the same
place in the same way. A refused drawing goes by its reason alone: its place counts the rows
above it, so the same fault stands elsewhere in the next list. The device keeps this in
`sent.json`, beside how a run ended, for the build of the app that runs, so a newer app or
program is asked about anew. Where the report did not go, it stays on the screen with one button
that sends it again. Where no answer came it may have arrived all the same, so it then says
`"again": true`, which the person reads in the text too, and the crash is counted once. One that
never left, as on a device that is offline, goes as it was. The tabs of a browser share
`sent.json`: each changes it by its own sending alone, and a press whose text another tab's
sending has made old shows the new one and sends nothing yet.

That press is the one way out: nothing else in the app asks anything of that address, no setting
sends by itself, and a report that is closed is gone (`crates/host/src/crash/tests.rs` holds
it). A report is numbers and words out of short lists: the build, the kind of device, the
program with the commit and digest of its code, the kind of stop and its place in the source.
When a drawing is refused and the screen stops, the frame checks keep a fixed reason and, if
known, the child indices of the node they refused. The report shows these instead of a source
line and stack. Node IDs, keys, screen contents and the local error stay on the device. A
patch refused during tree merge only asks for a fresh frame; it does not open a report.
A panic's message stays in what is copied, because it can quote what the person was writing,
and so does the network's id. The network hears nothing of it, since whoever runs it cannot
mend the app.

How a run ended lies on the device alone. The panic hook writes the first panic down
(`crash::panicked`), and an orderly quit takes it away again (`crash::quit`), as the desktop
can outlive a panic of a task in the background. A Mac app that ended without one, inside
Chromium for instance, left no word of its own, so each run writes down its process and build,
and the next one looks for macOS's report of just that (`crates/own-trace`). macOS may still be
writing it as the app is opened again, so every start looks until the report is there or
another run ended that way.

## Updates

An installed app replaces itself, so what one release leaves behind another
reads: a mistake here is one no later release can reach to repair. The
machine is `crates/updater`, whose `step` is a pure function, and
`src/update/` performs what it decides. `src/update/boot.rs`, at the very top
of `main`, flips to a staged release, goes back from one that failed and runs
the release that should run. `src/update/channel.rs` checks the chosen channel
at once and hourly while the app runs, and downloads, verifies, tries out and
stages the next release for the next start. `src/update/command.rs` is the
same from a shell. `src/update/install.rs` lays down a clean install. They
share only what is on disk.

- **Every step that can fail has an event that says so**, and the machine goes
  on from the release that runs. A phase that cannot be written was not
  entered. A state that names no release, or another than the install path
  does, is rebuilt from the install: only that can say what is installed.
  Whatever stops the updater, Settings › Updates says why.
- **`state.json` only grows.** Around a switch one release writes it and
  another reads it, forward and, on a rollback, back. The tests of
  `crates/updater/src/state.rs` hold today's code to what the first release
  wrote, and the first release to what today's writes.
- **A release is trusted by its signature and its sequence**, never by where
  it was served from. The key is the last of a chain of signed handovers that
  each channel file carries whole (`crates/updater/src/keys.rs`,
  `ops/signer/README.md`), so an install that missed releases still reaches
  it. A sequence is the built commit's time, one order for both channels. The
  pin takes it as the flip lands and never goes lower: neither another channel
  nor a rollback brings an older release, and one rolled back from is not
  downloaded again.
- **A release is staged once it answered `--version` here**, and kept once a
  start of it came up: its first window drew or, at login, where none opens,
  it started without one. The next start goes back from one that did not.
- **Nothing is given up because time passed.** The updater waits for whichever
  comes first of the person, its one job and the next check due. A choice or a
  check due drops the job that runs, so a silent server holds up nobody.
  "Update now" asks on the channel it was pressed on, and only an answered
  check spends it.
- **One process updates one install.** The updater is on only in the installed
  copy (`Layout::owns`), and of its processes in the one that holds `lock`. A
  bare binary, `cargo run` and a copy in a folder this user cannot write
  leave everything as it is. `ducktape-app update` is that one process where no
  copy runs, but refuses in a phase that only a start settles: the machine takes
  a `Tick` for word that the app came up. Where a copy runs, the command says
  what it asks over the profile's socket, and that copy's updater takes it as it
  takes a press in Settings.
- **On macOS a release is the whole `Ducktape.app`.** The folder the bundle
  runs from holds the install when this user can write it, since an account
  that is not an administrator cannot write `/Applications`. The digest of the
  installed program tells which side a swap landed on, and whether a bundle
  was dragged over the install, which the next start adopts. A flipped release
  starts as a new launch, never by `exec`, because an `exec`ed image is judged
  by the bundle its process was launched as; a `duck://` link that started
  the flipping process goes with it. The installed bundle is the only one
  LaunchServices knows: Spotlight skips `releases.noindex`, a swap registers
  the bundle now in place, and a bundle is unregistered before it is removed.

```text
Linux  (<data> = $XDG_DATA_HOME, else ~/.local/share):
  <data>/ducktape/releases/<sha>/ducktape-app
  <data>/ducktape/releases/<sha>.partial        a resumable download
  <data>/ducktape/current  -> releases/<sha>    the install path, flipped by rename(2)
  <data>/ducktape/previous -> releases/<sha>
  <data>/applications/dev.ducktape.app.desktop  Exec= current/ducktape-app
macOS  (<install> = $DUCKTAPE_INSTALL_DIR, else the folder Ducktape.app runs
        from when this user can write it, else /Applications):
  <install>/Ducktape.app                        the release that runs, whole
  <updates>/releases.noindex/<sha>/Ducktape.app previous and staged releases
  <updates>/releases.noindex/<sha>.partial
  <updates>/previous -> releases.noindex/<sha>
  <updates>/swap.json                           where a swapped-out bundle has to be parked from
  <updates>/executables.json                    each staged release's program digest
both   (<updates> = <config>/ducktape/updates, the app's config dir):
  <updates>/state.json                          the machine's phase
  <updates>/channel                             the channel picked (stable when absent)
  <updates>/automatic                           `off` when updating automatically is off
  <updates>/lock                                held by the install's one updater
  <updates>/seen.json                           the highest sequence each channel has shown
  <updates>/keys/handovers.json                 the handovers this install walked
```

## Time

The doctrine's rule holds: no state or logic reacts to time, and motion runs
only as gpui animation, which moves no state. orthory made one exception
(page 1797461594, blocks 43 and 44): a clock the screen or a connection
itself needs is allowed, such as a notice taken down after its time (in
`crates/host/src/session/toast.rs`: `SHOWN_FOR` for something done,
`time_to_read` for what failed, eddy, QA 7725), the wait before a live
connection tries again, the periodic check for an app update, and a view's own
clock through `clock.ticks`. Each belongs to the entity whose value it moves
and ends with it. A live feed, a call's track and a device that were lost are
opened again on an event: another connection, a new block, a track announced or
let go, a device that came or went.

He made a second one (#engineering 20948): a node heard again after a minute or
more of silence has the views start over, each as it is seen (What failed, above). The time is read
once, as the node is heard, from the wall clock, which goes on while a computer
sleeps (`VIEWS_START_OVER_AFTER_SECONDS` in `crates/host/src/session/node.rs`).
No clock waits for it, so a node that stays silent changes nothing.

Nothing else may be decided by elapsed time. A busy mark, a snapshot, a
retry, a debounce or a threshold changes on the event that causes it, never
because time passed. A loop that belongs to someone else (Chromium's, in
`crates/web`) is waited on through what it waits on itself, never turned on
a clock.

`tools/clocks.txt` holds every clock in this repository's own code, each with
why it is one.
`tools/clock-gate.sh` compares it with the code on every change: a clock that
came or went fails until the file says so. It reads text, so it sees an age
only where the comparison holds the clock itself (`now`, `age`, `elapsed`,
`duration_since`); one kept under another name and compared later is for the
review to find.
