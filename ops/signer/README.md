# The signer's tools for the app

The signer (`signer/signer.py` of the network's infra repository, its manual in that `README.md`) runs
only its own pinned tools. These four sign, publish and mirror the app's releases and clear the old ones
out of the mirror, for the release workflows' `macos-sign`, `publish`, `mirror` and `clear` jobs (`.forge/workflows/release-stable.toml`, a
`stable` dispatch, and `release-development.toml`, each push to `main`). Each is called as
`<tool> <inputs> <out>`, with every needed job's outputs at `inputs/<job>/<path>` and `SIGNER_*`
set; what it writes in `out` the signer records as the check's outputs. A needed job that
kept nothing holds the tool back until it passes and hands it no folder, so
each tool refuses by itself, before it signs or uploads anything, when a file it reads is missing. No job asks a running network anything: a release serves every
network, and the node's `/v1` wire only grows, so it goes out whatever any node runs or whether it
answers (`signer-tools-test.py` reads the workflows for it). The jobs still run on duckpond's forge and
fetch `duck://` sources from it. Every signer job names `signer-eddy`
(account 63) as its only runner, so no other account can claim or report it. The fifth tool,
`testflight.sh`, signs and uploads the phone's TestFlight builds for `release-phone.toml`'s
`testflight` job (as soon as its `archive` passed): it uploads the phone archive
that job kept, and builds nothing. `outside-testers.sh`, for the job of that name after it, gives the uploaded build to
the external testers. A `phone` dispatch starts that workflow, a `stable` one `release-stable.toml`, and each push to `main`
`release-development.toml`, each a run of its own, so no release waits for another's to end and a failed one holds back
itself alone; the phone's and the stable desktop's share the Mac release slot, and all three this signer. The signer takes one job at a time and
holds `outside-testers` until Apple has processed the build, so a desktop signature that falls due meanwhile waits for Apple. `announce.sh` serves `release-stable.toml`'s `announce` job, after `mirror` and the job `notes`
(`ops/release-notes.py`). `notes` gathers what changed since the stable release the mirror offers as the run starts, so
`mirror` waits on it. It also refuses a dispatch's payload that doesn't read, so `publish` waits on it too, whose tag can't be
taken back. `announce.sh` asks the signer to post those of the notes that came after the release `mirror` found offered before this one, which is a newer one
where a release held back went out while this one was built, under the release `publish` signed, in the room the job's env `ROOM`
names, which the signer's config bounds (`publish.app.announce.rooms`). The post is one sentence over a card that lists the notes,
a `json-render` block (programs `crates/lib/screens/json-render`). What the dispatch's payload says of the release (AGENTS.md, What changes
the app) comes with the notes, since `ops/release-notes.py` is what reads it: the sentence, and when a note holds.
Neither the signer nor conversations reads a card before it is posted, so one that did not draw would stand there as code. `announce.py`
therefore puts only words into one fixed shape, which `signer-tools-test.py` holds to the letter; send a new shape through
harness's `post` first, which refuses what would not draw.

