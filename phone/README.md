# The phone app

`crates/phone` (the shell) in the iOS launcher (`ios/`, XcodeGen) and the Android one (`android/`). How to build each:
the head of `Makefile`.

## Sheet handles

A shared view's sheet handle follows a finger drag between its detents. Releasing
near the bottom asks the view to dismiss it; cancelling the gesture returns to
the current detent. Only the handle claims this drag, leaving the sheet's content
scrolling to its own controls.

## The checks a change gets

- **Kotlin:** run `make -C phone android-check` (`compileDebugKotlin` alone, no Rust and no NDK) directly in an ordinary build Pod for changes to `android/`, with its JDK, SDK and Gradle home supplied by the build environment.
- **Swift:** `make -C phone ios-check` type-checks `App.swift`, `Artifact.swift` and `DeviceKeyStore.swift` against `Phone.h`, and the driver, with `swiftc -typecheck` (seconds; no Rust, XcodeGen or simulator). `.forge/workflows/phone.toml` runs it on the mac relay for every change into `dev` and every push to `dev`. It is reported, never required: a Mac that sleeps holds no merge. It doesn't link, so an `@_cdecl` or `Phone.h` name Rust lacks shows only at `ios-sim` or the TestFlight archive.

## HTTPS links

The phone accepts `https://ducktape.industries/link/<chain>/<program>/<tail>`.
The part after `/link/` is the canonical `duck://` authority and path, with its
original percent encoding. It names the same network, program and target as the
custom-scheme link. The phone validates that grammar, then uses its existing
login, network selection and view routing. Unrelated web pages stay web pages.
Malformed link targets are rejected rather than sent back to the browser.

On iOS, `Ducktape.entitlements` declares `applinks:ducktape.industries`. The scene
delegate forwards browsing-web activities both at launch and while running to
the existing URL input callback. The signing App ID and provisioning profile must
also enable Associated Domains. The domain must serve a matching
`/.well-known/apple-app-site-association` over HTTPS without a redirect. Only
`/link/*` belongs to app links; the site's root and other pages remain the website.
Publishing that file and choosing the uninstalled-browser experience require the
domain owner's authorization. Source configuration alone is not installed proof:
verify an external tap on a signed installed build, cold and warm, including the
intended root/reply and login/access outcomes.

## The app's log

`ducktape::perf` `blob_download` records count HTTP response-body bytes actually received by each
batched whole-blob or range stream, including framing and partial/cancelled responses. Sum
`bytes_received` for a cold join; disk-cache hits produce no download record. Whole-batch streams can
also carry images: these are not uniquely component-identified counts. Singular-blob reads, other RPC
bodies, HTTP headers and TLS overhead are outside this decoder metric.

`join_start` and `home_drawn` use `since_start_ms` from the same monotonic startup clock, independently
of the debug counters. For one cold connection attempt, subtract its `join_start` value from the first
`home_drawn` value. `first=true` is the first painted network Home in that shell, not the offline browser
Home. `ready=false` means its grid still says Loading; the first subsequent ready paint records
`first=false ready=true`. If the first paint is already ready, one record has both flags true. This makes
first paint and loading completion distinguishable without an AX poll or a render-function timestamp.
The marker runs in GPUI paint after Home's children; it does not measure the compositor's scanout.

