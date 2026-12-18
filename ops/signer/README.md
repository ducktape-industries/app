# The signer's tools for the app

The signer (core `ops/signer/signer.py`, its manual in core `ops/README.md` § Signing on a Mac) runs
only its own pinned tools. These three sign, publish and mirror the app's releases, for the release
workflows' `macos-sign`, `publish` and `mirror` jobs (`.forge/workflows/release-stable.toml`, a
`stable` dispatch, and `release-development.toml`, each push to `main`). Each is called as
`<tool> <inputs> <out>`, with every needed job's outputs at `inputs/<job>/<path>` and `SIGNER_*`
set; what it writes in `out` the signer records as the check's outputs. `publish` and `mirror`
also wait on the workflows' `contract` job, which runs `ops/contract-gate.py` once `linux` and
`macos-sign` are done: `live N` while duckpond's `/v1/status` answers the commit's `NODE_CONTRACT`,
`held N` while it answers an older one, so a release built for the next contract is published
before the roll and held, not offered, until the `switch` workflow offers it at the roll
(`python3 ops/contract-gate-test.py` tests the gate). The gate's line is that job's
output, `contract.txt`: the signer takes a need only with the outputs its builder recorded, so a
job that kept nothing would refuse `publish`, and `publish` also needs `setup-wire`, which keeps
`setup-wire.txt`. Both jobs pipe their check through `tee` under `bash -o pipefail`, so its output
reaches the check's log even when it fails, and the job ends with the check's status. The three signing jobs name `signer-eddy`
(account 63) as their only runner, so no other account can claim or report them. The fourth tool,
`testflight.sh`, signs and uploads the phone's TestFlight builds for `release-stable.toml`'s
`testflight` job (after its `mirror`), which names signer-eddy too: it uploads the phone archive the same run's
`archive` job kept, and builds nothing; `publish` and `mirror` do not need `archive`, so a failed
phone archive holds back TestFlight alone and the desktop release goes out. `announce.sh` serves `release-stable.toml`'s `announce` job (after `mirror` and the pods job `notes`,
`ops/release-notes.py`, which gathers the notes since the stable release the mirror offered before this one, so
`mirror` waits on it): it asks the signer to post those notes under the release `publish` signed, in the room the job's env `ROOM`
names, which the signer's config bounds (`publish.app.announce.rooms`); a held release's notes wait in the
mirror under its sequence for `switch.sh` to announce at the roll, and since each counts from the release offered then, the one the roll offers covers every release held before it. One more serves a contract roll:
`switch.sh` for `switch.toml` (a `switch` dispatch once duckpond answers the new contract). It uses `r2.sh`,
which writes `contract/<N>/<client>.json` in R2, the record core's `ducktape roll` waits on for
each client (desktop-stable, phone) before it stamps N, after
`<client>.json.sig`, the release key's signature over the record's bytes under its own namespace
(`RECORD_NS`, so no record signature is a release signature): `r2.sh` builds
`sign-record` (crates/updater) from the signer's checkout before it reads the key, as
`release-manifest` builds `publish-release`.

