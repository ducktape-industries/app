# Repository Instructions

Guidance for assistant sessions in this repository; `CLAUDE.md` links here.

## No Invented Restrictions (an invented limit is an invented cap)

- An operation is refused only for a reason the user asked for or that
  correctness forces: a signature that does not verify, a key or account that
  does not exist, acting for an account the signer does not control, or an
  account that is suspended or revoked.
- Never limit an operation to one kind of account (a user's, an agent, a
  program's own account) or to one role, unless the user asked for that limit
  by name. The same holds for a UI that hides an action from some kinds of
  account.
- A limit like this found in existing code is deleted in the same change. It
  is never carried forward, documented as a rule, or made configurable: no
  setting or flag that "lifts" it.
- A design that seems to need a new restriction is a question for the user
  before it is built.

## Files come from the network, never from the device

orthory's ruling (mobile QA 376): "do not assume that the file is available
locally anywhere on the app. any 'uploaded' file is to be only shown if the
blob is successfully held. no local."

- Nothing in the host or a view draws a file from a local path or local bytes:
  no chip, post, preview or thumbnail. A picked, pasted or dropped file's
  bytes are read only to put its blobs. Once the network holds those, the blob
  store keeps them by their ids, as it keeps any blob it reads
  (`crates/host/src/backend/blobs.rs`).
- An uploaded file shows only once the network holds it, and is drawn from
  there: by the files address its post records, the same read for the
  sender's own post as for anyone else's. Until then its chip shows progress
  with no picture.

## The app is one user of the protocol

No act may have the app as its only way in (orthory,
duck://duckpond-725bcad1/@ducktape-industries/chat/channel-18df9127f1a3eef4-1792310773949584/21796,
and the same room, 22150), and no interface is made from what a screen needs (21832). Otherwise this
is an app whose builders decide what people can do, and no protocol. That does not make everything a
frame: who has to know of a step decides the road it takes (22147).

- What other people or nodes have to know is a frame: an op of the program that owns the fact, made
  from what the act means to the network and complete before any screen is wired to it.
- What ends between a person and one computer, such as handing it a login code, goes to that computer
  over halo. A frame is public, shows who sent it and when, and is never taken back, so nothing goes
  in one that only those two need. The chain hears the result, where the network needs it.
- What ends on the person's own device, such as replacing this install or starting a node that is
  down, is code of core or of this repository that a shell runs with no window.
- On each road the app and the command line are two users of the same thing. Neither assumes that the
  other is installed. An order of steps, a wait or a judgment that only a screen's code knows belongs
  below it, in the program where the network has to know it and else in the code both call.
- A person's own signature is no exception: a frame signed with their key is the same from any
  client, and an agent asks for it through approvals.
- The app's own is what only a screen has: drawing, windows, input, the microphone and the camera,
  the OS's notices and passkeys, and how a device looks.
- The reviewer refuses a change that adds an act with the app as its only way in, and one that puts in
  a frame what only a person and one computer need to know.

## What changes the app

The app is a shell people keep on their machines for years, so little in it needs to change
(orthory, engineering 17984 to 17992). What does change goes out as soon as it is in: releases are
kept few by changing the app less, never by holding one back (orthory, QA 7754). The iPhone's builds
alone are held to one a day, since Apple mails every tester about each (eddy, engineering 22297).

- A change to what an installed app runs lands for one of five reasons alone: it makes the app
  faster, it closes a security hole, it repairs an app that can't be used, orthory or eddy asked for
  it themselves, or no view and no program can mend what it mends. Its body names the reason on a
  line that starts `Why the app:`, with the link of the ask, or why only the app can.
- A flaw is mended on every platform that has it. The body says what macOS, Linux, the iPhone and the
  page each do for the same action, and how that was learned (eddy, engineering 21978). The reviewer
  refuses a change that lacks this or the reason above.
- Anything else is fixed in the view or the program that owns it.
- What no installed app runs (tests, documents, `ops/`, workflows) says `Why the app: not in it`.
- Each landing is a development release, so `main` is always fit to go out: a change that needs a
  newer core or a newer program lands once that is out.
- The desktop's stable release is one forge op at a commit of `main`,
  `{"dispatch": {"repo": "app", "at": {"oid": "<commit>"}, "event_type": "stable", "payload": ""}}`,
  sent whenever something that landed since the newest tag `release/stable/<sequence>` is needed there.
  Whoever sends it reads each change's `Release note:` line against what people have by then, and says in
  the payload what the lines can't, as `{"utf8": "<JSON>"}` of `{"since": 1798545553, "headline":
  "<one sentence>", "when": {"1603": "Email now, Chat from 30 December"}}`. The headline stands over the card
  that announces the release, and without one that sentence counts the changes. `when` is by change number,
  for a note that doesn't hold yet for everybody who has the release: the card then sets it apart from the
  others, with those words beside it. Either may be left out. `since` is the release those words follow, so
  that they are not said over other notes when another release goes out first. At the commit to release,
  `. ./publisher.env && python3 ops/release-notes.py "$DOWNLOADS/app/stable.json" <folder>` names it and
  writes the notes with their change numbers, and the same with `DISPATCH_PAYLOAD='<JSON>'` before `python3`
  says whether the payload reads. Try it there, since one that doesn't read ends the run before anything is
  published, and the next run builds everything again.
  The iPhone's is the same op with `"event_type": "phone"`, at most once a day and never when nothing
  that landed changes the app on a phone (`phone/README.md`, How a build reaches TestFlight).

## Delivery

- This repository lives on duckpond's forge as `app`, and forge's `main`
  is its one branch of record. Its CI, desktop releases and
  TestFlight builds run on forge (`.forge/workflows/`). GitHub
  (`ducktape-industries/app`) holds a copy of `main` for others to read. It
  only follows: nobody pushes there by hand, or opens a pull request or an issue.
- Forge runs `.forge/workflows/gates.toml` in `main`'s merge line: once, on the squash commit a change lands,
  a required status. `lint.toml` runs on each change opened or given a new head, so a format, lint or
  dependency-gate failure, native or for a page, shows on the change itself; its jobs are required
  too, and what it says on the head, passed or failed, stands for the squash. A push to `main` runs `lint.toml` again, `host.toml`
  (the host built with features no other job turns on) and `web.toml` (every test written for a browser), and
  a red one is told in the conversation of the change that landed, for its author to fix. `known-holes.toml` (the
  libraries we lock) and `chromium.toml` (whether the Chromium we ship is the newest) run then too, and whenever
  Feeds brings a new hole or a new Chromium. Their red is forge-ci's figure `red`, which wakes who mends it. It also runs
  `release-development.toml`, the development release: one build at a time, each to its end, then the newest
  commit that waited. The workflows invoke
  Cargo fmt, clippy and tests directly, including their named feature and platform checks, as jobs that run at
  once: `lint.toml`'s `gates` and `wasm` on any slot labelled `check`, and `gates.toml`'s `unit` on the
  fastest machines' slots, labelled `merge` (README.md). No change waits on a Mac: Mac-only code (macOS and
  iOS) is built on `main` by the stable release's macOS build (`ops/release-macos.sh`) and the TestFlight
  archive (`ops/testflight-archive.sh`).
  What starts Cargo there is the rust toolchain's own: `target-used`, which keeps a cache line to what a build
  used, and `beside`, which runs each test program as soon as it is built, leaves out one that could only pass
  again and stops the build at the first that fails (core `ops/README.md`). No workflow but `known-holes.toml` and `lint.toml`, whose `gates` asks about the
  libraries a change adds to a lock and those a crate here newly takes, reads tools.
  A failed check is read on forge: one in the merge line takes the change out of the line, told in the change's room. No check posts its outcome to a chat room; the one post a workflow makes is a stable release's notes, asked of the signer (below).
  No job states a time limit: a check ends when its run passes, fails or is lost.
  Everyone's change waits for every round of the merge line, so one that adds a step, a build or a crate's whole
  test suite to `gates.toml` says in its body how many minutes a round took before and after, both read from
  rounds that ended, and is refused without them.
- Nobody pushes to forge's `main`. Every piece of work, from anyone,
  lands through a forge change: push the work as a branch, open a change from
  that branch into `main`, and merge the change. The merge's result is ONE
  squash commit on the current `main`, with a single parent; its subject is the
  change's title followed by `(change N)`, and its body says what changed,
  why, and the gates run. The body also holds a line of its own that starts
  `Release note:` and says in one sentence what changed for the people using
  the app, in plain words with no markdown, since a table's cell shows it as it is written, or
  `Release note: none` for a change they would not notice (tests,
  CI, a refactor). A line that starts with `none` is no note, whatever reason it
  goes on to give, save a sentence of `none of`. A change that takes in others
  holds each one's line too, and one merged after the network half of an app
  feature went live holds that feature's, if its own change said `none` because
  nobody could use it yet. A stable release's `notes` job
  (`ops/release-notes.py`) gathers these lines from the changes merged since the
  stable release installed apps are offered as its run starts, and the signer's
  `announce` posts those that came after the release this one replaces on the
  mirror, in the chat room its env `ROOM` names (`ops/signer/README.md`); a
  change with no such line shows its title there. No merge commits. Forge cannot force-update a
  branch and keeps every branch pushed to it, so when `main` has moved and the
  branch no longer merges cleanly, rebase it onto `forge/main`, push it as a
  new branch and open a new change.
- Duckpond's agents open changes with their harness tools. Operator
  workers use `forge-change.sh` in the operator workspace
  (`/mnt/data/code/qa/.local/duckpond/operator`), run from a worktree forked
  from `forge/main`: `forge-change.sh open app SLUG TITLE BODY_FILE` pushes
  HEAD as `operator/SLUG` and opens its change into `main`, the title and body
  being the squash commit's subject and body; `forge-change.sh merge app N`
  builds the squash commit on the current `main`, publishes it as
  `operator/SLUG-merge`, merges change N and waits until forge confirms the
  merge.
- Who merges a change: a change from duckpond's agents is landed by its
  author once an independent reviewer (account 56) has approved its exact
  source and target heads, with `forge_merge` at that pair, which refuses if
  either head moved; a moved head needs a fresh approval of the new pair.
  Operator workers merge their own changes. eddy (account 18) merges his own
  changes, and the changes brought over from his GitHub pull requests are his
  to land; chief merges one of them only if eddy agrees.
- Releases are records, not branches: a `stable` dispatch builds one `main` commit for the stable
  channel and the phone, each in a run of its own, the development channel builds each push to `main`,
  and nothing promotes one channel's build into another.
- A checkout reaches forge through a remote `forge`, with git-remote-duck
  (a link of that name to a release `ducktape`, which acts as the helper under it) on `PATH`:
  `git remote add forge duck://duckpond-725bcad1/forge/app` and
  `git config duck.duckpond-725bcad1.node https://duckpond.ducktape.industries`.
  `git fetch forge` needs nothing more. A push signs with a git key on a
  duckpond account: operator workers set
  `DUCKTAPE_HOME=/mnt/data/code/qa/.local/duckpond/operator DUCKTAPE_DEVICE_KEY_STORE=file`
  (`forge-change.sh` sets both itself), the workspace holding account 22's
  "operator git" key.