The phone writes the desktop's log format (`ducktape_host::backend::app_log`: tracing's lines at `info` plus what
`RUST_LOG` adds, a panic's backtrace as `app_panic`) to `app.log` in the app container's caches (`<Caches>/ducktape/`
on iOS, `cacheDir/ducktape/` on Android). Each launch begins it afresh and keeps the one before as `app.previous.log`.
iOS writes it to stderr too (Xcode's console), and Android to logcat. Account › This phone › **Share the app's log**
copies both, the launch before first, to `ducktape-<phone>-<day>-<hhmm>Z.log` and hands the copy to the OS (iOS's share
sheet, Android's create-document dialog). The shell removes the copy once the person is through.

## The artifact sheet

On iOS an artifact piece (a page attachment, drawn as its link line where the host has no web view) opens full screen
in WebKit: `ios/Artifact.swift`, its Rust side `crates/phone/src/os/ios/artifact.rs`, the host's `contract::Artifacts`.
- Every `duck://` request is the host's read (`runtime::artifact`), answered with `crates/artifact-fence`'s policy and
  `no-store`; `duck` is the only scheme registered, and the data store is the sheet's own and not kept.
- The fence's content rule list, compiled once a launch, is on the web view before its first load; a list that does
  not compile shows why and loads nothing.
- The main frame stays on an address the host serves. A link the person taps (a trusted click, heard in an isolated
  world the page can't reach) opens in place when the host serves it, else closes the sheet and opens in the app. A
  script's popup or departure is refused.
- A script at document start, in every frame, deletes WebRTC's constructors.
- Back or Escape closes it; a change to the followed file reloads it. Android keeps the link line.

## The mac service's driver

`ios/Driver/Driver.swift` is an XCUITest bundle (`DucktapeDriver`, the `Ducktape` scheme's test target, so never in the
archive) through which the mac service (core `ops/mac/mac.py`) taps the system UI the app's AX door can't see: the photo
picker, permission alerts. `make -C phone ios-driver`, after `ios-sim`, builds it for testing and prints its
`.xctestrun`. The Mac runs that with `xcodebuild test-without-building`, and the driver takes `{tap, app, deadline_ms}`
commands from the Mac at `TEST_RUNNER_DUCKTAPE_DRIVER`, tapping the first element of `app` whose label contains `tap`.

## How a build reaches TestFlight

`.github/workflows/testflight.yml`, on each push to `dev` that changes what the phone is built from (`crates/`,
`phone/`, `assets/`, `Cargo.*`, `rust-toolchain.toml`, the workflow), and on demand:

1. **plan** (GitHub's Ubuntu): the build number is the commit's committer time (`git show -s --format=%ct`), as the
   desktop release's sequence. One commit is always one number, a later `dev` commit a higher one, all far above the
   Expo builds' 2 and 3. If the tag `testflight-<build>` exists, TestFlight has it: the run stops here.
2. **archive** (the self-hosted runner `mac-byeongsu`): `make -C phone ios-archive BUILD=<build>` builds the phone's
   library for `aarch64-apple-ios` without the AX door and archives the app unsigned; `ios/privacy-scan.sh` fails the
   run if the binary reaches a required-reason API that `ios/PrivacyInfo.xcprivacy` does not declare. The only job
   that runs the commit's code; it sees no secret.
3. **upload** (the same runner, environment `release`, which admits `dev` and `main` only): no checkout; `xcodebuild
   -exportArchive` signs the archive with a cloud-managed distribution certificate through the App Store Connect API
   key (`-allowProvisioningUpdates`) and uploads it, then tags the commit `testflight-<build>`. App Store Connect
   processes the build (minutes) and offers it to the internal testers.

An upload waits on **contract** (GitHub's Ubuntu, after archive): `ops/contract-gate.py` on the commit, which stops
the run unless duckpond's `/v1/status` answers the contract its `NODE_CONTRACT` speaks. An upload is the release to
the testers, so no phone is offered an app on another contract. A build for the next contract is signed and exported
before the roll with `upload` off, which skips the check, and is uploaded by a run after the roll.

Version `0.1.0` (`ios/Info.plist`), bundle id `industries.ducktape.mobile`, team `8464KRUNQG`: the Expo app's App Store
Connect record, so this build replaces it for testers.

### The secrets

Organization secrets, the team's App Store Connect API key (the one the desktop DMG's notarization uses):

| secret | what |
|---|---|
| `APPLE_NOTARY_KEY` | the key's `.p8` file, as text |
| `APPLE_NOTARY_KEY_ID` | its key id |
| `APPLE_NOTARY_ISSUER` | the team's issuer id |

Cloud-managed signing and the upload need the key's role to be **Admin** (or App Manager with access to cloud-managed
distribution certificates); notarization alone works with less.

### Running it by hand

- From GitHub: Actions > testflight > Run workflow on `dev`. `upload` off signs and exports without uploading: the
  check that the key can sign.
- `gh workflow run testflight.yml --ref dev -f upload=false`.
- On a Mac with Xcode, XcodeGen and the Rust targets: `make -C phone ios-archive BUILD=1` gives
  `phone/ios/build/Ducktape.xcarchive`; Xcode's Organizer (or `xcodebuild -exportArchive`) signs and uploads it.

## The runner

`mac-byeongsu` is a tart VM (`gh-runner`, macOS 26) on the Mac `mac-byeongsu`, kept up by a LaunchAgent there. To give
a rebuilt VM what the phone needs, run on that Mac, as the VM's owner:

    ops/runner-ios-setup.sh

It copies the host's `/Applications/Xcode.app` into the VM (no Apple ID), selects it, accepts the license, runs
Xcode's first launch, downloads the Metal Toolchain, adds Rust's iOS targets and installs XcodeGen at a pinned
version and digest. It can be rerun; Xcode is copied again only when the host's build differs. App Store Connect
takes builds only from a current Xcode: when the host's Xcode moves to a new major version, rerun it.


## Native image galleries

The shared host's `file.preview` accepts ordered network-held file chunks and a
selected index under the existing File capability and user-activation boundary.
It uses the verified bulk blob cache, writes unique temporary files through the
existing cancellable file lifecycle, and removes them after native completion.
iOS presents a fullscreen multi-item Quick Look controller at the selected item.
Its file presentations are serialized: a later request waits for native dismissal,
retaining the active viewer's files and data source; cancelled queued requests are skipped.
Android presents a fullscreen native dialog: platform gesture detectors provide
pinch/pan, horizontal paging at fit scale, and native Previous/Next/Close controls.
Android decoding and file writes/cleanup stay off the UI thread; decode completion
updates only the selected item. Unreadable images keep their named position.
Android Open with retains the existing OS image-opening/share/save path; temporary
files remain held while that viewer is open and until this gallery closes.
Back/Close returns to the chat message; this does not itself save a device file. Desktop
viewers and the existing single-file save/open path are unchanged, apart from iOS
single-image Quick Look also using fullscreen presentation. Distribute a client
with wire-level-8 `file.preview` support before deploying a view that uses it.
