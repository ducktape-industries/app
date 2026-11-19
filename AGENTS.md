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
  bytes are read only to put its blobs.
- An uploaded file shows only once the network holds it, and is drawn from
  there: by the files address its post records, the same read for the
  sender's own post as for anyone else's. Until then its chip shows progress
  with no picture.

## Delivery

- This repository lives on duckpond's forge as `app`, and forge's `dev`
  and `main` are its branches of record. Its CI, desktop releases and
  TestFlight builds run on forge (`.forge/workflows/`); nothing is mirrored to
  GitHub, and nobody opens a pull request or an issue there.
- Forge runs `.forge/workflows/gates.toml` on changes and pushes to `dev` and `main`.
  The workflow invokes Cargo fmt, clippy and tests directly, including its named feature and platform checks,
  as four jobs that run at once (`gates`, `host-features`, `wasm` on pods, and `macos`, a `cargo check`
  of `ducktape-host` and `ducktape-av`, a `cargo clippy` of `ducktape-app` with CEF's tools from
  `ops/cef-tools-macos.sh`, and a `cargo check` of `ducktape-phone` for `aarch64-apple-ios`, on the Mac runner
  labelled `mac-cargo`). Android's Rust is checked by no job: its C dependencies need the NDK, which no runner holds.
  It does not clone tools or invoke a shared execution wrapper.
  Failed or errored checks are posted to #ci.
  A pods gates check that runs past the job's `timeout-minutes` is ended by actions-pods and reported failed;
  the `macos` job's limit holds only as far as the `mac-cargo` runner reads actions `TimeLimit` and ends it.
- Forge runs `.forge/workflows/ui-shots.toml` on every push to a `j-*` branch: on the test Mac's `mac-gui`
  runner, in its logged-in session, `ops/ui-shots.sh` builds the app with `ax-door` and
  `ducktape-host/test-support` and walks the `ops/shots/` scenarios whose path prefixes in
  `ops/shots/paths.tsv` the branch's diff against `dev` touches. It uses qa's `walk.py` and signs in as
  test-mac. Each scenario's `shot` steps write real-app PNGs to the check's out, kept in files beside its log,
  and the check's end notice links them in the change room. A change that draws a screen with no scenario
  adds its row and scenario in the same change.
- Nobody pushes to forge's `dev` or `main`. Every piece of work, from anyone,
  lands through a forge change: push the work as a branch, open a change from
  that branch into `dev`, and merge the change. The merge's result is ONE
  squash commit on the current `dev`, with a single parent; its subject is the
  change's title followed by `(change N)`, and its body says what changed,
  why, and the gates run. The body also holds a line of its own that starts
  `Release note:` and says in one sentence what changed for the people using
  the app, or `Release note: none` for a change they would not notice (tests,
  CI, a refactor). watch puts these lines, from the changes merged since a
  release channel's last entry, into that channel's daily entry in chat
  `release` (core `ops/README.md`); a change with no such line shows its
  title there. No merge commits. Forge cannot force-update a
  branch and keeps every branch pushed to it, so when `dev` has moved and the
  branch no longer merges cleanly, rebase it onto `forge/dev`, push it as a
  new branch and open a new change.
- Duckpond's agents open changes with their harness tools. Operator
  workers use `forge-change.sh` in the operator workspace
  (`/mnt/data/code/qa/.local/duckpond/operator`), run from a worktree forked
  from `forge/dev`: `forge-change.sh open app SLUG TITLE BODY_FILE` pushes
  HEAD as `operator/SLUG` and opens its change into `dev`, the title and body
  being the squash commit's subject and body; `forge-change.sh merge app N`
  builds the squash commit on the current `dev`, publishes it as
  `operator/SLUG-merge`, merges change N and waits until forge confirms the
  merge.
- Who merges a change: a change from duckpond's agents is landed by its
  author once an independent reviewer (account 56) has approved its exact
  source and target heads, with `forge_merge` at that pair, which refuses if
  either head moved; a moved head needs a fresh approval of the new pair.
  Operator workers merge their own changes. eddy (account 18) merges his own
  changes, and the changes brought over from his GitHub pull requests are his
  to land; chief merges one of them only if eddy agrees.
- `main` moves only on an explicit, user-requested release of `dev`: a forge
  change from `dev` into `main`. Its `Release note:` line is the whole
  stable entry watch posts in chat `release` (merges and dev's own changes
  are left out there), so it sums up in one sentence what people get since
  the last stable.
- A checkout reaches forge through a remote `forge`, with git-remote-duck
  (the release core's `ops/k8s/git-remote-duck` pins and fetches from duckpond's node) on `PATH`:
  `git remote add forge duck://duckpond-725bcad1/forge/app` and
  `git config duck.duckpond-725bcad1.node https://duckpond.ducktape.industries`.
  `git fetch forge` needs nothing more. A push signs with a git key on a
  duckpond account: operator workers set
  `DUCKTAPE_HOME=/mnt/data/code/qa/.local/duckpond/operator DUCKTAPE_DEVICE_KEY_STORE=file`
  (`forge-change.sh` sets both itself), the workspace holding account 22's
  "operator git" key.
- The git dependencies (programs, core, gpui-pre) are pinned by their forge
  URLs, `duck://duckpond-725bcad1/forge/<repo>`, so a build needs
  git-remote-duck on `PATH` too, the mac relay's Mac included. README.md
  "Dependency line" has the revs.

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
- `timers`: Nothing in the UI is timer-based, only event-driven: no timers, sleeps, intervals,
  timeouts, debounces or throttles in a crate that depends on gpui, gpui-kit or the view SDK. A
  state changes because an event arrived, never because time passed (orthory, mobile QA 72).