| Tool | Reads | Writes in `out` |
|---|---|---|
| `developer-id.sh` | `inputs/macos/`: `ducktape-app-unsigned.app.tar.gz`, `entitlements.plist`, `helper-entitlements.plist` | `ducktape-app-aarch64-apple-darwin.dmg` (signed, notarized, stapled; it opens to the drag-to-Applications window `packaging/dmg/settings.py` lays out) and `ducktape-app-aarch64-apple-darwin.app.tar.gz` (the update archive) |
| `release-manifest.sh` | `inputs/linux/plan.json` and `ducktape-app-x86_64-unknown-linux-gnu.tar.gz`, `inputs/macos-sign/ducktape-app-aarch64-apple-darwin.app.tar.gz` and `ducktape-app-aarch64-apple-darwin.dmg`, `SIGNER_ENV_CHANNEL` | `<channel>.json`, `record.json`, `publish.json` and `upload-order` |
| `r2-mirror.sh` | `inputs/publish/<channel>.json` and `upload-order`, the same two archives and the DMG, `inputs/contract/contract.txt`, `SIGNER_ENV_CHANNEL` | nothing; it uploads to R2 the archives and the DMG, the download page `index.html` (`download-page.py`: this channel file, and the other channel and both node releases as the mirror holds them, each linked by the urls it names and left out while one of them doesn't answer), and the channel file after them, so a failed upload is mirrored again by a rerun; on `held N` the channel file goes to `app/contract/<N>/<channel>.json` with no page; either way the record `contract/<N>/desktop-<channel>.json` comes last, alone over a channel file of the same sequence |
| `ducktape-mirror.sh` | core's release-ducktape outputs: `inputs/programs/` (`programs-<sha256>.tar.zst`, `programs.sha256`, `release.json`), `inputs/web/` (`web-<sha256>.tar.zst`, `web.sha256`, `app.commit`, `app.time`) and `inputs/<platform>/ducktape-<platform>`, `halo-<platform>` and `ducktape-found-<platform>`, each with its `.sha256`, for `linux-x86_64`, `linux-aarch64` and `macos-aarch64` | nothing; it uploads to R2 under `ducktape/`, or `ducktape/development/` for `SIGNER_ENV_CHANNEL` `development`, the programs pack by `programs_time` and the web pack and binaries together by core `time` and `app_time`. Stable takes a complete build; development also takes a programs pack alone. It writes the download page to `app/index.html` and the release record last. |
| `testflight.sh` | `inputs/contract/contract.txt` and `inputs/archive/Ducktape.xcarchive.tar.gz`, from the `archive` job or, at a roll, the held one `switch` hands over | `publish.json`, asking for the tag `testflight/<build>`; on `live N` it uploads to TestFlight, then writes the record `contract/<N>/phone.json` naming the build; on `held N` it puts the archive at `contract/<N>/phone/` in R2 with the record `contract/<N>/phone.json` |
| `announce.sh` | `inputs/notes/notes.json`, `inputs/publish/<channel>.json`, `inputs/contract/contract.txt`, `SIGNER_ENV_CHANNEL`, `SIGNER_ENV_ROOM` | on `live N`, `publish.json` asking for posts (`announce.py`): one naming the release (the signed channel file's sequence and display) with each note, its deploy details in that post's thread, each id `release-stable-<sequence>`, so a rerun posts nothing twice, and none when every change said `none`; on `held N`, nothing: it puts the notes at `app/contract/<N>/<channel>-notes/<sequence>.json` in R2 |
| `switch.sh` | `inputs/contract/contract.txt` (`live N` only), `SIGNER_ENV_CHANNEL`, `SIGNER_ENV_ROOM` | `publish.json` asking for the held notes' posts, as `announce.sh` would, when `ROOM` is set and the mirror holds notes for the release it switches (`app/contract/<N>/<channel>-notes/<sequence>.json`); `stable` or `development` copies `app/contract/<N>/<channel>.json` over `app/<channel>.json`, with the download page, when it is newer; `phone` fetches the held archive, checks its sha256 against `contract/<N>/phone.json` and uploads it with `testflight.sh` |

- **developer-id** finds the Developer ID Application identity in the keychain, makes or reuses its
  provisioning profile (`ops/apple-profile.swift`, with the notary key) for the bundle's own
  identifier, and runs `ops/sign-app-macos.sh` over the unpacked bundle with the built commit's
  entitlements (`DUCKTAPE_ENTITLEMENTS`, `DUCKTAPE_HELPER_ENTITLEMENTS`): `main` may not hold the
  entitlements that commit's app needs, and the profile check in `sign-app-macos.sh` still bounds
  them. Then `spctl` assesses the DMG and the app.
- **release-manifest** builds `publish-release` from its own checkout before any key is read, then
  runs it with the release key over both archives and the Mac DMG
  (`--installer`, signed into the channel file's `installers`), signing each one's url under the mirror: `--sequence`, `--display` and `--published-at`
  (the commit's time, so every publish of one commit asks for the same tag, and the signer
  refuses a second record for it) come from `plan.json`, and `--record
  /shared/releases/app/` writes the release record. The archives stay in the check's work folder
  beside `out`, which `publish.json` names, so the signer commits them into files and pushes the
  tag `release/<channel>/<sequence>` without putting them twice. `upload-order` is what
  `publish-release` printed: each archive's name, then the DMG's, in the order R2 takes them, the
  channel file last. It touches no mirror: a publish the signer refuses leaves R2 as it was.
- **ducktape-mirror** publishes the node release core's `.forge/workflows/release-ducktape-stable.toml`
  builds, for its `mirror` job, under `ducktape/`, and with `CHANNEL` `development` the one
  `release-ducktape-development.toml` builds, under `ducktape/development/` (core `ops/README.md` § A
  ducktape release). It checks each file against its sha256, then uploads to that folder in R2: the
  programs and web packs first (immutable, named by their sha256, which each binary's build names),
  then each platform's `ducktape-<platform>`, `halo-<platform>` (the halo binary) and
  `ducktape-found-<platform>` (the founding CLI, app `crates/found`), each with its `.sha256`, then
  the download page to `app/index.html` (`download-page.py`), then `release.json`: the core commit
  and its time (`commit`, `time`), the web and CLI source (`app`, `app_time`),
  the pack source (`programs`, `programs_time`), under `binaries` each ducktape binary's url, sha256 and size, under `halo` each halo
  binary's, and under `found` each ducktape-found binary's. It reads that folder's `release.json`
  from the bucket itself, not through the CDN. A missing key means no release yet. A read error
  or missing date stops publication. A legacy record dates its pack by `time` if necessary;
  the first complete build at the same or newer core supplies its missing app version.
  Repeated commits do not advance. Different commits with the same date cannot be ordered.
  Neither core nor app may go backwards: either one advancing replaces the whole binary set.
  Stable never publishes only part of a build with conflicting advances and regressions.
  Development can advance the pack independently and keeps any newer pack in the bucket.
- **r2-mirror** runs only once `publish` passed, so only a release that is recorded and tagged
  reaches installed apps. It checks that the signed channel file names exactly the archives and the
  installer handed over (each by its sha256), then uploads to R2 by the names and in the order `upload-order` holds
  (it works out no name itself, so a renamed archive changes only `publish-release`), each name
  matched to the one handed-over file whose sha256 it carries: archives and the DMG first (immutable cache)
  and the channel file last, and only when the mirror's `<channel>.json` publishes an older
  sequence.
  On `held N` it puts the channel file at `app/contract/<N>/<channel>.json` instead (its sequence
  read there) and leaves the page and the channel file installed apps read as they are. Either way it
  writes the record `contract/<N>/desktop-<channel>.json` last, naming the channel file and its
  sequence; over a channel file of the same sequence it uploads only that record, so a rerun records
  a release that is already out.
- **switch** runs only on the contract job's `live N`: once duckpond answers N, `stable` and
  `development` copy the channel file held for N over the one installed apps read, after the download
  page, when its sequence is newer, and `phone` uploads the held archive through `testflight.sh`
  once its sha256 is the record's, that run's record replacing the held one. It asks for no tag: the
  hold did.
- **testflight** takes `inputs/archive/Ducktape.xcarchive.tar.gz` (the one release-stable's
  `archive` job packed with `ops/testflight-archive.sh` on the Mac release slot, handed over with
  the outputs that job's builder recorded) and refuses to go on without it, before any key is
  read. It unpacks it, takes its build number (`CFBundleVersion`, the commit's committer time) and runs
  `xcodebuild -exportArchive` with destination `upload`, team `8464KRUNQG` and the notary key, which
  signs with a cloud-managed distribution certificate (`-allowProvisioningUpdates`; the key's role
  must be Admin, or App Manager with access to those certificates). Then it writes the record
  `contract/<N>/phone.json` naming the build and asks the signer for the tag `testflight/<build>` on the commit. TestFlight refuses
  a build number it already has, so a second run of one commit fails at the upload. On `held N` it
  reads no App Store Connect key and uploads nothing to TestFlight: it puts the archive at
  `contract/<N>/phone/` in R2 with the record `contract/<N>/phone.json`, for `switch` at the roll.

## Installing

The tools run from a checkout of app at a fixed `main` commit, never the built one: its path in the
signer's `config.json`, with `cargo`, `python3` (holding dmgbuild: `pip3 install --user --require-hashes -r
ops/signer/dmgbuild-requirements.txt`), `swift`, `aws`, Xcode's tools and bash 5 or later (Homebrew's `bash`, ahead of macOS's
`/bin/bash` 3.2) on the LaunchAgent's `PATH`. Each tool runs under the first `bash` on that
`PATH`, as `signer-tools-test.py` runs them, by path, and refuses an older bash; `testflight` exports with `/usr/bin` first, since Xcode's export pairs
`/usr/bin/rsync` with the first `rsync` on `PATH`. `r2-mirror` takes the channels' branches as `release-manifest` does:

```json
"repos": {"app": {"developer-id": ["main"], "testflight": ["main"],
                  "release-manifest": {"stable": ["main"], "development": ["main"]},
                  "r2-mirror": {"stable": ["main"], "development": ["main"]},
                  "switch": ["main"], "announce": ["main"]}},
"tools": {"developer-id": ["<app checkout>/ops/signer/developer-id.sh"],
          "release-manifest": ["<app checkout>/ops/signer/release-manifest.sh"],
          "r2-mirror": ["<app checkout>/ops/signer/r2-mirror.sh"],
          "testflight": ["<app checkout>/ops/signer/testflight.sh"],
          "switch": ["<app checkout>/ops/signer/switch.sh"],
          "announce": ["<app checkout>/ops/signer/announce.sh"]},
"publish": {"app": {"release-manifest": {"files": "/shared/releases/app/", "tags": "release/"},
                    "testflight": {"tags": "testflight/"},
                    "announce": {"rooms": ["release"]}, "switch": {"rooms": ["release"]}}}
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

`signer-tools-test.py` runs every tool here over stubs of `security`, the signing scripts,
`cargo`, `curl`, `aws` and `xcodebuild` (`python3 ops/signer/signer-tools-test.py`, on Linux too).