- The git dependencies (programs, core) are pinned by their forge
  URLs, `duck://duckpond-725bcad1/forge/<repo>`, so a build needs
  git-remote-duck on `PATH` too, the Mac compute slots included. README.md
  "Dependency line" has the revs, and how to build from clones instead.

## Tests run beside each other

A crate's tests run at once in one process, beside the test programs of up to seven other crates, on a
machine other builds keep busy. A test that leans on what they share fails by chance, and takes whatever
change is staged out of `main`'s line.

- A wait has no limit, so a test that waits for what never comes holds `main`'s line until somebody looks. A
  change that adds a test which waits names in its body what in the test itself ends each wait. One that has
  something wait where it answered or failed before names the tests that waited for that answer, which nothing
  ends any more. Either is refused without it.
- A crate's tests end with its longest one, and every change in `main`'s line waits for that end.
  Each window a test leaves open is walked with Tab as the test ends (`crates/host/src/ax/held.rs`),
  one after another, which takes seconds for a screen of many fields. So what holds of every screen
  is one test per screen, never one loop over them all (`each!` in `src/shell/screens_tests.rs`).
- An address nothing answers at is a fixed low port (`http://127.0.0.1:9`), which the OS hands to
  nobody. A port bound and let go is given to the next test that binds one. A test that needs the
  address to refuse asks the near end of a connection it keeps open (`TcpStream::local_addr`), since
  a sandbox may turn a low port away with an error of its own (compute's does). A test that holds a way
  for such an address takes one no other test holds a way for, since the whole process shares the
  list of ways: in noded-client `unanswered` (`crates/noded-client/src/ways/tests.rs`) hands out one
  a call, and in host only `crates/host/src/runtime/kernel/tests/door.rs` holds one.
- A test never binds again a port something let go. That a component let its port go is read from the
  listener's own end (`told_when_let_go` in `crates/host/src/ax/http.rs`), since the OS may have
  given the port to another test by then.
- What passes with time is told by the executor's clock (gpui's `BackgroundExecutor::now`, tokio's
  paused clock), which a test moves itself, never by `Instant::now` or a real sleep. A paused tokio
  clock moves itself while the runtime waits for a socket; `stopped_clock` in
  `crates/noded-client/src/lib.rs` keeps it still.
