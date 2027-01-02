# app

The app that people open a [Ducktape](https://github.com/ducktape-industries/ducktape) network with, on a
computer, on a phone or in a browser. Changes are made on Ducktape's own forge. The copy on GitHub follows
its `main` and takes no pull requests or issues.

It is a blind host: it reaches a node, reads the
roster of programs that node runs, fetches each program's view out of its
code blob and draws it. The app knows no program by name. Every screen
inside its chrome is a wasm view a program ships; the app's own screens are
two — reach a node, unlock a key.

```bash
# a node (ducktape-industries/ducktape, rev b5f164664) is a
# separate process this app talks to over /v1; run one, then:
cargo run -p ducktape-app
DUCKTAPE_RPC=http://127.0.0.1:8844 cargo run -p ducktape-app   # skip the connect screen
DUCKTAPE_VIEWS_DIR=/path/to/views cargo run -p ducktape-app     # a view developer's override
```

## App zoom

Cmd or Ctrl with +, - and 0 change the text size of Settings, for every window,
and it is kept. A window's ⋯ menu gives that window a size of its own
(`src/shell/text_size.rs`).
The view host applies that scale to typography, line-height, absolute spacing
and control dimensions together. Relative dimensions and auto layout keep their
meaning. Changing zoom also remeasures retained variable-height list rows.
The desktop draws each window whole at the text size chosen for every window
(`Window::set_zoom`), its own screens and the view alike, so there the view
host applies only what a view's own size differs from it by. `docs/ax.md` §3.1
says what gives way where little is left to lay out in.

## Lists

A view's `list` sends the host the rows it lowered, and the host's List node
(`crates/host/src/render/variable_list.rs`) owns their heights. It takes the
rows as a frame arrives, never on a draw. When it holds every row (the view
lowered them all, as a page does), each frame lays out the rows in view, then
measures the next rows not measured yet until they fill one view's height, and
asks for the next frame while any is left. So a few frames after a page opens
its reach and scrollbar are the sum of every row's real height, and no frame
lays out more than its view and one view ahead: opening, resizing or zooming a
long page never lays the whole page out at once. A new width or zoom measures
every row again the same way, each counting at its last height until its turn,
and a row that changes is measured again alone. A list drawn as tall as its rows
is as tall as each frame has them, also while one of them eases open or shut.
Holding a window of rows (a room's history), it asks the view for a
row it lacks, and scrolls as far as the rows it has measured reach.

The host reads which rows are visible as each layout finishes. On the next
frame it sends the view the latest layout's `ListScroll` if it changed. Rows
that arrived in between count only once the list has laid them out.

On touch screens the vertical scrollbar lies over the rows. If the list scrolls
sideways with its parent, the bar stays at the right edge of the part in view.
On desktop the bar has its own gutter beside the rows.

## Debug information

On a computer, turn on **Debug mode** in **Settings › About** and open **Memory** below it.
On the phone, turn on **Debug mode** in **Settings** to see each view's WASM
memory, CPU/tick cost, received and changed trees, host renders and
observed inputs. Agent chat messages show their recorded token usage separately.
Debug mode does not draw element borders or a HUD over hosted views.

Settings reads the existing host performance registry when it draws; it does not
schedule diagnostic redraws. Tree arrivals, changed data, host renders and input
activations are distinct observations, not proof that an input caused a render
or that a render was unnecessary. Counters accumulate while performance recording
is enabled, and survive toggling it off and on. Memory figures retain their own
ownership and units. Details are in [docs/perf/debug-mode.md](docs/perf/debug-mode.md).

## Capture view send timing

Fully quit the app, then launch it with both the capture switch and its debug
log target:

```sh
DUCKTAPE_SEND_TRACE=1 RUST_LOG=ducktape::send_trace=debug /Applications/Ducktape.app/Contents/MacOS/ducktape-app
```

On Linux, use the installed `ducktape-app` executable with the same environment.
The trace is in `~/Library/Logs/ducktape/app.log` on macOS and
`${XDG_STATE_HOME:-$HOME/.local/state}/ducktape/app.log` on Linux. An explicit
`XDG_STATE_HOME` overrides the macOS location too. The log is kept across launches in
`app.log` and the file before it, `app.previous.log`, each at most 64 MiB: a line that would take
`app.log` past that moves it to `app.previous.log` and begins a new one, so a capture longer than
the two files hold loses its oldest lines. The lines of this computer's halos are not there but in
`halo.log` and `halo.previous.log` beside it, kept and turned over the same way, a line of JSON per
event; the halo log's own window reads them, opened from Settings › Workspaces. What a program placed on
this computer logs is in neither: the halo keeps each program's lines apart, on this computer alone, and
hands them out only as the computer's owner lets it (core `docs/reference.md`, "The log of a placed
program"). Quit and relaunch without the
capture environment after recording the interaction: this opt-in trace writes
one line for each identified node painted and can produce a large log.

The `ducktape::send_trace` lines carry monotonic `elapsed_us`, the program and
view instance, and the view revision where available. `input_dispatch` records
only the input kind and handler route, never typed characters or field text.
`request` and `reply` link host method requests by `request_id`.
`carried` adds the submitted `frame_id` and whether the block that carried it
applied or refused it; `submission_in_doubt` is a write whose outcome the
network could not tell. Heads and
program-change replies carry their confirmed block `height` when decoded.
A `program.query` or `program.watch` request names its `program` and `ask`, the
index of its variant in that program's `Query` enum, and a `program.changes`
request names its `program`. Their replies carry the answer's size in `bytes`,
and a watch's says whether it `moved` (the node asked for a read in place of an
answer). Neither carries what was asked or answered.
Program-query and watch answers stay opaque, with no payload or message text
in the capture.

Each List node writes its own lines, named by the view and the list's
authored `path`. `list_created` is a list the host starts afresh, with its
count and the commands it opened with. `list_command` is each Reset, Splice,
Remeasure or scroll command applied, with the count and the top row
(`item_ix`, `offset_in_item`) before and after it. `list_count_mismatch` is a
view count that differs from the host's after the commands, which resets the
list; it names both counts and the previous revision. `list_scroll` is each
settled position reported to the view, and `list_request` each range of rows
the host asks for.

`node_painted` records the authored path of a node whose paint ran inside the
current clip, its view revision, its declared `style_opacity`, and boolean
accessibility states. It records paint, not hardware presentation or proof of
block inclusion. `style_opacity=None` means the node declares no opacity; it
is not a measurement of the final alpha after ancestor or interactive styles.
For a message view, compare the first painted row's path with the same path
when its pending appearance changes. The host assigns no message-specific
meaning to either row and logs no message text. Node paths are identifiers
provided by views; review the capture before sharing it.

## Install

Releases are published to `https://dl.ducktape.industries/app/`: one
channel file per channel (`stable.json` is `main` at each `stable` dispatch, the release, and
`development.json` is `main` at each push to it, so at each change that lands) naming each platform's archive by its sha256, size and url, all
under the release signature (`https://ducktape.industries/download/builds`, a page of landing, links each channel's
newest archives, and the newest released `ducktape` node binaries, by the
urls those files and the node's `release.signed.json` name). An installed app keeps itself up to date from the url
its channel names; Settings › Updates picks the channel. A network founded on this computer runs on a `ducktape` of its own, `bin/ducktape` in its workspace: the founding takes it from core's stable release, whichever channel the app is on, refuses one the release key did not sign, and keeps the signed file it came in beside it. It first has this computer's key store keep a key and forget it again, so a founding whose founder's key could not be kept says why before anything is downloaded. A node counts as running from when it answered; until then the app says that it is starting. The app exchanges its `ducktape` only for a node that failed, or that started and has yet to answer, as its person presses Update and start where the network says so or in Settings › Workspaces: for a later release than the one it came in and never an earlier (one that no signed file beside it accounts for is exchanged whatever it is), and the node then starts whether or not the newest was fetched, on the newest where it was. One that still hasn't answered by then is ended first, and one that answered is left to run. A network that runs is moved by no app. From then on the node runs with the app closed and moves by itself to each core its network votes for. Started while another program holds its port, it answers at a free one until its next start, and the app, left open or opened later, reaches it there. One that crashes is started again by its keeper, the process core starts it from, and one on a core from before keepers by the app, while the app runs or as it next opens. At launch the app starts each kept node before it asks any server anything, and gives its own `ducktape` to a workspace from before each had one, which its node runs from its next start; one that failed on the shared `ducktape` starts again on it. Where that is not fetched, Settings › Workspaces says why, and asks for it again each time it opens. Under a node that runs it says what became of the one port the node asked the home router for, which the node itself answers (core's `/v1/halo/door`); a node from before that route shows no such line. The same answer tells whether macOS keeps the devices at home from that node. Where it does, the page says so and where to allow it, with a button to the system's settings; a node that doesn't tell it yet shows no such notice. The page asks the node as it opens, and again each time the person comes back to the app's window while it stands open. The app runs no `ducktape` to get an answer. How a node on this computer is got, started, kept, watched, stopped and listed is core's code, the crate `node-home`, and the app and the `ducktape` command are two users of it: either does the whole of it without the other. An invite and a leave are signed here with the node's key, read through the same crate. A workspace's `ducktape` keeps its core until its network votes for another, so what `node-home` hands the node it starts is what core fa33b9b9, the first that follows votes by itself, takes. A change that needs a newer core even to found a network lands after core's stable release that has it, since each landing here is a development release that founds from the stable node. Each release workflow builds with its channel in `DUCKTAPE_CHANNEL`, and a build without one (a local `cargo build`) offers no node on this computer.

A node its person started without the app is theirs: one in the ducktape home itself (`~/.ducktape`), or in a folder `ducktape service install` has launchd or systemd run. While it runs the app leaves it alone. Core's `node-home` says how it stands: the network it holds, where it answers, whether a process keeps its folder, and what it last ended on. Where it is down and the network in hand is the one it answered for, the app says that and why, and offers Update and start. That press gives the folder the newest `ducktape`, keeps the address the node had, and links the folder under `~/.ducktape/nodes`, so from then on the app starts and stops the node as it does one it made. One that launchd or systemd keeps stays theirs: the app has them start and stop it, and neither opening nor quitting the app ends it. Where the newest cannot be had, the node stays as it was. Ending its network on this computer stops the node, takes it from launchd or systemd and lets go of it, and its folder stays.

The "Update automatically" switch in Settings › Updates (on unless turned off) stops the
app from updating itself: off,
the app still checks and says what is newer, but downloads and installs
nothing until you press Update now there. A release that does not answer its
self-check, or that cannot be put in place, is not installed: Updates says
why, the version that runs stays, and Update now tries it again. When the
updater itself cannot run, Updates says why too.
Updates shows the compressed archive's total download size for your platform
beside an available update and while downloading. This is not the installed
app's disk footprint or the bytes remaining on a resumed download.
For development, read `development.json` instead of `stable.json` below.

Default desktop builds and releases carry the web view (CEF), which draws web
pages and artifacts in place. A download a web page starts (never an artifact) saves to `~/Downloads`
(a taken name gets ` (1)` before its extension), shows its progress across the
foot of the page, and is shown in Finder once saved. Chromium’s normal GPU selection is enabled; the
embedded page still reaches GPUI through an off-screen pixel buffer.

An artifact is an HTML page at a `duck://` address, and the program that keeps it shows it: a card in a
message names the file and its program, and its press opens the link in that program's own view, which places
the page (`Node::Artifact`). A page whose style gives it a share of its room (`h_full`, `min_h_full`) takes
that room and scrolls by itself; any other is as tall as what it holds. The app keeps what only it can do:
it confines the page and hands it the bytes. A browser's shell frames a page that takes its room, and a phone
opens a page over the whole screen; there, and where a page in a browser takes no room, the piece is the card.
No program's view opens a blob, so a blob's card opens its page itself: over the whole window where the shell has
a sheet for one, and where the card stands where it has none.
Ordinary web nodes remain inline. A build without the web view, such as the one a browser runs, draws a web
node as a link to its address; a page its view wrote itself or serves opens nowhere else, so there a line
says that the app shows it (`crates/host/src/render/web.rs`).

What a page's address names is a file, a blob, or a file inside a
zip a file holds, read where it lies (`duck://<chain>/files/<path>/site.zip/index.html`,
and a link ending in a folder, `site.zip/`, reads that folder's `index.html`), so a
site exported as a zip runs as posted. No program and no program's types are built in: the host asks the
program the link names which blobs hold what stands there, by the query `link_contents`
(programs `crates/sdk/store/src/contents.rs`) and through the interface that program's code carries, then reads
those blobs, each checked by its own id. A program gives its links' contents when its code declares that query,
judged once per code as the roster is read (`runtime::artifact::gives_contents`). A files program from before it
is read by its own `stat` and `read` (`runtime/kernel/node/artifact/older.rs`), so an app that updates itself
loses no page of a network that has not updated its programs. A blob
is read through the program the network binds to its blobs role. Where an artifact's own page answers
anything but 200 (its file removed, a zip with no such member), its room says that it could not be opened, as a
blob says wherever it stands, or its card stays where it takes no room, and the page comes back when its file does.

**macOS (Apple silicon).** Needs `jq`. The archive is `Ducktape.app`, with
CEF's framework and its helper apps in `Contents/Frameworks/` and the desktop's
widgets in `Contents/PlugIns/Widgets.appex` (macOS 14 on), all
Developer ID signed and notarized, with a Developer ID provisioning profile
embedded in the app and another in its widgets: each authorizes an application
identifier and keychain access groups, which a key locked by Touch ID needs (macOS
keeps those in the data protection keychain). The app and its widgets share one
group, `<team>.industries.ducktape.mobile.wake`, for what the widgets read a network
with; the device key's is the app's alone. Its bundle identifier is the iPhone app's,
`industries.ducktape.mobile`, so macOS takes the two for one app and shows a
notice once, from the Mac app, instead of also mirroring the iPhone's copy;
its keychain access group stays `<team>.dev.ducktape.app`, where the device
key is kept. At its first start from a folder you can write, `/Applications`
or one of your own, it adopts itself as the install the updater owns, and it
updates itself there. A Mac account that is not an administrator cannot write
`/Applications`: keep `Ducktape.app` in the Applications folder of your home
folder instead.

```bash
artifact=$(curl -fsS https://dl.ducktape.industries/app/stable.json \
  | jq -r .manifest | jq -c '.artifacts["macos-aarch64"]')
curl -fLo /tmp/ducktape.tar.gz "$(jq -r '.url // "https://dl.ducktape.industries/app/Ducktape-\(.sha256)-macos-aarch64.tar.gz"' <<<"$artifact")"
echo "$(jq -r .sha256 <<<"$artifact")  /tmp/ducktape.tar.gz" | shasum -a 256 -c
tar xzf /tmp/ducktape.tar.gz -C /Applications
open /Applications/Ducktape.app
```

From a browser, open `https://ducktape.industries/download/builds`, which
links the newest stable and development archives with each one's sha256, and
download the Mac one. Open it, drag `Ducktape.app` to
`/Applications` (or a folder of yours, see above), and since a browser download is quarantined, run
`xattr -dr com.apple.quarantine /Applications/Ducktape.app` once.

**Linux (x86_64).** Needs `jq`, and at runtime `libxcb1`,
`libxkbcommon-x11-0`, ALSA's library for the microphone and speakers
(`libasound2`; `libasound2t64` from Ubuntu 24.04 on), a Vulkan driver
(`libvulkan1` and `mesa-vulkan-drivers` on Ubuntu), and the libraries CEF
loads: `libnss3 libnspr4 libatk1.0-0 libatk-bridge2.0-0 libatspi2.0-0
libcups2 libdbus-1-3 libgbm1 libpango-1.0-0 libcairo2 libglib2.0-0
libxcomposite1 libxdamage1 libxext6 libxfixes3 libxrandr2` (Ubuntu 24.04
names some of these with `t64`). `ducktape-app install` puts the binary and
CEF's files under `~/.local/share/ducktape/` and registers a desktop entry;
the extracted copy can be deleted after.

On Linux the web view runs in Chromium's sandbox where your system lets a
program make namespaces of its own (most do), which needs no root. Some, such as
Ubuntu from 24.04, refuse it, and Chromium itself refuses it to an app run as
root. There a page's renderer runs with **your user's rights**, so a flaw in Chromium that a page exploits can read and write what you
can, and the page says so across its foot until you press OK. A web page's own
requests and frames reach any https site, and simple POSTs get through even
where CORS blocks reading the answers. An artifact (a page from `duck://`) is
fenced off this machine and private networks: the app cancels every request
the artifact, a frame in it or a worker it starts makes (fetch, images,
scripts, frames, redirects) to `localhost`, a name under it, or an
address IANA's special-purpose registries mark as not globally reachable
(loopback, the RFC 1918 and RFC 6598 private ranges, link-local, unique-local,
documentation and reserved blocks). A WebSocket never reaches the app's
request fence, Chromium's own local network check lets a `wss:` to this machine
reach its TLS handshake, and a web page nested in an artifact would run under
its own policy, so an artifact's `Content-Security-Policy` lets it load
anything (fetch, WebSocket, EventSource, images, styles, fonts, media, frames,
workers) only from `duck:`, `data:` and `blob:` addresses, and scripts from
those and `https://cdnjs.cloudflare.com` alone, the one host Claude's own
artifacts load scripts from; it nests no `<object>` or `<embed>`: it reads its
network and nothing else. An artifact never navigates in place: a
link to another `duck://` page, or one you click to a public address, opens in
the app instead, and a script that sends it elsewhere without a click, or to an
address the fence names, is refused. Not
fenced: a script from cdnjs, should this machine's DNS answer that name with a
private address (CEF has no hook at the resolver); WebRTC, whose connections are not requests; a
`<link rel=preconnect>`, which opens a connection to the address it names and
sends a TLS hello there but no bytes the page chooses; a link on the page,
which Chromium may connect to ahead of a click, sending nothing; and a
`dns-prefetch`, which only sends a name to the system resolver. A root-owned setuid
`chrome-sandbox` placed beside the installed binary turns the sandbox on there
too. macOS runs every CEF child in its own sandbox.

```bash
artifact=$(curl -fsS https://dl.ducktape.industries/app/stable.json \
  | jq -r .manifest | jq -c '.artifacts["linux-x86_64"]')
curl -fLo /tmp/ducktape.tar.gz "$(jq -r '.url // "https://dl.ducktape.industries/app/Ducktape-\(.sha256)-linux-x86_64.tar.gz"' <<<"$artifact")"
echo "$(jq -r .sha256 <<<"$artifact")  /tmp/ducktape.tar.gz" | sha256sum -c
mkdir -p /tmp/ducktape && tar xzf /tmp/ducktape.tar.gz -C /tmp/ducktape
/tmp/ducktape/ducktape-app install
```

From a browser, `https://ducktape.industries/download/builds` links the
newest Linux archive of each channel.

## What the app does

- **First screen.** On a Mac or Linux computer, Start a workspace opens setup or resumes the one left on
  this computer. Join with an invite asks for the link. A workspace name, link or address also works directly
  below the choices. Both fields use the same session, and Enter opens the network through the same window
  owner as the button. On iPhone the choices lead to scanning or pasting, or to instructions for starting
  on a computer. On either device, recent networks come first. A browser takes only a node address; the
  desktop page can set up another computer's node. Setup calls the network a workspace, the node the
  computer running it and the founder key the person's account key. This includes the phone's directions,
  errors and resuming an unfinished setup. The protocol, names on disk and command flags don't change.
- **Connect.** A node URL. `/v1/status` answers the network the node serves
  and the contract it speaks; the app reads a node on any contract.
- **Roster → views.** The programs role supplies the roster and `Sections`
  metadata, the latter asked for only where a listed code is new to this device. Each connect reads the
  roster once: what changes next is asked first, then the list beside the roles, then what the listed codes
  need, and a block that comes meanwhile starts no second read (`RosterReads`). By default the app trusts the selected node and requests only
  `ducktape.view` body ranges (which carry a program's notifier, and what answers other programs, beside its view) in
  one streaming request, resuming a cut at its received offset: one zstd stream from a node
  that serves it, since views repeat one another, else plain bytes a proxy may code. What a view asks of a
  program by `blob.manifest` and `blob.section` is read in those parts too where the section index places
  it, so its icon is drawn without its code. The raw section cache is
  isolated by chain and node. Successful section bytes remain usable and
  shared in memory when that cache cannot keep them. Compiled views are
  keyed by actual view bytes.
  On the desktop a program no pane here ever opened is listed from its
  `ducktape.view.manifest` section alone, a few hundred bytes, and its view is
  read once a pane opens it; one opened before (`opened` in that network's
  record in `prefs.json`) gets its new code ahead. Two kinds are read whole either way:
  a view with its program's notifier beside it, since notices come whether or
  not it was opened, though one by one and after the views that panes wait for,
  and code packed before its manifest was lifted out. The
  phone starts every view as it connects, so it reads them all.
  The phone's join (once a web address is entered) and the page of the network in use (its Settings › Workspaces),
  and desktop Settings → Workspaces, offer **Verify everything**. It is saved per chain and node, off for a new node. When on,
  full framed blobs are hash-checked before sections are extracted; raw
  trusted sections never satisfy that read. Bare view blobs are always
  hash-checked in full. Changing the setting reloads the connection's views
  and notifiers. A program without a view stays off the rail. Section/range
  support must be active on the node; unavailable metadata is an error,
  not a silent full-program download in trust mode.
  What a node lists is kept beside its section cache (`backend/views/kept.rs`: the
  programs and their code, the id each code says it was written as, the roles, the
  renames, the section index), one record per chain and node. A network taken up again
  lists its programs from that before its node answers, and while it cannot be reached;
  the node's own list takes its place, and only a program whose code moved loads again.
  Beside it stands what each of those programs last said of its view, its manifest's
  text, or that it ships none (`runtime/faces.rs` owns it):
  the rail, Home and the sidebar's view draw every program by its name, icon, tint, group
  and order from the first frame, before any of its code is read. A program's face stays
  over a reconnect, another node and an update until the code it runs now has been read,
  and goes with the program; only a program this device never read waits for its name and icon.
  The code this device keeps (`backend/blobs/store.rs`: files in the cache folder, in a browser a
  database of its own), a program's sections, its whole blob and what a runner
  compiled out of it, stays while a network known here lists the program at that code,
  whatever its size, and goes by itself once none does (`backend/views/unused.rs`): each
  time a node's list is read anew, what that list replaced, what a network this device
  left had, and what was compiled out of a grammar the app no longer carries. A network that cannot be reached keeps
  the code it last listed, and one whose last list this device does not have keeps every
  program it has a folder for.
  A roster that can't be read, where none was kept either, is said once, where its
  programs would stand (the middle of the desk, the phone's Home), with its reason
  and **Try again**, and is read again at the next block; until one is, the panes
  that show a program are kept and not drawn. Once one was read, a later read that
  fails leaves the programs it listed.
- **Relay.** A view asks through the kernel contract (`crates/host/src/runtime/kernel.rs`),
  every method a type in `view_wire::methods`, written in the wire's own codec (MessagePack; a view
  built below `BODIES_LEVEL` writes borsh, turned at the host's edge, and `host.methods` is borsh for
  every view), named `<capability>.<op>`:
  `program.query`/`op.submit`/`program.watch` `Call{target, body}` (`program.watch`: a standing
  query the node answers again with each block that moves it, until its end, which every view
  still holding it hears, however late it joined; one that could not be put to the node is put
  again at its next block), `program.changes <program>`,
  each of these follows beginning when its view is opened and ending when it is closed or a phone's
  app is behind another (a covered view goes on hearing and only its drawing rests, so it is current
  when it shows; once the connection was lost it hears again only as it is next seen,
  `Seat::is_to_be_current`; and what it plays or sends starts, changes and ends as if it were seen,
  `crates/host/src/render/placed.rs`; a camera, a microphone, a shared screen or a person's track that
  a frame puts elsewhere in the view under the id it had stays open and says there again how it is;
  one in a frame out of sight hears its news once it shows, unless
  it plays, sends or is in a voice call; what a person asked of a view goes on to its end though the
  view is out of sight or its pane closed, `Seat::is_unfinished`), and a view
  with standing queries alone being sent no key,
  `op.bulk` (several ops signed as one `$bulk` frame that lands whole or not at all; each step is
  asked as `op.submit` asks it, and the steps that ask share one card), `op.farewell` (the one op a
  view leaves to be sent as it goes: its pane or window closed, the view stopped, the app quit;
  code that replaces the view's takes it over; one the person would confirm is refused. It goes
  only under the key it was left under, and stands on the device until it went: where the app crashed,
  was killed or quit before it did, the next run says it as it reaches the network with that key; `crates/host/src/runtime/kernel/node/outbox/farewell.rs`),
  `op.out` (whether nothing is left to ask the person about a write this view sent, answered once that is
  so, or `false` once the write ended before it, as one they declined does: a view says that it is doing
  something only from there on),
  `op.submit` itself asking
  the person first in two cases (`runtime/consent.rs`), on a card in the window the asking view
  stands in, whichever is in front (`Windows::sync_consent`), or in a dialog's window of its own where
  that one floats and so cannot hold the card (`Windows::consent_window`, which keeps it above where
  the float is kept above). No window of the app's lies over the one that asks while that is in front
  (`Windows::keep_questions_in_sight`), and a press where the hand already rested as
  the card came up is no yes (`runtime/consent/card.rs`; both AX-141):
  the program it goes to says the op takes
  something away (its `ducktape.warning` section, whose words the card shows; an identity that
  ships none is asked about before each of its ops), or a view whose
  program fills no office writes to an office's, a role that the network's `programs` says is one
  (`Query::Filled`; for a `programs` from before that query, each role `Query::Roles` answers; but not for identity's ops on that view's own device
  entry, nor for its `Block` that blocks someone; the one that hears them again is asked). Such an op on another
  program's device entry is refused and nobody is asked, whichever program the view is of, since its key there would read
  what that program keeps encrypted. `op.put` asks nothing, as the host builds that op itself. A card says what
  changes in the words of the program the op goes to, asked of it as the card is made (the `confirming` trait,
  `crates/host/src/runtime/kernel/confirming.rs`), or by that program's description of the op where it has none,
  and folds the ids, the hashes and the sizes under Exact values. A press of several ops that land together is one
  thing to the person: the card doesn't say that they do, and what its head and body tell whole stands in no row again,
  while every other op keeps its row (`told_above` in `runtime/consent/words.rs`). A warning says whose words it is in
  only where that program fills no office. It calls an app by the name its view gives
  itself, with its id beside it unless that is a plain name known to be no other app's here
  (`crates/host/src/runtime/consent/apps.rs`). It calls an
  account, and what a program keeps (a room, a policy), as the program that keeps it calls it now, asked by its
  `link_previews` (`crates/host/src/runtime/kernel/labels.rs`), or as the op alone says where it answers nothing.
  For a public key in the warning or the description, it asks the identity role whose key it is (`Who`).
  If that role identifies a computer, its current name follows the fingerprint. Otherwise the fingerprint stands alone.
  Only the person's own no is refused `consent_refused`; an op they could not be asked about, since another
  card of that view waits or there is no window to ask in, is refused `not_asked`.
  A view asks on a press or a key of its person that is at most 5 seconds old and asks once; the time the first `op.put` of
  that press took isn't counted, since the op after it names what went up (`Press`, `crates/host/src/runtime/view.rs`).
  A `Screen` piece spends a press to open, even in place of a camera. For each opening the person
  picks what to share in the system picker, or, on X11 and a Mac without a picker, the app asks
  before sharing the whole screen (`crates/av/README.md`). It keeps no screen permission.
  `clipboard.write` and `clipboard.image` spend one press to copy text or a picture. For `clipboard.read`
  and `clipboard.files`, only a Paste to the focused view counts. The key carries its own clipboard item,
  even while it waits behind a key the view is answering. A key that waited goes to what has the focus by
  then, and its paste goes with it. A field takes it as text unless the view claims the key. The view can
  take that item once in the turn that delivers the key. It never gets to read the clipboard as it stands
  later.
  Then `program.describe`,
  `chain.status`/`ask`/`block`/`blocks`/`heads`, `invite.create` (only an office's own view, on a fresh press.
  This computer's validator signs one full-node invite only after the person approves the program,
  network, validator and lifetime on the app's card. This neither invites a device nor registers its owner),
  `invite.device` (with feature `reach`: a link that opens this app with a fresh invite secret for one more
  device, and needs no server: the network's own link where any device finds the network by it, else `duck://#` and
  the letters of the access info this node signs now, or of the one held where it gives none. The view draws it as a QR code or copies it,
  and registers the secret's key with identity `Invite`),
  `blob.get` (a blob's body, kept on disk by its id once read, or once put from here), `blob.manifest`, `blob.section` (one custom section of a blob), each read through the host's blob store, `blob.unseal` (the blobs of a file put sealed, by the key that sealed it: from then on the host opens each for that view's program alone wherever a view of it names one, in a picture, a video, a sound, a save, a preview or a read, while the disk keeps it sealed, `crates/host/src/runtime/unseal.rs`; `op.put` seals a picked file the same way as it goes up), `link.visit` (a link opened where the view stands, in a pane beside it, or in a window of its own; a desktop link from elsewhere or asked for beside the view brings an open item to the front rather than duplicating it; a pane is a window too in the headless layout, and on a phone goes over the view; wherever it was to open, a program whose view is in a live room takes it in that view, since a second one would take the call from the first; an email address, `mailto:` and nothing after it, opens an empty letter in the device's own mail app), `link.catch` (an `https://` page opened in the system browser at a press, answered with the whole address of the one request it makes back to a loopback port on this computer; the desktop only, host feature `catch`, `crates/host/src/browser.rs`; one catch per port: a newer one refuses the older, and a view's catches end with it), `link.page` (what an `https://` page says of itself in its Open Graph tags: its title, its description and its picture, drawn anew as a JPEG, read by this device (`crates/page-reader`) as any visitor's; only an address the person typed or pasted in that view, whole and once, given at a click, at Enter or by the paste key, so that no view sends what it read off in an address of its own making (`crates/host/src/runtime/by_hand.rs`); the desktop and the phone, host feature `page-reader`), `link.read` (what a `duck://` file or blob holds, a range at a time, off the node its chain names), `host.widget` (a tree
  command), `live.*` (`publish`/`send`/`subscribe`/`tracks`: a view's live
  tracks through the node's relay, off consensus, on one QUIC or websocket
  session per connection, `crates/host/src/backend/live.rs`), `lane.call` and `lane.follow` (what
  another node answers, or goes on saying, on a halo lane of the view's own program, and for the
  second on one another program shares, heard straight from that computer once this device is linked to it:
  `crates/host/src/runtime/kernel/node/lane.rs`), and the app's own
  (`host.*`, `clock.ticks`, `clipboard.*`, `notify.*`, `store.*`), with
  `host.random`, `host.share_text` (one plain string for the system share sheet, on a fresh press
  or key in that open view; listed only where the OS offers it, today on iOS),
  `spotlight.found` (what every network found for the text typed in Spotlight, or,
  marked `earlier` until it answers that text, for the one before it; told only to the view that
  lays it out; ARCHITECTURE.md, What lays Spotlight out), `spotlight.ask` (whom the person can ask
  there and where their question stands, never what they type; told to the view that lays it out),
  `slot.typed` and `slot.found` (the text typed in Spotlight and those asked beside it, and what a
  network's own finder found for each),
  `slot.askable`, `slot.questions`, `slot.send` and `slot.done` (whom the person can ask
  there, what they ask, the ops each takes, and how it ended), `notify.filed` and
  `notify.unfiled` (a finished notice, and one taken back), all of them that network's `sidebar`
  program's notifier alone, `host.locale` (the reader's languages, for a notifier), `host.pages` (the app's own pages by name, for `host.show` to bring up at a
  press), `device.ask` and `device.wait` (what the code of another program answers on this device, by its
  name or the role it fills), `device.asks`, `device.answer` and `device.confirm` (whoever is asked: the
  part of a view's module that answers alone), `device.sign` (a program's own ops with nobody looking, for the
  programs that hand a person's keys out; ARCHITECTURE.md), and `voice.open`/
  `voice.seal`/`voice.accept`/`voice.send`/`voice.mute`/`voice.output` (with feature `call`: a
  WebRTC voice call on the app's one voice I/O, Opus both ways and one text data channel, its
  offer and answer relayed by the view's program; a call that names no device leaves the app's
  calls on the ones they are on; `voice.output` moves them all to another
  speaker `microphone.devices` lists, such as an iPhone's earpiece; `voice.seal` seals the call's offer to the node its
  program runs on and `voice.accept` opens the answer with the call's one-time key
  (`crates/host/src/runtime/kernel/voice_seal.rs`); `crates/host/src/runtime/kernel/voice.rs` over
  `crates/voice-call`), `voice.lend`/`voice.join` (natively: a view lends a room of its own to
  one call a view of the program it names joins, which hears the room's tracks the lend names
  mixed, speaks on the lent track and the speaker, and is told who is here and who speaks at
  how much input audio it had sent; the joining view publishes the further tracks the lend
  names itself, stamped as the lender's room, and no other track of it;
  `crates/host/src/runtime/kernel/voice_room.rs`), and
  `store.secret_get`/`store.secret_set` (a view's secrets in the OS key
  store, one item each under its network, key, program and name, never in
  its store file, and carried along when this device changes its signing key
  or the program its name: `crates/host/src/runtime/secret.rs` over each shell's
  `contract::Secrets`; the desktop's Secret Service or keychain item, or a
  file only this user reads with `DUCKTAPE_DEVICE_KEY_STORE=file`; the
  iPhone's Keychain item, this device only; a host with none refuses
  `no_secret_store`). A view
  reaches only the capabilities its manifest declares. A view instance
  belongs to the key it was seated with: when the seated key moves to
  another, or the session locks, every view, notifier and part that answers
  other programs on that network starts again fresh, with nothing carried, so no socket, request or
  memory of one key's runs on under the next (`seat.rs` `Mounted::rekey`). The app forwards the
  bytes to the program the view names and signs writes with the seated key;
  it never reads a payload.
- **Sign in.** The key file under `$DUCKTAPE_USER_KEY`, else the network's
  active wallet under the one directory of `<ducktape home>/remotes/` its
  chain is marked in (`noded_client::keyring`). A write is a frame
  anchored at a recent block and salted with a random number, so the node runs
  it once and only while that block is recent. Where this device knows which
  computers run the network, the block is one they finalized, so what is signed
  at a node that only goes by the network's name counts nowhere else
  (`crates/noded-client/src/known_by.rs`); else it is the tip `/v1/status`
  reports. Opening a
  key is a sign-in and goes through Unlock. An open key this device moves to
  another of its own (`crates/host/src/backend/upgrade.rs`) is none: the
  screen, the call in flight and the recovery words shown stay, a founding
  under way goes on, and recovery words join the account once the move has
  ended, as the kind of key the device keeps
  (`crates/host/src/session/account.rs`).
- **Back an account up.** One page says why, and one press on it makes a
  recovery key and shows its words, this once; the app adds the key to the
  account behind them. It
  opens after an account is made where this device may lose its key, for a
  founder whose network is on another computer, from the account menu, and
  from the notice about an only key. Nothing is asked back, and the page can
  be passed by at any moment. The words show at the press, whether or not a
  node answers: this device keeps them among its secrets until the account
  holds their key, and tries again as the node answers until it does. Each
  phrase waits and is settled by itself, and a key the network turns down is
  told, since that paper opens nothing. The notice
  about an only key stands until then (`crates/host/src/session/account.rs`,
  `crates/host/src/backend/recovery.rs`). The words also open the account's old
  messages, and the account's own encryption key, which its devices left for them
  with the program in the role `mls`
  (`crates/host/src/backend/recovery/account_key.rs`). So on a network this device
  knows by an introducer's word alone, each key they open is used only if the note
  its own devices sealed with it names the computers that run the network. Where no
  key has such a note the person is asked to open an invite link first
  (`crates/host/src/backend/recovery/noted.rs`).

  **Coming back with the words.** On networks that know recovery keys, the
  app publishes the words’ sealing key before the words let the device in,
  even for the first key a terminal printed. Older words first put their
  ML-DSA-65 key on the account, as a guard if their Ed25519 key was one.
  The ML-DSA-65 key lets the new device in and stays on the account, so it
  can confirm taking the lost device off. Only then does the Ed25519 key
  take itself off. If the return stops, typing the same words again uses
  whichever keys the account already holds. On networks from before recovery
  keys, the words still let the device in first.

## Updating from the terminal

`ducktape-app update` does what Settings, Updates does, with no window:

- alone, it takes the newest release of the channel now, as "Update now" does;
- `--channel stable|development` moves to that channel and checks it at once,
  and changes nothing where the app follows it already;
- `--automatic on|off` switches updating by itself and checks the channel at
  once;
- `--status` says how updates stand and asks for nothing. With Ducktape closed
  it does not know what an earlier check found, and says so.

While Ducktape runs, the command says what it asks to that copy over the
profile's socket and answers at once; `--status` then says how far it is.
Where none runs, the command does the work itself and answers once it is done.
Either way a release that is ready takes over at the next start, and one that
took over but has not come up yet is settled by a start of the app, never by
the command. It exits 0, 1 when it could not do what it was asked, and 2 when
the arguments are wrong. On macOS the binary is inside the bundle,
`/Applications/Ducktape.app/Contents/MacOS/ducktape-app`, not on PATH.

## Sending a transaction from the terminal

```bash
ducktape-app send <network> <program> <op>
```

This sends one transaction, signed with the key this device holds for the
network: the same key the app's own screens sign with. It opens no window.

- `<network>` is a network from the app's Recent list. A bare name
  (`duckpond`) goes to the node the app last used for that name, and signs
  for the chain that node runs now. A name with its founding time
  (`duckpond+1792250296000`) picks that one chain.
- `<program>` is the program's name on the chain (`identity`).
- `<op>` is the call, in one of three forms, told apart by how it starts:
  - JSON, starting with `{` (or `"` for an op with no fields), such as
    `{"remove_channel_meta": {"channel_id": "…", "key": "widget.pinned"}}`.
    The app reads the program's interface out of its code (the
    `ducktape.schema` section) and encodes the op through it: the same JSON
    `network_schema` and the ducktape CLI show, variants in snake_case and
    bytes as hex. An op that does not fit is refused naming where
    (`at op.remove_channel_meta: field key is missing`).
  - hex: the op's borsh bytes as hex digits of even length, `0x` allowed.
  - base64: the op's borsh bytes, standard or URL-safe, padding optional.
  Digits that read both as hex and as base64 are hex.

The key opens the way it does in the app. The OS may ask to unlock its key
store, or for Touch ID. A password-locked key from before keys moved into
the OS asks for its password on the terminal, without echo.

The command signs the frame on the newest block its node tells and sends it,
then waits for the block that carries it: on each block after, it looks the
frame up, sends the same frame again while a block may still carry it, and
signs it anew once none can, so a lost answer or a dropped connection costs
nothing. It prints the frame's id, the block height, and `applied` with any
output as hex, or `refused <code>: <sentence>`. It exits 0 when the call
applied, 1 when it was refused, and 2 when the arguments are wrong. When the network is not in the Recent list, its node
does not answer, or this device holds no key for the chain it runs, the
command also lists the networks it can send to.

## Sessions outside the app: the gateway

A session on this device, such as Claude Code, Codex or aside, reaches the
running app over its profile's gateway socket, a unix socket beside the
profile socket that only this user can open. It opens and manages the
app's windows, finds by name what the person can see on their networks and
runs Spotlight's rows, and nothing else: it reads nothing further and signs
nothing. An agent that acts on a network connects to that
network as an account of its own, which the person approves once (programs'
connect program), never with a key this app holds.

Settings, Outside sessions shows the socket and the instructions to paste to
the agent, each with Copy, written by the gateway from the one route table it dispatches by
(`src/gateway/routes.rs`). From a shell,
`ducktape-app gateway` prints the socket; on macOS the binary is inside the
bundle, `/Applications/Ducktape.app/Contents/MacOS/ducktape-app`, not on PATH.

```bash
socket=$(ducktape-app gateway)
curl --unix-socket "$socket" -X POST http://app/v1/grant \
  -d '{"session": "Claude Code · ~/work"}'
curl --unix-socket "$socket" -H "Authorization: Bearer $token" http://app/v1/windows
```

No socket means the app is not running under that profile; the connection
fails at once.

- `POST /v1/grant {session}`: the app shows a card with the session and the
  one right a grant gives, App windows. It is the only request that needs no
  token. The request waits until the person answers: Allow gives `{token}`,
  Cancel gives `denied`. A grant lasts until it is revoked, under Settings,
  Outside sessions, or by the session with `DELETE /v1/grant`. The grants
  are kept in the profile's config directory; a kept grant holding any field
  beyond its id, session and token hash reads as no grant, and that session
  asks again.
- App verbs: `POST /v1/open {link, as}` (`as` is `desk`, the
  default, `window` or `pane`), `GET /v1/windows`, `POST /v1/windows/focus
  {window}`, `POST /v1/windows/close {window}`, `GET /v1/actions?query=`
  (Spotlight's rows across the networks this device knows, those a query fits
  with the best fit first, and otherwise as they are offered, each network's
  before the app's own, whichever view lays Spotlight out for the person. A
  query is asked of each connected network's own finder, apart from what the
  person types there, and answered once all of them have; what a finder found
  by name is listed, and what only says the words, a message or a page's text,
  is not. `missed` names the networks not looked through whole, one that is not
  connected or has no finder among them, where a thing not listed may still
  be; each row with
  its `network` as Spotlight names it, null for a row of the whole app such
  as Settings, its fixed `key`, and the `inputs` it asks, each `{name, about}`),
  `POST /v1/actions/run {network, key, values}` (`network` is required, null
  for a row of the whole app; `values` names a text for each input, and a row
  that asks no inputs refuses any value; a link to something on that network is
  a key whether or not it is listed, and running it opens it). Among the
  rows are the actions a screen open on this device offers for the person's own
  screen, such as starring a row of their Desk (view-wire `host.acts`); such a
  run answers once the screen says it is done: `{ran: true, outcome: "done", said}`,
  `{ran: false, outcome: "refused", said}`, `{ran: false, outcome: "cancelled"}`,
  or `{ran: null, outcome: "unconfirmed"}` when the screen, its connection or the
  account went away first. Such an action is found only under the network whose
  screen offered it, and only a view in a pane offers one. A fact a program keeps is never changed this way: an
  agent sends that program's op as its own account. Dialogs are never listed,
  focused or closed.
- Lists take `limit` (20 if omitted) and `after`, and answer `next`.

A failure is `{error, sentence}`: `no_grant`, `denied`, `no_route`,
`no_such_window`, `no_such_action`, `closing` or `malformed`.

## Layout

New to the code? Start with [ARCHITECTURE.md](ARCHITECTURE.md): the app's
boundary contracts (what crosses between a view and the app, the other
seams, the entity graph) and the rule for clocks. Inside a component the
code is the map: each module opens with a header saying what it owns, and
the table below says where it lives. [docs/ax.md](docs/ax.md) is the rules a
screen is held to so that a keyboard and a screen reader can use it, and
[docs/perf/](docs/perf/README.md) what the app measures about itself.
[docs/moves.md](docs/moves.md) lists what a build still carries over from an
earlier one, and when each can go.

| Path | What |
|---|---|
| `crates/noded-client` | a client of the node's `/v1`, whose messages and signed frame are core's `node-wire` and `abi` crates themselves, and the flows onto an account, and any program asked and sent ops in its own JSON (`crates/noded-client/src/programs.rs`); shared with the phone; its transport (`crates/noded-client/src/net/`) is reqwest and tokio-tungstenite in a process, where each answer is asked for in brotli and decoded as it streams (a browser decodes its own), its sockets on the TLS `crates/rt/src/tls.rs` decides, the page's fetch and WebSocket in a browser, tested there against `crates/noded-client/tests/web_node.py` (`crates/noded-client/src/net/web/tests.rs`); every follow of a node's programs and every reader of its heads shares one session of this process (`crates/noded-client/src/session.rs`), or a socket each where the node names no `session_follows`, and what is asked on a follow goes out right behind it, before the node has said that it took it; what the node last said of itself (its newest block, its network, who fills each role, what it serves) is kept there too, asked once for every client that needs it (`crates/noded-client/src/known.rs`), and every request goes over connections kept there for all clients of the node (HTTP/2 where it is offered), however long they rest; natively a socket ends once its own address is taken from this computer (`crates/rt/src/net.rs`), and all that stood to a node is opened anew after the computer slept; a read's pass goes in the `ducktape-read` header, or among the subprotocols of a browser's socket, which can set no header, and never in a URL, which a proxy logs; natively a base may also have a way, a stream the shell opens to the node in this process through `crates/reach` (`crates/noded-client/src/ways.rs`: the way carries the base from when its link stands and the node has answered over it until that link falls, however soon the address answers, and the session and the live session go on over whichever leads to the node then, as a read still unanswered and a socket still opening do, asked again there, while what may have been done already, a frame sent, an upload or a call on a lane, ends where it began; while it carries nothing, the first to answer `/v1/status` carries the base, the address only where its answer names the node key the held access info does, or, where an account holds the key this device links by, the network's first block, and the two race again once a request over the way fails, the address takes no connection, or a socket opens where the address carried (the session, before it asks what the node serves), ends or is dropped; a node of this computer stays at its address; a base with no address, `*.invalid`, is asked over its way alone; `Client::at` asks an address itself, whoever answers there, as founding does) |
| `crates/reach` | Unix only, behind host feature `reach` (the desktop on macOS and Linux, the iPhone): this device as a halo endpoint, one per node it tends, introduced to the node by a coordinator its signed access info names (`node_seal::reach`), with no relay, and dialing it before that where it said it is on the internet (`Node::at`), over two sockets, one for IPv4 and its door (core's `halo::door`) for a node with an address on IPv6; its lane table lists the one lane it opens, `ducktape/halo`, since a halo opens no other; each node's link is a way the client opens in this process, with no socket file, and is told of as it stands and falls, and `Reaching` says which step failed when none opens; a halo whose socket the system took back, or which the node turned down with another of this device's proofs left to say (its account's first, which the key seated on a network signs for each of its nodes, and another key anew once it is seated; then its invite's), is followed by another, as is one whose link no longer carries when the app comes back from the background or the computer from sleep (the link itself is asked, so one a call kept alive stays, and it goes once it is silent and the other is linked), and a proof or coordinators learned while linked leave the link; a device that moves to another network, as from Wi-Fi to LTE, or whose node falls silent on the link, as where a router between them started again and nobody was told, has the coordinators introduce it again at once, before its old link ends, and is `Seeking` until another holds or the old one is answered on again; the phone shows its link to the node in use, and what that node's router did, in two rows under the node in its Settings › Workspaces (`crates/phone/src/shell/direct.rs`), and the host keeps what the node last said of its door with the node's record for when no link stands (`crates/host/src/backend/door.rs`); what a view follows on another computer's lane (`lane.follow`) goes over a second halo on the same key, one per network, started when something is first asked that way (`crates/reach/src/computers.rs`): the first thing asked of a computer has the coordinators introduce it there with the account's proof, the node carries what is asked until that link holds, and what is asked once it ended, or none opened, has another introduced; one whose computer falls silent on it ends, and what was heard on it goes on through the node; an attempt at the node leaves those links alone, and another key seated, the app's coming back or the computer's waking ends them all; a network opened by its link is found and kept by `crates/reach/src/found.rs` (A network opened by its link, below) |
| `crates/rt` | the runtime where targets differ, the one place a runtime target cfg lives: `Fut`, `BoxStream`, `MaybeSend`, time (`sleep`, `timeout`, `Instant`), where a task runs (`task`: `spawn` on the I/O loop as a `Task`, `worker`, `blocking`, `blocking_on`; natively the `views-kernel` runtime, `handle`) and the process's own facts (`process`: its number, the local offset, pages, resident memory); with `tls`, natively, the TLS every client socket speaks (`crates/rt/src/tls.rs`: rustls on ring with the webpki roots, whatever providers rustls was built with); tested natively and in headless Chrome (`crates/rt/src/task/tests.rs`); std's own process number, clocks, threads and temporary folder panic in a page, which stops it for good, so `ops/web/clippy.toml` refuses them in all code built for one |
| `publisher.env`, `crates/publisher` | who publishes this app: where it looks for updates, the key a release is signed by, the page a passkey belongs to, the site whose links phones open, the introducer a network's link is looked up at, the Apple team, where a crash report goes and whose programs' crashes it takes, each written once in `publisher.env`; the crate hands them to the Rust code, and the release scripts and workflow read the file (Another publisher, below) |
| `crates/locale` | the app's own words in every language it speaks (`Tongue`, `Words`, `Phrase`, the packs' `sentences!`, and `Told`, a refusal of its own on an `io::Error`), below every crate that says something to a person, so that a sentence in one language does not compile; what a view's manifest shows (its name, its group, its places, what it makes) is a `Phrase` too, drawn in the reader's language and known, sorted and asked for by its English; `crates/locale/src/bare.rs` reads out of the sources what no type can hold |
| `crates/host` | the blind host core the desktop shell and the phone shell share; `crates/host/src/contract.rs` is the one interface a shell implements (directories, the reader key, banners, OS facts, invite minting) |
| `crates/page-reader` | behind host feature `page-reader` (the desktop and the phone): what a web page says of itself in its Open Graph tags, read as a link preview is, with GETs that carry nothing of the person, over `https://` alone, by no proxy and only from an address anyone on the internet reaches (`ducktape_artifact_fence::reachable`), so a page of the person's own network is never read; each redirect is a request of its own, checked anew, and the page's picture is decoded and written again as a JPEG no larger than a preview needs |
| `crates/founding` | The desktop and terminal share the setup transitions. Found names the network and its founder (`Said::Name`) and nothing else: the node's pack asks everything after that, the team's model account included, through its generic questions (text, a choice, a page to open whose loopback return the app catches, a secret), so the app holds no provider's facts. Watch names the level of the setup channel this app reads (`node_wire::setup::LEVEL`), never the pack's: a pack can move without the app. What the founder says names the state it was shown (`SetupAsk::Say`), and the node takes each ask once and closes its answer over it (`node_seal::channel`), so nothing recorded on the way answers a later question. Every ask names the languages its reader wants and the level their app reads (`SetupAsk::WatchFor`, `SayFor`), since the node and its pack write their own steps, questions and reasons; those sent with the names are the founding's to its end, and a node that knows no such ask answers 400 and is asked again without them. On request, make the founder key only when the node asks, then sign only for that network and key. The node's pack builds the network and its team, leaves the team's first message there and ends, asking no model for it. A network's name is refused as it is typed by the rule the node's genesis has (`ducklink::network_label`). The app shows a founding by what its founder does at each moment (`src/shell/layers/launcher/walk.rs`): the workspace name and where it runs, then the person's name on a screen of its own; what the pack asks; and the wait, one line beside a figure that becomes each part the pack has made, drawn by the word the pack says for what it is (`Part::kind`), a part whose word this app does not know being named alone. Next checks the workspace name and any address and setup code without starting anything. If the address or code is refused, each press of Next or Enter focuses that field and brings it and its instruction into view. The instruction becomes an alert in place, so the field stays put when typing clears the alert. The person's name starts with the one name the signed-in accounts on this device have in common, or blank. Back, including the browser's Back, keeps what was typed. A name too long to fit reopens at the beginning. Only Start submits both names. The same steps answer a resumed setup that asks for names again. Once the made network's node answers, the founding, its window and its figure go over to that network together. A founder who arrives is told to back the account up only where the node is another computer's, since a network this computer holds alone is lost with it. A stop shows what the founder has yet to get, which is the failed step's caption, then why. The two keys nothing can bring back are told as notices when keeping them helps: the founder's where it stands nowhere else, the node's once a second computer has joined (`crates/host/src/session/telling.rs`). A single choice with nothing chosen ahead is answered by the press, and what it leads to, a further choice included, opens under it; another press while that is asked is `Reply::Chosen`, which every pack that asks a page or a secret for a way takes. The choices stand in the pack's order, in one column while they fit and else closer, in as many as the width holds; where that still leaves some out of sight, a search stands over them and Up, Down and the page keys move them from it. A list with more than it shows has its scrollbar in sight, wherever its edge falls. A choice whose id is `node_wire::setup::LATER` stands in the footer, apart from the list. |
| `crates/found` | `ducktape-found` answers the node in a terminal or one answer per run. In a terminal it uses the first nonempty `LC_ALL`, `LC_MESSAGES` or `LANG` for prompts, notices and the language requested from the node. A scripted run keeps English, exit code 3 and the `Setup asks:` marker that scripts read. Begin with `--found <workspace> --user <your-name>`; then answer each question at the `--at` it printed with `--answer`, `--answer-env <VARIABLE>` for a secret such as an API key, or `--choose`, which also turns a page or a secret back to another of the ways listed (`--choose ''` lists them again). A page to open is printed, and in a terminal its loopback return is caught on this computer or its code pasted. The account key stays in the wallet under `--workspace` (a folder, not the workspace name); its 24 recovery words print once, on stderr, before the key is used, and a done founding names that wallet and the node's key. A name the node would refuse is asked again. A recoverable stop offers `--restart`, or `--at` with `--open-desk` to open the network with what is made so far. |
| `crates/screens` | `ducktape-screens <folder>` draws the screens a view's test keeps (programs `view::testing::export_screens`) as the app would: the host's renderer over each frame, in its theme and faces, on a phone's or a computer's terms, one PNG each and all of them on a few sheets no larger than an agent gets to see whole. It paints on the processor, what `vendor/gpui-wgpu`'s shaders paint on a graphics card, so it draws in a confined shell, with no display and nothing installed, and its test holds the two to the same pixels. It goes out with each release beside the node, and the script in programs `tools/screens.py` fetches it |
| `crates/view-runner` | the contract between the host and what runs a view's code (`ViewRunner`, `ViewInstance`, `Landing`, `Fault`), with no runtime or window in it, so a runner depends on it and not on the host; its README holds the rules every runner keeps, and `ducktape_host::contract` re-exports it |
| `crates/host-web` | the browser's view runner: that contract over the page's own `WebAssembly` through js-sys, each view metered by `crates/view-meter`, tested in headless Chrome (`crates/host-web/src/page/tests.rs`) |
| `crates/host/src/backend/views.rs`, `views/kept.rs`, `views/unused.rs` | roster → connection-owned components of a program's code (its view, schema, description and the others `Component` names) and verified blobs; what a node last listed and what each program's view last said of itself, kept on this device; which code no network known here lists any more, let go |
| `crates/host/src/backend/session.rs` | the seated key (any `noded_client::Signer`), its frames, preferences |
| `crates/host/src/backend/live.rs`, `crates/host/src/runtime/kernel/live.rs` | the live session with the node's relay (core's `live-wire`: QUIC, or the websocket) and the `live.*` methods over it |
| `crates/host/src/runtime/devices.rs` | the views the person let use the camera or microphone, by network and program: a view that draws a camera or microphone piece, or opens a voice call, is asked for once through the consent card (`runtime/consent.rs`), the allow kept in `prefs.json` (`view_devices`) and a refusal not kept, and a grant removed closes what it opened at once; what the site of a web page in a view wishes to use is asked through the same card, and the page keeps that answer (`crates/web/src/asks.rs`); a microphone that publishes into a call is up whatever the answer, muted until it is yes, and one the view muted is not asked for; Settings lists the ones of the network on screen, and has no Camera and mic entry (on a phone, no section) while there is none |
| `crates/voice-call`, `crates/host/src/runtime/kernel/voice.rs` | a view's voice call (`voice.*`, feature `call`): `crates/voice-call` runs one WebRTC call (str0m: ICE, DTLS on the app's aws-lc-rs, SRTP, one SCTP text channel) on a thread of its own, the offer made there and the answer handed in, over UDP and TCP to every candidate the answer offers (`crates/voice-call/src/native/paths.rs`); `kernel/voice.rs` answers the methods and bridges the app's one voice I/O (`ducktape_av::voice`), the microphone encoded as Opus into the call and its audio onto the speaker, the microphone released while muted or not yet connected; a call that loses its path says `Reconnecting` (`kernel/voice_items.rs`, to views at wire level 41 on) while it rebinds to the routes there are and dials again, and ends after 30 s without one; dropping `voice.open` hangs up; `kernel/voice_room.rs` lends a view's room to one `voice.join` call (the room's voices mixed into it, its audio onto the lent track), either end ending the other |
| `crates/host/src/runtime.rs`, `runtime/` | the wasm view runtime: seats, loads, swaps, what each program last said of its view (`runtime/faces.rs`), which program an id names (`runtime/names.rs`), the kernel relay |
| `crates/host/src/render.rs`, `render/` | the wire tree presenter, its text fields the kit's engine holds (IME, caret, clipboard, undo) |
| `src/os.rs`, `src/backend/` | the desktop's `OsServices` impl (its directories, the freedesktop / macOS banners, invites with the node this machine runs) and what only the desktop runs: the device key (core's `keystore::device`, with the Mac's Touch ID store in front of it), passkeys, `ducktape-app send` (`src/backend/send.rs`) and the JSON it converts (`src/backend/convert.rs`) |
| `src/device.rs` | a Mac as the push registrar's device (`crates/push`): whether the person lets notices show, asked of macOS by `src/os/macos.rs`, and what its widgets read (ARCHITECTURE.md, The entity graph) |
| `src/widgets.rs`, `packaging/widgets/` | a Mac's widgets: `packaging/widgets` builds the iPhone's own (`phone/ios/Widgets`) into the extension macOS draws them from, and the Swift library the app keeps with them what they read; `src/widgets.rs` loads that library, and the push registrar keeps through it what they read |
| `src/gateway/` | the app gateway: the socket outside sessions reach, the grants and the one right they give (`grants.rs`), the one route table the server dispatches by and tells a session (`routes.rs`), the routes, and the asks handed to the shell, whose router (`src/shell/entities/gateway.rs`) runs app verbs through Spotlight's one list (`src/shell/entities/actions.rs`), whose screen actions are the ones open views offer, kept and run by the host's one index of them (`crates/host/src/runtime/kernel/acts.rs`) |
| `src/shell.rs`, `shell/` | the native chrome: the app's state as entities (`shell/entities/`, each written by its own methods) and each window's root with its layers (`shell/layers/`: launcher, sidebar, panes, dialogs, notices) |
| `src/ui/layout.rs`, `src/shell/entities/{desk,windows}.rs` | panes sharing the desk, popped out into their own windows and back; Settings has windows of its own alone |

The shared client exposes `blob_ranges_stream(&[(BlobId, offset, length)])` for
`POST /v1/blobs/ranges/zstd` where the node's `/v1/capabilities` names `blobs_ranges_zstd`
(unpacked as it comes, `crates/noded-client/src/unpacked.rs`), and `POST /v1/blobs/ranges`
where it does not. It streams raw blob-body slices in request order,
including missing and empty records. Lengths come from the request rather
than frame headers; these slices are not hash-verified full blobs. Completed
records and received pieces remain available when a later read cuts. Callers
own cache/trust policy and any resumption offset. Existing `blobs_stream`
continues to stream framed full blobs.

### Following a page to its end

A list drawn as tall as its rows stands so from the first frame it is in, and asks the page that scrolls it to follow its end. Scrolling up pauses that follow and scrolling back down resumes it. A flowing frame shares the page it stands in; a frame that scrolls by itself has its own. No page offsets cross the wire.

## Dependency line

Crates from `duck://duckpond-725bcad1/forge/programs` and `duck://duckpond-725bcad1/forge/core` sit at one rev of each repo for the whole workspace. `Cargo.toml`'s `[workspace.dependencies]` is the only place they are named with their revs; every member crate takes them with `workspace = true`, so a rev is read and moved there alone. `[patch.crates-io]` takes core's copies of the published crates it patches at the same rev. One of them may stand at a later core commit until the pin passes it: it is a library by itself, and no type of core's crosses it.
The app uses GPUI through crates.io patches and direct path dependencies in `vendor/`.

Programs takes core's crates at the core rev it pins, so the two revs move together: a programs commit, and the core commit that programs commit pins. With one spelling of each address, `Cargo.lock` then holds each crate once.

A build fetches both with git-remote-duck on `PATH`. The `duck://` address is the source's name and not the only place it is read from. Each stable release publishes a copy of core, programs and app that takes no account and no node, and a build reads that one with `git config --global url."https://dl.ducktape.industries/source/".insteadOf duck://duckpond-725bcad1/forge/`; `Cargo.lock` stays as it is. The copy ends at its release's commits, so a newer pin is in no copy yet. Any other clone that holds the pinned commits serves the same way.

No required check compiles the phone's iOS code, so a change that moves a dependency the phone builds can break it with every check green. Before such a change merges, run `cargo check --locked --target aarch64-apple-ios -p ducktape-phone --lib` on a Mac.

### Keeping a fork

A folder of `vendor/` is somebody else's crate with changes of ours in it, and the app ships again when one of them has a fix. Keep no copy without a change the app still needs: as soon as the app can use the original, remove the folder, its patch and any workspace exclusion, and update `Cargo.lock`.

Two files of the folder are ours. `UPSTREAM.toml` pins what the copy was made from, one crates.io archive (`crate`, `version`, `sha256`) or a folder of a git repository (`git`, `rev`, `path`), and says why the copy is there. `README.ducktape.md` lists every change under `## Changes`, one entry each: what it does and why, on a line of its own the files it touches, and the tests that hold it, or why none can. Whoever takes a newer version reads there what has to survive.

`tools/upstream-check` holds the two to the code. It compares each copy with its pinned original and fails on a file that differs and no entry names, on an entry that names a file no longer different, and on a named test that isn't there. It then tries each entry's files on the newest version and prints whether they lie there cleanly, conflict, or are in it already; a copy whose every change is in it is to be removed. Three keys of `UPSTREAM.toml` say when the newest isn't the answer:

- `line = "0.39"`: a dependency requires that line, so its newest release is tried as well.
- `tip`: the sources moved, and the newest is read at this repository and path.
- `until_rust = "1.100"`: the copy is there for an older Rust, and the check fails once `rust-toolchain.toml` names that one or later.

Every change's lint runs it with `--stated`: only the copies the change touches are compared, and their README has to change with their code. The stable dispatch runs it whole beside the builds and saves `upstream.txt`; read that when cutting the release, since it doesn't hold the release back. To take a newer version, merge its archive with the pinned one and ours three ways, move the pin, and rewrite the entries of what upstream has now. That a change lies cleanly says nothing of whether it still compiles or is still right.

`vendor/gpui` is a workspace of its own, so that its own tests run (`.forge/workflows/lint.toml`), with a `Cargo.lock` of its own. The root lock owns the versions: every change's lint refuses a crate that the two hold at different ones (`tools/check-vendored-lock.py`, which says how to write gpui's again).

## Building

The toolchain is pinned in `rust-toolchain.toml`. A fresh Linux machine needs
git, a C toolchain and the packages CI installs (Ubuntu names):

```bash
sudo apt-get install -y pkg-config cmake ninja-build libclang-dev libasound2-dev \
  libx11-xcb-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libfontconfig1-dev libfreetype6-dev \
  mesa-vulkan-drivers libvulkan1
```

The last two are the Vulkan driver a machine with no GPU draws with (a
container, a CI runner): with no driver the app opens no window and says so
only in `~/.local/state/ducktape/app.log`. On macOS, the build needs Xcode, CMake and Ninja.
The widgets are no part of a `cargo` build: `ops/bundle-app-macos.sh` has Xcode build them into
`Ducktape.app` (`ops/widgets-macos.sh`, with the XcodeGen `ops/xcodegen-macos.sh` fetches, pinned by sha256).
`ops/cef-tools-macos.sh <dir>` fetches the pinned CMake and Ninja used by the
release build from `https://dl.ducktape.industries/tools/` (CMake 3.31.6's
`cmake-3.31.6-macos-universal.tar.gz` and Ninja 1.12.1's `ninja-mac.zip`, kept as
`ninja-1.12.1-mac.zip`), checks each by sha256, keeps the downloads in
`CARGO_TARGET_DIR` (or `<dir>`) and skips one it already holds, unpacks them in
`<dir>`, and prints their binary directories for `PATH`.

CEF is included without extra feature flags. To build the desktop without CEF
while retaining calls, use `--no-default-features --features av,call`; web and
artifact pieces then show links and HTTPS opens in the system browser.

CI is `.forge/workflows/lint.toml`, run on each change opened or given a new head and on a push to `main` (the
license every crate states, format, clippy with `-D warnings`, native and the wasm crates, what the
release-notes and upstream-check scripts say of themselves, and no known hole in a library the change adds to a
lock, nor one a crate here newly takes that nobody maintains, by tools `known-holes.py`), and `gates.toml`, run once in `main`'s merge line
on the squash commit a change lands: the tests of every library, binary and `tests/` folder, `cargo test
--locked --workspace --tests`, so a test file runs from the day it is written (a manifest's `test = false`
leaves out one that needs what no job has, by hand then with `--test <name>`). The rust toolchain's `beside`
(core `ops/README.md`) runs each test program as soon as cargo has built it, eight at once, and the first one
that fails stops the build, so the changes behind wait for no more of it; what was not built by then is not
tested, and a second crate the change breaks may be named only in its next round. A program that passed before is
left out, named `Unchanged`, until cargo builds it again or something it looked at is another, so a test rests on
nothing the runner cannot see change (core `ops/README.md`, The tests' runner, says what that is). A test of state
the whole process shares starts itself again in a process of its own (`crate::alone`), and a program with such a
test runs every time. `lint.toml`'s `gates` runs gpui's
own tests for a change that touches it, and its scripts beside clippy, so one run names the red of each. What
`lint.toml` says on a change's head, passed or failed, stands for its squash (`stands`, in programs
`crates/app/forge-ci/README.md`): the merge line waits for a run that still goes, and runs the file itself only
where the head's run said nothing. `host.toml`
builds the host with the features no other job turns on, and `web.toml` runs every test written for a browser,
both on a push to `main` and not in the line, since a landing seldom moves their answers; a red one is told in
the conversation of the change that landed. A unit test the pods sandbox cannot run (it allows no UDP and no
unix socket) is `#[ignore]`d with that reason, and `.forge/workflows/integration.toml` runs those with `--
--ignored` on the compute slots labelled `udp`, whose sandbox gives a run loopback UDP and Unix sockets of its
own, on an `integration` dispatch only. `lint.toml`'s jobs leave only pass or fail, so they ask for a slot
labelled `check`. So does `gates.toml`'s, but it asks for `merge` in its place: every change behind a landing
waits for it, and compute hands a run to the machine holding the fewest, however fast that machine is. A
network that hosts this repository rules `check` on the terms of the compute slots that take its checks (halo
`terms`) and `merge` on the slots of its fastest machines alone, or they wait in compute's queue; a slot kept
`reserved` because its machine may build nothing that ships takes both. The Linux jobs of
`release-development.toml`, which each landing starts, and of `release-stable.toml`, and `host.toml`'s and
`web.toml`'s, ask for `after-landing`: every change in line waits for the `merge` machines, so a network rules
that label on the slots of other machines, which may build what ships, and no release holds up the next
landing. Every Linux job that builds, here and in the release workflows, runs cargo as the rust toolchain's
`target-used cargo` and ends with `target-used sweep`, so its cache line keeps only the units its build used.
The `wasm` job of `lint.toml` lints everything a page is built from (`ops/web/clippy.sh`), and `web.toml` runs
the browser's tests in a headless Chrome (`ops/web/test.sh`, which finds the crates that hold one by their
`wasm_bindgen_test`).

In a host layout test a seat can receive a `ListRequest` as soon as its
window opens. A test view with no more rows to show answers `unchanged`.
If it asks for a redraw instead, its list must include the requested rows
that still exist. The seat fails the test with the program, list and row
ranges before another draw can ask for the same missing rows. This checks
the reply, not the elapsed time or a count of frames.

The stable channel (see [Install](#install)) is built on forge by
`.forge/workflows/release-stable.toml`, a `stable` dispatch at a `main` commit (a cut release is
stable: nothing promotes it): Linux as a compute run wanting `after-landing` (`ops/release-linux.sh`, whose CEF
`ops/cef-linux.sh` fetches into the build cache once per version, resuming a
cut download, so cef-dll-sys's build script fetches nothing), macOS as a
compute run on the Mac release slot (`mac-release`, a reserved slot forge alone
calls, confined by Seatbelt; the development channel's Mac builds want
`mac-development` instead, so no stable waits behind one;
`ops/release-macos.sh`, keyless, which also keeps the app
binary's dSYM, its symbols), then the signer's
`developer-id`, `release-manifest` and `r2-mirror` tools (`ops/signer/`, its
README) sign the Mac app, sign the channel file, publish the release record as
the forge tag `release/<channel>/<sequence>`, with a stable's archives under
`/shared/releases/app/stable/` in files, each in the place of the last one (R2 keeps
the last five releases of both channels), and only then mirror to R2 and clear out of it what no
release still needs (`r2-clear`). Nothing
is signed there until the signer serves the `sign:dev.ducktape.app` label.
A Mac crash report names no function of the app, only offsets, and the build they are in by its UUID
(`ducktape-app` under `Binary Images`). The report a person sends from the card at the app's next start (`crates/host/src/crash`)
brings the same offsets in `stack` and the UUID in `binary`. `r2-mirror` puts the symbols of every Mac release at
`app/symbols/<UUID>.dSYM.tar.gz` under `publisher.env`'s `DOWNLOADS`, where the newest 100 and those of the last five releases of each channel stay, since a run's own outputs go with the next release, which is
when people still send reports of the one before it. Unpacked, they name an offset with
`llvm-symbolizer --obj=ducktape-app.dSYM/Contents/Resources/DWARF/<file> $((0x100000000 + <offset>))`, or on a Mac with `atos`;
put beside the app, `sample`, `heap` and `malloc_history` name the frames by themselves.
Every release build (`ops/release-linux.sh`, `ops/release-macos.sh` and the
TestFlight `ops/testflight-archive.sh`) sources `ops/neutral-paths.sh`, so the
compilers write the cargo home, the checkout, the target dir and `$HOME` as
`/cargo`, `/app`, `/target` and `/home`, and the crates a build machine's
toolchain holds for every cargo home (`CRATES`) as `/cargo/registry/src`. It
fails when a built binary still holds one of the build machine's own paths: a
panic location or backtrace names no one's home folder.
The phone's build goes to TestFlight by a `phone` dispatch of its own, at most one a day
(`.forge/workflows/release-phone.toml`, `phone/README.md`), on the same Mac release slot and through the same signer.

## Another publisher

Someone who builds this app to hand it out under their own name changes who it answers to first,
or their builds take this publisher's updates and trust this publisher's key.

`publisher.env` holds what a build reads: `DOWNLOADS`, where the app looks for updates and for the
node it installs; `RELEASE_KEY`, the public half of the key its releases are signed by;
`AUTH_PAGE`, the page a passkey belongs to, whose `/.well-known/webauthn` lists the addresses a web
page offers passkeys at and lets any page read it; `SITE`, whose links phones open and whose
`/cards/duck.jpg` a pasted link to the web page shows; `INTRODUCER_KEY` and `INTRODUCER_AT`, the
introducer a network's link is looked up at when it names neither one nor a computer, which should be the one
networks founded with this app list; `APPLE_TEAM`; `REPORTS`, where a crash report goes once a person
has read it and pressed Send report, or nothing where you take none; and `PROGRAMS`, the namespace your programs
stand under (`@<yours>/*`), since a report is offered only for what its publisher can mend.
`tools/dep-gate.sh` refuses a second copy of any of them. A new release key starts a chain of its
own, so `crates/updater/release-keys.json` goes back to `[]` with it.

These are written where each OS or forge reads them, and change by hand. `git grep` for the name
finds every place of one:

- **The app's id at Apple, `industries.ducktape.mobile`**, the Mac's app and the phone's
  alike: `packaging/Info.plist`, `phone/ios/` (`project.yml`, the `Info.plist` and
  entitlements files, the keychain and pasteboard names in its Swift files), and the Mac's
  widgets, whose id and keychain group begin with it (`packaging/widgets/`, `ops/bundle-app-macos.sh`,
  `ops/sign-app-macos.sh`, the test in `src/widgets.rs`).
  `phone/ios/Ducktape.entitlements` also names the site whose links open the app.
- **The desktop's own id, `dev.ducktape.app`**: Linux's desktop entry and the windows that answer to
  it, and the keychain group and service the device key is kept under (`ops/sign-app-macos.sh`,
  `src/backend/device_key.rs`, `src/backend/secrets.rs`).
- **What outside testers read**: `phone/ios/testflight/external.json`, all of it. What Apple's reviewer reads, and whom the
  review may call, are typed into App Store Connect instead (`phone/README.md`, External testers).
- **Who signs**: the runner accounts (`runners`) and the `sign:` label in
  `.forge/workflows/release-stable.toml`, `release-phone.toml` and `release-development.toml`, and the signer's keychain
  (`ops/signer/README.md`).
- **Where core and the programs are read from**: the `duck://` sources in `Cargo.toml` and
  `deny.toml`.
- **Where a network's people get Ducktape from until its owners name another site**, to which the line that adds a
  computer, the links to a guide and the help with `git clone` lead: `UNLESS_NAMED` in programs `crates/traits/profile`,
  in the programs you build. What has to answer under that site is in programs `crates/app/profile/README.md`, "Say
  where people here get Ducktape".

Both ids name where an install keeps its device key, so they change only for an app nobody has yet.

## What the node tells

`chain.ask` carries to the connected node what a view asks of it by a name, and brings back what it
answers (`crates/host/src/runtime/kernel/node/tells.rs`). The app reads neither. The names, the asks and
the answers are core's (`node_wire::tells`; its README, "What a node tells by name"), which the view
links, so a view shows what a node learnt to tell after this app was built. A name leads to
`/v1/tells/<name>` and to nothing else of the node. It goes with the reader's pass as every read of the
chain does, since a network may answer only its own accounts: a reader it turns away is told why in the
network's words. A name the node does not tell is `unknown_request`, and one that a web server before the
node keeps back, answering 403 in plain text, is `unauthorized`, the word a node has for a reader it does
not tell, so a view asks for neither again by itself. A node's other refusals and a transport that fails
stay errors, never an empty answer.

A node from before the names, whose `/v1/capabilities` has no `tells`, is asked at the route it had for
each of the eight things views read of it then (`crates/noded-client/src/tells/elder.rs`): its slow
blocks are read out of `/v1/health`. Nothing is added to that file, and it goes with the last such node.
A view from before `chain.ask` asks by the names it had, which view-wire turns into this one as its
frame hands them over (`crates/host/src/runtime/view/older.rs`).

## A network opened by its link

`duck://tls-65e87242` is the whole of what a person needs to open a network, typed, pasted, scanned or
pressed. `crates/host/src/backend/opening.rs` alone reads what opens a network, and every screen asks it. Typed
or pasted into the field that asks for a network, the name alone does too: `tls-65e87242`, in any case
(`written`). A name with a dot, a port or `http://` stays an address. A computer on a person's own network whose
bare name reads as a network's is therefore typed with one of them; bare, it is looked up as a network, where
before it was asked at `https://`. The web page finds no network by name or link and takes an address alone.
The link names the network by its label and eight digits of its first block, and after a `#` it may carry an
invite's secret or say that it adds a device of one's own. A link to a page or a room of a network this
device keeps no node of opens that network's own link first, and the page once the person is in
(`KnownState::opens_first`). Where the introducer says that no network goes by what was
opened, and nothing else is known of it, what opening it noted is forgotten, so a mistyped name stands in no list; an
invite keeps its record.

No address is in it where somebody introduces devices to the network. The device asks the introducer, the one of
`publisher.env` or those the link names, which computer runs the network now, and gets a card: the network's first
block, the computers that run it, and whether anyone may join, signed by one of them. A card opens the network only
where it holds the computers this device goes by, or follows on from them: those it last saw there, or those its
invite names. A bare link takes the introducer's word for them. An invite never replaces what an account's device
knows. Where all of a network's computers were replaced at once, none signs for the next, so the screen says that
others run it now, and the person forgets the network there before they open a new invite. Where the network takes
new people by invite and the link brings none, the person reads that before any of its computers hears of this
device. Opening an invite at that step lets the app ask the network. On a computer, even where the same node
already answers, the account step checks the invite (`Account::come_to`).

Until an account there lets the device in, the introducer carries its link to that computer, and the node
answers what a private network answers an outsider: enough to make an account, to be added to one, or to show
an invite (`crates/host/src/session/node/by_link.rs`). The person's account then holds the key this device links
by, a key of its own on each network, and from then on the two link directly, with no introducer between them.
Until that link stands the app says that it is connecting. Where none opens, since a router at either end allows
none, it says so and lets go of the link the introducer carried (`Way::waits`, `crates/reach/src/found.rs`): what
the network says never goes by an introducer, however long a direct link is waited for. Taking the device off
the account ends the direct link too. Where that computer doesn't answer later, another that runs the network
is looked up the same way, with nothing to ask the person.

A device on an account asks the computer it is on where that is, each time a link to it came up or did not
(`Session::asks_where_it_is`, `crates/host/src/backend/by_link/computers.rs`), by its account's key, since a computer
tells nobody but its network's own. From then on it dials that computer where it is on the internet before an
introducer tells the computer of the device: some carriers lose what a phone sends to an address that sent to it first,
and an introducer tells the computer first. That holds for a node held by its access info too (`HeldAccess::at`). Where
the computer is on its own network the introducer says, which sees whether the two are on one. An address told while no
link stands is dialed by another halo, whose socket nobody sent to yet.

A network may list no introducer, and is then opened from the networks its computers are on: a home's Wi-Fi, or a
private one such as Tailscale. In an introducer's place an invite to it names each computer and where it is on those,
never where it is on the internet, since links are passed on. The device goes there itself and takes the card from the
computer that answers, by the same rule and only where that computer signed it (`crates/reach/src/found/beside.rs`):
anybody can write a link that names a computer of theirs, or hand on the card of another. That holds for a device an
account let in too, but for the computer it was on last, whose card it took before. A computer that shows no card of its
own is passed over, and one that says nothing keeps the device from no other (`Way::goes_itself`,
`crates/reach/src/found.rs`). Once an account let the device in, it goes to all the computer says of where it is, on
its own networks too. What a link says stands beside that, until the next link, and in no invite of this device's own.
Where every address changed while the device was away, a new invite opened there says the new
ones. From when the network lists an introducer, that one leads there, and whoever came in by an invite from before is
let in as well. The bare link of a network that lists none opens nothing on a device that never was on it.

A network chooses to be found by its link, and takes that back, so each link this device writes goes by what the
network's own computers say: one that runs it says so in the validators program for as long as an introducer it
chose takes its card. The app reads that as it connects and at each write of that program, and keeps it in the
network's record (`Session::asks_the_ways_there`, `ByLink::found`), as it does where an introducer led the device
there (`ItsCard::is_introduced`). From when it stands, an invite is the
network's link with a fresh secret in it (`leads_in::link_into`), the app shows the network's link, and the
halo of this computer joins by it. Until then an invite and that halo go by the node's access info or its address.

What a person tells somebody who asks where the network is has one owner, `leads_in::lead_to`
(`crates/host/src/backend/leads_in.rs`): the network's link where it is found by the introducer every app
asks, else its web address, else nothing. Which introducers find it is the network's
choice among those it lists, so the app asks the program at the halo role (`OpensByLink`) and does not read it
off the card (`ByLink::every_app_finds`). Until the network's computers say so, the app sends no answer
(`WayThere::Unheard`), not an answer that says there is no link (`WayThere::Nothing`). The address is the one a computer that runs it
registered with its validators, so whoever asks is told the same, else one that this device knows a node of it
by. Every view is told the same (`Session::lead` of view-wire), since only the app knows which introducer it asks.

The network's own page shows that link or address, its QR code and who gets in by it. A press on the network's
name in the sidebar, its tile in the rail or its row in the switcher or phone drawer opens the page the network
puts in Settings (`Placed::network_page`, `Menu::Network`). Until the list is complete, or where it holds no page or
more than one, the press opens Settings › Workspaces instead. That is where the device lists the choices and where a person
changes how it connects, including to networks they are not on. The app has no link card of its own.

Add a device shows another thing, what brings one more device of the same person here
(`Session::brings_a_device`): the link that has it show its code at once, else an address that opens
there too. An address opens in a browser as well, whose page shows no code by itself, so the words under it say
what to choose there (`Brings::by_address`). The node's access info is never shown for it: a network's computers
turn down a device that no account holds and no invite vouches for. Where this device knows neither a link nor
an address, the dialog says to open an invite on the new device and to choose there to add it from another one
(`Adding::by_an_invite`).

What is known of it stands in the network's record (`ByLink`, `crates/host/src/backend/networks.rs`), whose node
goes by the URL `https://tls-65e87242.invalid`, which no address answers. A device that came in by a node's
access info moves over by itself once its account is open and an introducer finds the network, or it goes to the
computer itself, as a link named it or as the computer said where the network lists nobody (`by_link::lets_in`,
[docs/moves.md](docs/moves.md)). A page in a browser opens no network by its link, since it can hold no such
connection.

## Whose halo runs here

A computer takes part in a network's halo work once. Where it runs a node of the network, that node
runs a halo in itself (core's README), so the app starts none: `LocalNodes::here` says whether such a
node is here, the app's or one started without it, and `session/halo.rs` asks it at `/v1/listed` which halo
it runs. Settings › Workspaces then says how that halo stands in place of the switch, or why it does
not run or is not known. Which programs run on this computer, who may call them and what its owner
allows there is switched on this computer's page in the network's own view alone, so any device of the
owner's switches it. The section draws the rows the network's programs put under the menu `computer`
(`Placed::said`), and of a halo view from before that menu its places. On a network with no such row the
section says so, once every program was read, and that an agent can ask its person to sign the same op.

One op of the halo program is the app's to send: `claim`. A halo asks the account it was started for to
own it, and the person said yes by turning it on here; only the app knows that this halo is the one it
started, so it sends their yes once the halo asks this account. Where nobody is signed in, or the key
that is open has no account on the network, a halo would have nobody to ask, so one that is switched on
waits (`Run::Waits`), Settings says for which of the two, and it starts by itself as the account comes.

A halo that joined stays on its network's list until somebody takes it off, so the app starts one only where
there is certainly none: on a computer with no node of the network, once all of its nodes were read, and
beside a node that says it is set to run none (`node_wire::HALO_HEADER`; no other refusal says so). Where a halo of the app joined
before, that one goes on beside the node's: programs may be placed on it. It runs while the app is open and
its person leaves the switch on.

Once the network takes this computer off its list, from whichever device, the app's halo ends there
(`HaloStop::TakenOut`) and stays out at every later start: Settings › Workspaces says that the computer was
removed, with Add again. Core keeps that in the halo's workspace, and only a start its person pressed for
(`HaloAsked::its_person_asks`: that button, or the switch turned on) joins once more, under a new key and
so as a new computer. The app opening and a relaunch never do, and the window the switch was pressed in
starts the halo in that press, before another window hears of the switch and starts one nobody asked for.
Where a node of the network runs here, its halo takes that place.

While a network is being ended here, from whichever window, the app's halo answers for
this computer until the network let it go, and from the first step on this computer the app starts none
(`Endings::takes_off`): a halo started then would put the computer back on the list it just left. When somebody asks on the network that this computer starts again (halo's
`start_again`, whose README says who may), the app runs it once more in its place, on the same thread and
workspace, and tells it the height it was asked at (`Runs::served`, `src/backend/halos.rs`). A new halo joins by the way this app reaches the network
(`Session::joined_by`): the network's link where the app found the network by it, the node's access info where
the app's own link to that node is open, else its address. The account signed in here lets it in
(`contract::LetsIn`), so it joins a network none of whose validators names an address, as one kept at home:
for the link the account holds the halo's key, and for the other two it vouches for that key to the one node.

## A halo's door

The optional `chain.door` method answers where a halo takes plain HTTP from this computer, and the
halo's key. For the halo at the connected node's address (`HaloAt::Node`) the host asks the node's
`/v1/listed`, which names it once its network lists it; `halo` is `None` from a node older than
that answer, and the whole answer is `None` where the network lists no halo of the node's now. The host also asks the
address itself which node answers there, past the way through its coordinators: `address` is `None`
unless it is this node, since the URL a node is known by outlives a tunnel or a name. A node of this computer is
asked where its home says it answers now, whatever port it is known by. For the halo this computer runs
for the network (`HaloAt::Computer`) the host answers what Settings shows (`session/halo.rs`), at once: its own node's,
or the one the app runs where no node of it is here. It is `None` before that halo serves or its node says that the
network lists it, once it ended, and on a phone or in a browser. `ends_with_app` is true of the app's own alone: a node
runs on with the app closed. The app's own serves at the same port at every start, the one its workspace's
`node.toml` keeps from the first (a free one for a run that finds another program there): an agent
product's settings and a tunnel hold the address, so the app names no port of its own. `host.methods` advertises the method. A node's own key, which
`chain.status` carries, is not its halo's.

## License

[Apache-2.0](LICENSE). What others made keeps its own license, beside it: each crate under `vendor/`, the
typefaces in `assets/fonts`, the grammars in `assets/grammars` (`LICENSES.txt`) and libopus in `crates/av/opus`. Cisco's
OpenH264 is fetched by the app, not held here, under `src/backend/openh264-license.txt`.