| Tool | Reads | Writes in `out` |
|---|---|---|
| `developer-id.sh` | `inputs/macos/`: `ducktape-app-unsigned.app.tar.gz`, `entitlements.plist`, `helper-entitlements.plist`, `widgets-entitlements.plist` | `ducktape-app-aarch64-apple-darwin.dmg` (signed, notarized, stapled; it opens to the drag-to-Applications window `packaging/dmg/settings.py` lays out) and `ducktape-app-aarch64-apple-darwin.app.tar.gz` (the update archive) |
| `release-manifest.sh` | `inputs/linux/plan.json` and `ducktape-app-x86_64-unknown-linux-gnu.tar.gz`, `inputs/macos-sign/ducktape-app-aarch64-apple-darwin.app.tar.gz` and `ducktape-app-aarch64-apple-darwin.dmg`, `SIGNER_ENV_CHANNEL` | `<channel>.json`, `record.json`, `publish.json` and `upload-order` |
| `r2-mirror.sh` | `inputs/publish/<channel>.json` and `upload-order`, the same two archives and the DMG, `inputs/macos/<UUID>.dSYM.tar.gz`, `SIGNER_ENV_CHANNEL` | `offered.json`, the sequence the mirror offered as it came; over an older one it uploads to R2 the Mac build's symbols, the archives and the DMG, and the channel file after them, so a failed upload is mirrored again by a rerun and whoever reads a channel file, an installed app or the site's list of builds (landing `worker.js`), finds every file it names; before it, a copy of the channel file goes to `app/releases/<channel>/<sequence>.json`, and the symbols' name beside it, `<sequence>.symbols` |
| `r2-clear.sh` | nothing of `inputs/mirror/`, which the signer hands it: it reads R2 itself | `cleared.json`: how many files and bytes went and how many bytes stay; it deletes from R2 what no release still needs (below) |
| `ducktape-mirror.sh` | core's release-ducktape outputs: `inputs/programs/` (`programs-<sha256>.tar.zst`, `programs.sha256`, `release.json`), `inputs/web/` (`web-<sha256>.tar.zst`, `web.sha256`, `app.commit`, `app.time`) and `inputs/<platform>/ducktape-<platform>`, `halo-<platform>`, `ducktape-found-<platform>`, `ducktape-screens-<platform>`, `git-remote-duck-<platform>` and `ducktape-sealed-<platform>`, each with its `.sha256`, for `linux-x86_64`, `linux-aarch64` and `macos-aarch64`, and that build's `source.json`; `inputs/source/` (`core/`, `programs/` and `app/`, each a copy of that repository git reads from static files); `SIGNER_ENV_SOURCE`, the repository core's code is in | nothing; it refuses a `SIGNER_ENV_CHANNEL` other than `stable`, and uploads to R2 under `ducktape/` the programs pack and `ducktape-sealed` by `programs_time`, `anchors_time` and, when `release.json` names codes or a page, `codes_time` and `page_time` together, and the binaries by core `time` and `app_time` together. The web archive goes up with the pack when `release.json` names a page, and with the binaries when it names none. `release.signed.json` and `release.json` go last. |
| `testflight.sh` | `inputs/archive/Ducktape.xcarchive.tar.gz`, from the `archive` job | once it has uploaded to TestFlight, `publish.json`, asking for the tag `testflight/<build>`, and `uploaded.json`, the bundle id and build number it uploaded |
| `outside-testers.sh` | `inputs/testflight/uploaded.json` | `outside.json`: the build, and whether it was submitted to beta review, waits for the review of another build, was approved and is now released to the testers, or already stands past submission |
| `announce.sh` | `inputs/notes/notes.json`, `inputs/publish/<channel>.json`, `inputs/mirror/offered.json`, `SIGNER_ENV_CHANNEL`, `SIGNER_ENV_ROOM` | `publish.json` asking for posts (`announce.py`): one naming the release (the signed channel file's sequence and display) under one sentence, a card with each note, or the note itself where there is only one, its deploy details in that post's thread, each id `release-stable-<sequence>`, so a rerun posts nothing twice, and none when every change said `none` or the mirror offers a newer release, which told them |

- **developer-id** finds the Developer ID Application identity in the keychain, makes or reuses its
  provisioning profile (`ops/app-store-connect.swift profile`, with the notary key) for the bundle's own
  identifier and another for its widgets', a bundle of their own to macOS (`Contents/PlugIns/Widgets.appex`), and runs
  `ops/sign-app-macos.sh` over the unpacked bundle with the built commit's
  entitlements (`DUCKTAPE_ENTITLEMENTS`, `DUCKTAPE_HELPER_ENTITLEMENTS`, `DUCKTAPE_WIDGETS_ENTITLEMENTS`): `main` may
  not hold the entitlements that commit's app needs, and the profile check in `sign-app-macos.sh` still bounds
  them. A bundle with no widgets in it is refused. Then `spctl` assesses the DMG and the app.
- **release-manifest** builds `publish-release` from its own checkout before any key is read, then
  runs it with the release key over both archives and the Mac DMG
  (`--installer`, signed into the channel file's `installers`), signing each one's url under the mirror: `--sequence`, `--display` and `--published-at`
  (the commit's time, so every publish of one commit asks for the same tag, and the signer
  refuses a second record for it) come from `plan.json`, and `--record
  /shared/releases/app/` writes the release record. A stable's archives go into files too, each at
  `/shared/releases/app/stable/Ducktape-<platform>.tar.gz`, over the last one, so files holds one copy per
  platform. A development release puts none there: it comes with every landing, half a gigabyte each time that
  every member would write, and R2 holds the last five of both channels. The archives stay in the check's work folder
  beside `out`, which `publish.json` names, so the signer commits a stable's into files and pushes the
  tag `release/<channel>/<sequence>` without putting them twice. `upload-order` is what
  `publish-release` printed: each archive's name, then the DMG's, in the order R2 takes them, the
  channel file last. It touches no mirror: a publish the signer refuses leaves R2 as it was.
- **ducktape-mirror** publishes the node release core's `.forge/workflows/release-ducktape-stable.toml`
  builds, for its `mirror` job, under `ducktape/` (core `ops/README.md` § A
  ducktape release). It checks each file against its sha256, then uploads to that folder in R2: the
  programs pack and the web archive first (immutable, named by their sha256), with each platform's
  `ducktape-sealed-<platform>` (a person's encrypted conversations and folders from a terminal, programs
  `crates/lib/encryption/ducktape-sealed`) and its `.sha256`,
  then each platform's `ducktape-<platform>`, `halo-<platform>` (the halo binary),
  `ducktape-found-<platform>` (the founding CLI, app `crates/found`), `ducktape-screens-<platform>` (what
  draws an app's screens for whoever builds one, app `crates/screens`) and `git-remote-duck-<platform>`
  (git's helper for `duck://` links alone, core `crates/git-remote-duck`), each with its `.sha256`, then
  `release.signed.json`, then `release.json`: the core commit
  and its time (`commit`, `time`), the founding CLI's app commit (`app`, `app_time`),
  the pack's sources (`programs`, `programs_time`; `anchors`, `anchors_time`: the commit of the repository
  whose file names the networks the pack recommends; for a pack that founds from released codes, `codes`,
  `codes_time`: the commit of the repository that lists them; and, for a pack that holds a web app, `page`,
  `page_time`: the app commit it was built from), under `binaries` each ducktape binary's url, sha256 and size, under `halo` each halo
  binary's, under `found` each ducktape-found binary's, under `screens` each ducktape-screens binary's and under `git` each git-remote-duck binary's, and under
  `commands`, by its name and then by platform, each command built of programs: `ducktape get` puts whatever stands
  there beside `ducktape`, so a command joins by its name in this tool and a build in core's `ops/release-ducktape.sh`. A ducktape and a halo name `blob` too, the id (sha256) a network keeps them
  under once it votes that core: a node offers its network the release's core by it, before anyone downloads one.
  `source` says what the node and halo binaries are built from, so a vote for that core carries it and anyone
  builds them again (core `ducktape core check`): the `repository` the job names in env `SOURCE`, and from the
  `source.json` core's build leaves beside each platform's binaries the `inputs` and the newest protocol
  version it `executes`. The three platforms' are one source, so ones that differ are refused, as are a
  platform without one and a job that names no repository for them. A core that leaves none names no
  `source`, and a new core never keeps the one before's. `by_hand` lists what people do themselves for that
  core and the ones before it, as core's release hands it over (core `ops/README.md` § A ducktape release). A
  release that hands none over, as one that only makes a new pack or moves the app does, keeps the list
  that stands.
  `release.signed.json` holds that text and the release key's signature over it under a namespace of its own
  (`NODE_RELEASE_NS`, so no node release's signature is an app release's), in one file with the handovers that lead
  to that key (Changing the release key): a node takes its apps and a new core and the app takes a founding's node
  from it alone, so whoever serves the bucket can hand neither a file of its own. The tool builds
  `sign-node-release` (crates/updater) from the signer's checkout before it reads any key, and hands it the newest
  date the record names as the release's sequence. It signs before the first upload: the
  binaries keep their names from release to release, so a signature refused after they went up would leave
  the published record naming other files.
  Before any of it goes the release's source, to `source/<repo>/`, which anyone clones with plain git and which
  `source`'s `repository` names: first, so no record ever names a copy that isn't there. Each copy goes up packs first
  (immutable, by their own names; `r2-clear` leaves the newest five, since a clone may be under way), then the list of them, `HEAD` and `info/refs`, which no
  cache keeps, so whoever reads a new commit finds its pack. A copy that isn't at the commit this release names for it is refused.
  A core that hands no source over publishes none.
  It reads that folder's `release.json`
  from the bucket itself, not through the CDN. A missing key means no release yet. A read error
  or missing date stops publication. A legacy record dates its pack by `time` if necessary;
  the first complete build at the same or newer core supplies its missing app version.
  Repeated commits do not advance. Different commits with the same date cannot be ordered.
  Neither core nor app may go backwards: either one advancing replaces the whole binary set. The
  pack does the same with programs, anchors, codes and page, and the commands built of programs with it, so one made of newer codes alone goes out too. A record that names no anchors, codes or page yet
  takes the first pack that does. The two halves can stand at different app commits, so each names its own.
  Core and this repository land apart, so both kinds of core release are taken, and the web archive goes
  up with the half that needs it. A `release.json` that names a page comes with a pack that holds it: the
  archive goes with the pack, so every page a pack ever carried stays published. One that names none
  comes from a core whose binaries fetch the archive by its sha256: it goes with the binaries, and a pack
  without a page takes the held record's `page` and `page_time` out as it replaces one that had them.
  A build that advances one input and takes back another is refused whole, never published in part.
- **r2-mirror** runs only once `publish` passed, so only a release that is recorded and tagged
  reaches installed apps. It checks that the signed channel file names exactly the archives and the
  installer handed over (each by its sha256). First it uploads the Mac build's symbols, to `app/symbols/` under the name the
  build gave them (`README.md` of this repository says how a crash report is read with them), so whatever release a person
  runs has its symbols kept. Then it uploads by the names and in the order `upload-order` holds
  (it works out no name itself, so a renamed archive changes only `publish-release`), each name
  matched to the one handed-over file whose sha256 it carries: archives and the DMG first (immutable cache)
  and the channel file last, and only when the mirror's `<channel>.json` publishes an older
  sequence.
- **r2-clear** runs after each mirrored release, of either channel, and deletes what nothing needs any
  more, since everything a release puts in R2 has a name of its own and nothing else takes it out. It
  keeps every build that a channel file under `app/` names, an ended channel's included, and those of
  the last five releases of stable and of development, which the copies `r2-mirror` leaves under
  `app/releases/` name; older copies go with their builds. Of the Mac symbols it keeps the newest 100, and
  those of the same last five releases, which `<sequence>.symbols` beside each copy names, so a stable
  that stays current while development releases go by keeps its own. Until each channel has five copies
  it deletes no build and no symbols. In each folder of `ducktape/` it keeps the programs
  pack that folder's `release.json` names and the newest five, and of each copy under `source/` the pack
  `objects/info/packs` lists and the newest five, so a clone under way finds its own. Web archives, the
  binaries, channel files and whatever else the bucket holds stay. A deletion can't be taken back, so a
  missing `stable.json` or `development.json`, a file that names what to keep and does not read, or a
  list of packs that names none deletes nothing. It is a job of its own that no other needs, so a
  failure holds back no release, and it prints every file it deletes to the signer's log.
- **testflight** takes `inputs/archive/Ducktape.xcarchive.tar.gz` (the one release-phone's
  `archive` job packed with `ops/testflight-archive.sh` on the Mac release slot, handed over with
  the outputs that job's builder recorded) and refuses to go on without it, before any key is
  read. It unpacks it, takes its build number (`CFBundleVersion`, the commit's committer time) and runs
  `xcodebuild -exportArchive` with destination `upload`, `publisher.env`'s `APPLE_TEAM` and the notary key, which
  signs with a cloud-managed distribution certificate (`-allowProvisioningUpdates`; the key's role
  must be Admin, or App Manager with access to those certificates). Then it asks the signer for the tag `testflight/<build>` on
  the commit. TestFlight refuses a build number it already has, so a second run of one commit fails
  at the upload. The signer publishes nothing for a tool that fails, so the upload is the last thing here that
  Apple can refuse: what comes after it is another job's.
- **outside-testers** runs `ops/app-store-connect.swift beta` with the notary key and the checkout's
  `phone/ios/testflight/external.json` over the build `testflight` uploaded, which gives it to the external testers and sends
  it to Apple's beta review (`phone/README.md`, External testers). It uploads nothing, so whether it failed or its build waits, it is run again
  alone.

## Installing

The tools run from a checkout of app at a fixed `main` commit, never the built one: its path in the
signer's `config.json`, with `cargo`, `python3` (holding dmgbuild: `pip3 install --user --require-hashes -r
ops/signer/dmgbuild-requirements.txt`), `swift`, `aws`, Xcode's tools and bash 5 or later (Homebrew's `bash`, ahead of macOS's
`/bin/bash` 3.2) on the LaunchAgent's `PATH`. Each tool runs under the first `bash` on that
`PATH`, as `signer-tools-test.py` runs them, by path, and refuses an older bash; `testflight` exports with `/usr/bin` first, since Xcode's export pairs
`/usr/bin/rsync` with the first `rsync` on `PATH`. The
`git-remote-duck` on that `PATH` is a link to the released `ducktape` (`https://dl.ducktape.industries/ducktape/ducktape-macos-aarch64`),
since cargo fetches app's `duck://` dependencies with it and an older one may not read the addresses `Cargo.toml` names.
Moving the checkout ends with `cargo build --locked --release -p ducktape-updater --bins` in it, on the LaunchAgent's `PATH`:
if that fails, no release can be signed from that commit.
`r2-mirror` takes the channels' branches as `release-manifest` does, and `r2-clear`, which mirrors no
channel of its own, names `main` alone:

```json
"repos": {"app": {"developer-id": ["main"], "testflight": ["main"], "outside-testers": ["main"],
                  "release-manifest": {"stable": ["main"], "development": ["main"]},
                  "r2-mirror": {"stable": ["main"], "development": ["main"]},
                  "r2-clear": ["main"],
                  "announce": ["main"]}},
"tools": {"developer-id": ["<app checkout>/ops/signer/developer-id.sh"],
          "release-manifest": ["<app checkout>/ops/signer/release-manifest.sh"],
          "r2-mirror": ["<app checkout>/ops/signer/r2-mirror.sh"],
          "r2-clear": ["<app checkout>/ops/signer/r2-clear.sh"],
          "testflight": ["<app checkout>/ops/signer/testflight.sh"],
          "outside-testers": ["<app checkout>/ops/signer/outside-testers.sh"],
          "announce": ["<app checkout>/ops/signer/announce.sh"]},
"publish": {"app": {"release-manifest": {"files": "/shared/releases/app/", "tags": "release/"},
                    "testflight": {"tags": "testflight/"},
                    "announce": {"rooms": ["release"]}}}
```

Every key is read from the keychain at use, never from a file the signer keeps: the Developer ID
Application identity (its private key allowing `codesign`), and generic passwords of service
`dev.ducktape.signer`, by account:

| Account | Holds |
|---|---|
| `notary-key` | the App Store Connect API key's `.p8`, base64 on one line (`base64 -i AuthKey_<id>.p8`), since `security -w` prints a value with line breaks as hex; for notarization, the profile and TestFlight |
| `notary-key-id`, `notary-issuer` | that key's id and issuer |
| `release-signing-key` | the self-update seed, 64 hex (`RELEASE_SIGNING_KEY`) |
| `r2-access-key-id`, `r2-secret-access-key`, `r2-account-id`, `r2-bucket` | the R2 mirror's credentials and bucket |

`SIGNER_KEYCHAIN` names the keychain that holds them, when it isn't the default search list.
Nothing a tool prints names a key; what it prints stays in the signer's own log.

### Changing the release key

The app pins one key (`RELEASE_KEY`, `publisher.env`) and never needs a new pin:
`crates/updater/release-keys.json` holds the handovers made since, each signed by the key before
it. The app, `publish-release` and `sign-node-release` are all built with that file, and every channel file and
`release.signed.json` carry the whole of it, so an install reaches the newest key at its next check however
many releases it missed, with updating automatically off too, and a node goes on reading its channel. A handover is only ever added at the end: an install
refuses a chain that parts from the one it walked (`handover_forked`).

- **To name the next key**, run `RELEASE_SIGNING_KEY=<the newest key's seed> cargo run -p
  ducktape-updater --bin hand-over -- <the next key, 64 hex> <first sequence | reserve>` and land
  what it prints as `release-keys.json`. A sequence is a commit's time in unix seconds: the next
  key signs every release from that one on, and `publish-release` and `sign-node-release` refuse any other seed.
  The seed of the key in use is read as these tools read it, in a shell its keychain is unlocked for:
  `security find-generic-password -s dev.ducktape.signer -a release-signing-key -w "$SIGNER_KEYCHAIN"`.
- **To keep a spare**, name it with `reserve`: it signs no release, and may sign the next handover.
  Its seed is for the day the key in use is lost, so it is kept away from this Mac. From then on
  the spare is the newest key, so it signs every later handover, a planned one too: with every copy
  of its seed lost, the installs that are out can be led to no other key. Keep two copies apart.

  Any Mac with Xcode's tools makes one, offline, on a USB stick named `SPARE`; a file already
  there is left as it is, and nothing secret is printed:

  ```sh
  cd /Volumes/SPARE && swift -e 'import Foundation; import CryptoKit; let seed = Curve25519.Signing.PrivateKey().rawRepresentation; try Data(seed.map { String(format: "%02x", $0) }.joined().utf8).write(to: URL(fileURLWithPath: "ducktape-spare-key.txt"), options: .withoutOverwriting); print("saved")'
  ```

  This prints the public key of the seed on the stick, which `hand-over` takes. Later it checks a
  copy: it prints the `to` of the spare's handover in `release-keys.json`, or that copy is no good.

  ```sh
  cd /Volumes/SPARE && swift -e 'import Foundation; import CryptoKit; let hex = Array(try String(contentsOfFile: "ducktape-spare-key.txt", encoding: .utf8).filter(\.isHexDigit)); let seed = Data(stride(from: 0, to: hex.count, by: 2).compactMap { UInt8(String(hex[$0...$0 + 1]), radix: 16) }); print(try Curve25519.Signing.PrivateKey(rawRepresentation: seed).publicKey.rawRepresentation.map { String(format: "%02x", $0) }.joined())'
  ```
- **When the key in use is lost or has leaked**, run `hand-over` with the spare's seed, naming a
  new key from one past the last release you published. An install that has that release then takes
  nothing the old key signs. Name a new spare right after, with the new key's seed. Without a
  spare, a lost key cannot be replaced on the installs that are out.
- **Once the new key has signed a node release**, raise `RELEASE_KEY` in core's
  `crates/noded/src/catalog/online.rs` to it. A node follows the handovers from the key its build pins
  and keeps no memory of them, so a core that pins the new key takes nothing the old one signs, and one that is
  out goes on taking what either signs. Raised before that signature, a core would refuse the release it is in.
- A new chain reaches installs once the checkout these tools run from holds it: move the signer's
  checkout to that commit, then publish. The keychain's `release-signing-key` changes with the
  first release the new key signs.

`signer-tools-test.py` runs every tool here over stubs of `security`, the signing scripts,
`cargo`, `curl`, `aws` and `xcodebuild` (`python3 ops/signer/signer-tools-test.py`, on Linux too).
`ops/app-store-connect-test.py` runs the tool `outside-testers` asks Apple with, over Apple's answers it plays itself, on a
Mac (`python3 -B ops/app-store-connect-test.py`). No check runs it, so a change to `ops/app-store-connect.swift` does.