- A gpui test fails when a thread of the app's own wakes one of its tasks, and only when it notices.
  A view's load runs on such a thread, so a test that opens a program seats code its roster lists
  (`seat_compiled_for_test` with `Roster::listing`), which starts in the call that opens it.
- An answer off a socket wakes a gpui test from such a thread too, so a session in a test asks no node:
  nothing answers whatever `still` (`crates/host/src/session/mod.rs`) reaches, its client included. A
  test whose node answers hands its session that node (`Session::status_through`, `client_through`).
- To see what one reader asks, give that reader its own `Client::unanswered` at the step under test.
  The roster worker can ask the same URL through the session's client even after gpui has parked
  (`src/shell/entities/windows_tests.rs`, the second launch with an invite).
- Tests that draw real pictures share the process's one graphics device and go one after another: a
  `WgpuHeadlessRenderer` keeps the device to its thread until it is dropped. A test that keeps textures of
  the device longer than its renderer holds a `gpui_wgpu::HeadlessTurn` of its own, as `rendering_app` does
  (`crates/host/src/render/tests/picture_pixels.rs`).
- The headless browser's runner ends a run by time alone, and counts the module's loading, which a
  full machine makes slow. `ops/web/test.sh` sets that limit where only a page that never loads
  reaches it.
- What the process keeps one of and settles by the device's own records is the test thread's own in
  a test build, as the records are, in whichever crate keeps it (`crates/host/src/backend/reach.rs`,
  `crates/noded-client/src/known_by.rs`): tests run at once in one process, and one that waits for
  what another's unanswered request holds is woken from that test's thread, which gpui fails it for.

## Docs move with the code

A document that says what the code no longer does misleads the next reader and the next spec
(orthory eng 14702/14704).

- A change that alters what a document in this repository says (a path, crate, symbol, op, query,
  field, flag, route, thread, flow or rule) fixes that document in the same change. The statement
  is rewritten to what the code now does, or deleted when the thing is gone. It is never left for
  a later change.
- The documents are every Markdown file outside `vendor/`: the README, `ARCHITECTURE.md`,
  `docs/` and each crate's README. Before a change is ready, its author greps them for every name
  the change removes, renames or gives a new meaning, and reads the README of each crate the diff
  touches.
- The reviewer refuses a change that leaves a document stating what the code no longer does.

## Code says it, not comments

Code churns; a comment doesn't age with it, and an incident record in a comment traps the next
reader. So the code alone must say what happens (orthory, dm-15-17 305/309, #duckpond 271). This
holds for new and changed lines; don't sweep untouched code for it.

- A name says exactly what it holds or does, however long it gets: `blocks_behind_the_writer`,
  not `lag`.

### Checked by the lint

tools' `agents-lint.py` reads these on the lines a change adds or changes, and quotes the rule a
line breaks.

- `comments`: No comments, except `// SAFETY:`, a short doc on a type and on each enum variant
  (what it is, one line), and a brief header of one to three lines at the top of a file saying
  what the file is for. No incident history, no job numbers, no "why we once did X" in code.
  Where rustc's `missing_docs` is on (`#![deny(missing_docs)]`, or `[lints.rust]`), the doc it
  asks for on a `pub` item or a trait's item is fine too, saying what the item is.
- `conditions`: No `&&` or `||` chained in an `if` or `else if` condition (let chains included).
  Name each piece first, then branch on the names (`let is_ducktape_network = …;`, then
  `if is_ducktape_network`); `&&` inside a closure or a `let` binding is fine.
- `doc-paths`: Every path a document names must exist in the tree, so a backticked path a changed
  `.md` file names that the tree doesn't hold fails, and so does one any `.md` file names that the
  change deletes. Another repository's paths follow its name: `core`, `programs`, `tools`,
  `services`, `infra`, `programs-lab`, `landing`, `auth`.
- `timers`: Nothing in the UI is timer-based, only event-driven: no timers, sleeps, intervals,
  timeouts, debounces or throttles in a crate that depends on gpui, gpui-kit or the view SDK. A
  state changes because an event arrived, never because time passed (orthory, mobile QA 72).
  The one exception is a clock the screen or a connection itself needs (a toast's dismiss, a
  reconnect wait, the update check), as `ARCHITECTURE.md`, Time, states (orthory, page
  1797461594 blocks 43 and 44).
