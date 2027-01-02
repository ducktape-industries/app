# The phone app

`crates/phone` (the shell) in the iOS launcher (`ios/`, XcodeGen). How to build it:
the head of `Makefile`.

## Sheets

A finger pulls a view's sheet from anywhere on it, and from just over it: the sheet and its
scrim contend for the gesture as a scroller does (`PanWay` in `vendor/gpui/src/scroll_gesture.rs`),
so a button in it still presses, and a list in it scrolls until it stands at its start and
then hands its pull over. Let go of, the sheet goes the way it was thrown, to the detent next
to it or down, where it asks the view to dismiss it; a cancelled gesture puts it back where
it stood (`crates/host/src/render/sheet.rs`). The shell's own sheets are pulled down the same
way and have no detents (`crates/phone/src/shell/sheet.rs`).

On Add a device and the recovery words page, the shell scrolls the focused field and its
label into view. iOS tells the app where the keyboard will stop before the page has shrunk
to fit. So the field asks to be seen again as the page changes size, not when the page just
moves. Once the keyboard is up, you can scroll back to the QR code without losing your place.

## The checks a change gets

- **Swift:** `make -C phone ios-check` type-checks the app (`App.swift` and the files beside it against `Phone.h`) and each extension, with `swiftc -typecheck` (seconds; no Rust, XcodeGen or simulator). Nothing runs it on each change or push. It doesn't link, so an `@_cdecl` or `Phone.h` name Rust lacks shows only at `ios-sim` or the TestFlight archive.

- **The iOS key store:** `make -C phone ios-store-test` runs `ios/DeviceKeyStore.swift` against a Keychain, defaults and a container its test (`ios/DeviceKeyStoreTest/main.swift`) plays, on a Mac in seconds. The TestFlight archive runs it first, so no build goes out over a store that fails it.

- **A notice's pictures:** `make -C phone ios-wake-test` builds `ios/Wake/Message.swift` for Mac Catalyst with its test (`ios/WakeTest/main.swift`). It checks what goes to iOS: the sender's face on a message, a sent picture as the file it is, and a network's logo beside a notice nobody sent. It runs on a Mac in seconds, and first in the TestFlight archive too. What iOS draws shows on a phone or simulator alone.

- **A page and what it frames:** `make -C phone ios-pages-test` plays WebKit's requests to `ios/Pages.swift` and asks how each is answered: the page a web view shows as itself, all that page asks for, the files it frames among it, with the framed policy, and a page of the web with nothing. On a Mac in seconds, and first in the TestFlight archive too. It plays what WebKit names as the main document, and doesn't run WebKit.

- **A page that asks for the camera:** `make -C phone ios-asks-test` plays WebKit, the person and the screen to `ios/PageAsks.swift`: which page a question names, whom a yes is for and when it ends, and that a press on a question whose page is gone allows nothing. On a Mac in seconds, and first in the TestFlight archive too.

- **Widget times:** `make -C phone ios-widget-test` checks the Mac and iPhone widgets’ local clock (`ios/Widgets/Moment.swift`) against fixed times in Auckland, in English and Korean, on a Mac without a simulator.

## What a screen reader and a keyboard meet

The shell's screens follow `docs/ax.md`, and its tests hold them to it: `phone_window` has every window a test leaves open
walked with Tab (`ducktape_host::ax::held`), and `run_out` looks at each screen it passes. A new screen is held as soon as a
test opens it. What the rules need is drawn by a few pieces, so a screen is made of these:

- **Words** go through `look::Spoken`: `says` for a line read by itself, `heads` for a heading, one of level 1 on each page,
  sheet, alert and scan. A string drawn as a bare child says nothing, and is right only inside a control that says it.
- **A row** is `row::Row`: its title is its name, and what stands under or beside the title its description. One whose
  press copies what it shows (a node's address, this phone's key, the version) is `Row::copies` with `Root::copy`, which
  says Copied once the clipboard has it, or why it does not.
- **A field** is `field::Field`: its label, and the hint or the refusal under it, are the field's to say, once.
- **A control** is a button by `Control::control` and `a11y::keyboard`, and takes a finger in 44 (`look::HIT`) however low it
  is drawn. A choice of one among several is `a11y::roving`: one Tab stop, the arrows inside it.
- **What stands over the page** (a sheet, the consent sheet, an alert, the scan) is held by `covers::Hold`: it takes the keys
  as it comes, Tab goes round in it, Escape is Back, and the page has the keys again when it goes. What had them and is
  drawn no longer (a row its press took away, a page the join replaced) leaves them to what stands over the page, or else
  to the page (`Root::keys_lost`), or a keyboard goes nowhere from there.
- **Words are as large as Account's Text size says**, and never smaller than 11. `Palette::text` draws them so; `Palette::line`
  is for a name in a place one line high, cut there at the default size and gone on to a second line above it. A height that
  holds words is therefore a least height (`min_h`). In a header they grow by a third at most (`in_a_bar`), and in a mark or
  a tab not at all (`in_a_mark`); from 28 up (`stacked`) what stands beside words goes under them and a row's icon gives
  them its room. `crates/phone/src/shell/tests/letters.rs` holds each screen to it at 23, 33 and 53 on a large phone and a small one.
- **What changes by itself** is said by `a11y::live`: politely, or at once where something failed.

A finger's gesture is never the only way: a sheet is pulled down or closed by its handle, a page is swiped back or left by
Back.

## Device keys

`DeviceKeyStore` (`ios/DeviceKeyStore.swift`) keeps this device's keys. They are
kept for this device only, so a key deleted or written over is gone.

**An answer that could not be read is never taken for "there is none".** Only an answer that says there is none lets
the store make a key or delete one; anything else refuses that one ask, changes nothing, and the next ask reads again.

**The only key a phone makes is an ML-DSA-65 one** (`seed`). The Ed25519 key an earlier build made is read (`publicKey`,
`sign`) and refused where none is kept, never made.

- **iOS:** the Keychain outlives the app, so a mark in the container says whose keys the Keychain holds: a file,
  `Library/Application Support/industries.ducktape.mobile.device-key.container`. No file is a new install, and what an
  earlier install left is deleted before the mark is written. A file iOS will not open, as before the first unlock
  after a restart, refuses the ask. Builds before the file kept the mark in `UserDefaults`, which answers `false` for
  both, and for good in a process started before that unlock: `true` there still counts, and `false` is settled by
  reading the preferences file itself.

**The keys that sign only for their person** are others (`ios/PersonKeys.swift`): the Secure Enclave makes them, ML-DSA-65
keys from iOS 26 on and P-256 ones before, and signs with one once Face ID, Touch ID or the phone's passcode passed. What
opens a key is set in the Enclave as it is made, so there are two kinds: one the passcode opens too, and one only a face or
a finger enrolled by then opens, for a person who turned *Approve with the passcode, too* off. What the Enclave gives to
read a key from again, which is of no use anywhere else, is one of the app's secrets, by network and account, and goes with
them. A face or a finger enrolled later ends a key of the second kind, and the phone finds that out as it next signs: the
key has ended where another one made on the spot signs after the same check and it does not. Any other failure leaves it
kept. The same file holds what the person chose (`Choice`), since the lock asks before Rust runs, and the last check they
passed, which answers for five minutes so that nobody is asked twice for one thing. A Mac's app has the same file in its
bundle's library (`packaging/widgets/project.yml`, Shelf), and `ARCHITECTURE.md`, What only its person may sign, says what
such a key is for.

## The lock

Once this phone holds a device key, Ducktape opens for the phone's owner alone (`ios/Lock.swift`). The lock closes as iOS
starts the app and each time the app leaves the front, and iOS asks for its owner as it comes back after more than five
minutes, by the way they chose: a face or a finger with the phone's passcode behind it, or the passcode straight away. It is
on unless somebody turned it off, and whom iOS found here once is asked for before that.

- **What it is.** A window of the launcher's own over all of the app, so whoever holds an unlocked phone sees nothing of
  Ducktape, presses nothing in it and types nothing into it. It stands before iOS takes the picture the app switcher
  shows. Opened from Ducktape itself, the switcher has no picture and shows the app as it stands, so the same window veils
  an app that is only inactive: it takes no keys then, asks nothing and goes as the app is active again. It stays down
  where the app itself has iOS ask for the person, to sign with the key above or to change how they are checked, since
  the screen says what they are asked about; the switcher shows that screen until the app goes behind. It is no lock on the
  device key: the app signs a reply on a notice, a press on a widget and an answered call with no screen, and those would
  wait for the owner to open the app.
- **What goes on beneath.** Everything: a link, a notice or a call that opens the app loads there and shows once it is
  unlocked, and what its view reads comes meanwhile too (`Seat::is_shown` in `crates/host`), so nobody waits for the
  lock and then again for the words. Nobody sees it yet, so no program counts as in front (`Seat::on_screen`) and a
  message that loads there stays unread. The key window is the lock's while it is closed, so whatever the launcher, gpui
  or the views' page puts in a window goes in one at the normal level (`UIWindow.ofTheApp`), and the launcher's swipes
  and pinch go on such a one alone (`isOfTheApp`).
- **When it asks.** At a return to the front and at nothing else: a pulled-down notice, Control Center, the switcher, a
  sheet of the phone's own and iOS's question itself only make the app inactive. Refused or cancelled, it asks again at a
  press: one button opens with the passcode, the other looks at the face or the finger again.
- **Who is never locked out.** A new face, or one Ducktape may not ask for, falls back to the passcode, which is iOS's
  doing. A phone with no passcode has nobody to tell apart: it opens, and the page below says so.

All of it is chosen on one page of the app's own, which a row in Settings leads to and which opens once by itself
(`crates/phone/src/shell/check.rs`, `lock.rs`): what it says is the same on every device (`session::checks` in
`crates/host`). Of the lock Rust is told only whether it covers the app.

iOS tells no app of its own Require Face ID, so whoever turns both on is asked twice.

Verify it on a simulator with Face ID enrolled (Features › Face ID), whose Matching Face and Non-matching Face answer
iOS's question. A simulator has no passcode to ask for and no Enclave that checks anybody, so what comes of the passcode is
seen on a phone alone. Walk it with a page, a sheet and the keyboard open, since those stand over gpui's own view.

## The launcher's own words

What the launcher says itself, with no Rust screen up (a ring's notice and its buttons, a page's bar, a saved picture's
answer), is in the language the app speaks, out of the phone crate's pack like every word of the app's
(`crates/phone/src/os/launcher.rs`): Rust hands the sentences over as the app starts and at each choice, and `Spoken`
(`ios/App.swift`) says each by its name. A push is worded in it with the app closed, the `Wake` extension's included: the
registrar keeps it where the push handlers read (`wake::speaks`). The `Broadcast` and `Widgets` extensions follow the
phone's own language, and so do the system's permission prompts, whose sentences are
`ios/Localized/<language>.lproj/InfoPlist.strings`.

## What shows outside the app

Two iOS extensions show what networks say with the app closed, and read it by themselves through one Rust library
(`crates/wake-extension` over `crates/wake`), the rows the push registrar keeps in their shared keychain group, and the
reader key in them, which reads as the account and signs nothing for it:

- **A notice** (`ios/Wake`): the push's sealed letter names it by number and says what it does (push's `Says`): its
  words, a long message cut to what a push holds, and who said them. So a notice shows its words however its network
  or the phone's own connection is just then. The extension asks the notice's own network for them only where the
  letter has none, or has them in short since what was said sealed was too large for it, which push's README tells
  when; where that network doesn't answer in time, the short words stand. A notice left with no words names its
  network and says why it has none (`crates/wake`'s `Wordless`): the network hasn't given them yet, didn't answer, or
  answered without them, or this app is too old for what came. One that nothing kept here opens, or that came while
  the phone's keys could not be read, says which of the two, with no network to name. One iOS shows as it came, since
  the extension did not run or was ended, says that (`NOTIFICATION` in `ios/Words`), so what a person tells of it says
  which of these it was. One somebody said is drawn as iOS draws a message: the sender's face, their name, the network
  and the room, the picture sent. iOS ends an extension that takes more than 24 MB, and with it go words it had
  already, so the picture is handed over as the file it is and never read here; one iOS doesn't take, such as a webp,
  is left out. The network is named only on a phone that knows
  several, by the name the app gives it, which the registrar keeps beside the rows. The network and the room go to iOS
  as the name of the message's group, the one line it draws there, and iOS draws a group with the group's own picture
  and never its sender's, so the face is handed as both. A notice nobody sent keeps the app's icon, title and
  words. It gets the network's logo on the right as a picture (`UNNotificationAttachment`), not a sender: turning it
  into a message could take it out of the scheduled summary. This includes what the phone says for a network whose
  words it couldn't read. A mail's writer is a sender even without an account, and a call is never a network's notice.
  The extension can't read the app's files or draw an SVG, so the registrar hands over the logo the app shows, as a
  small PNG in the same shared Keychain as the network's name (`Registrar::wear`). Each notice reads only its
  network's item (`push-logo/` and the chain), even for networks of the same name. The app lists the chains before
  writing their pictures, and clears a picture before dropping its chain from that list, so it can finish after a
  restart. While the app reads a logo the previous one stands. Without a logo the words stand alone.
  A message's words stand first. A face this phone has not kept and a sent picture are read side by side over one
  connection (`wake::message`), without decoding the full picture in the extension's 24 MB. iOS shows the notice
  once, when all of it came or its some thirty seconds ran out, so whatever the extension waits for holds it back.
  What was said sealed reaches the network as bytes, so the extension opens it itself, with what the view that reads
  there lent this phone once it had (`contract::Lending`, kept by `crates/wake`'s `lent.rs`). Of a conversation that
  is a reader of its group, which opens what is said until the conversation's keys next change and signs nothing. Of
  whatever a program keeps by `encryption`, a mail address among it, it is the newest key of each thing its person
  opens: the program at that role lends them all at once and takes back that of a thing they open no more, and the
  notice names the program whose lent keys open it. Of a mail address that has not moved there it is the address's
  own key, which the Email its network runs lends. A mail's notice then names its writer over the subject and the
  first words. Where nothing lent opens it, the notice stands in the network's words. Each is kept for the account it
  was lent to, which may be before that account enrolled, until the registrar finds the device is another account
  there or the network gone from its list. Readers stand in the same Keychain group, which a phone opens from its
  first unlock after a restart on. One that takes an answer has a reply field: the app sends what is typed
  (`push::answer`, signed with the device's key, so the phone has to be unlocked), with no view of the network open.
  iOS starts the app for it with no window, so the phone's services are installed as the process starts (`os::opened`)
  and not with the shell. What the answer is sent as is
  the network's to say (`NoticeSaid::answer`), so this app names no program. A reply that was not sent is shown as
  such, with its words. A press opens the notice's link, and with none its program (`os::os_notice`). One whose words
  could not be read as it came has none with it, so its network is asked for it at the press, and a toast says why
  where it gives none.
  One notice rings once, though its push and the app's own banner of it both come as a person leaves the app or comes
  back to it. In front the app's banner tells it and the push is left out (`Ring`'s `willPresent`); behind, the push
  does. In between the first to come rings, and each keeps what it told where the other looks (`crates/wake`'s
  `once.rs`): the app raises no banner for a push that came, also one the person has swiped away since, and a push that
  comes after the banner takes its place in the list without a sound. The app is never silent for a push it only
  expects, so a network that sends none, or a relay that is down, costs no notice.
  Whichever tells it, a notice looks the same. What is drawn has one reader, `crates/wake` (`message` for a push,
  `told_here` for the app's banner, `told_again` for a push the app reads again), which asks the notice's own network, and
  one drawer, `ios/Wake/Message.swift`, which the app and the extension both compile. So the app's banner waits for the
  sender's face and the picture they sent as a push does, for as long as its network takes. Each is read by itself
  (`Banners::read_first`), so it holds up no other notice and no call, and it goes up no more where its notice was read,
  taken back or stale by then. Where the network gives nothing the banner goes up in the words the notifier filed. A
  call rings at once, in its own words. Each side keeps the faces and pictures it read in its own caches
  (`Pictured.folder`), not the network logos.
- **The widgets** (`ios/Widgets`, iOS 17), on the home screen and the lock screen. What they show is made elsewhere: the
  panels the programs of a network make (`RegisterPanels` of its notifications role), read as one answer (`wake::glance`),
  so a program adds one with no build of this app, and this app names none.
  - Four are of a use: what waits for you, what is unread, who is at work, and what is left of what runs out. What
    several programs and networks have for one use stands as one list, the network named beside each row where there are
    several (`wake`'s `panels.rs`). What is left is of a thing of its own on each network, so that one is picked.
  - "At a glance" shows one panel, whichever program made it. Its person picks it in the widget's own settings; a pick
    whose panel is not there shows nothing, never another panel in its place.
  - They are drawn in the highlight the person chose in the app's Settings. The push registrar keeps it where they read
    (`wake::draws_in`), and it comes with each answer (`Glance::highlight`, `Followed::highlight`); where none was kept
    they are in the highlight an app comes with.
  - "One thing" keeps to one task or whatever else a program says the progress of, picked from the rows of any panel, and
    asks that program how far along it is and how it looks (`wake::followed`) after the row has left its panel too.
  - A panel is drawn here in rows, or as its program drew it for that size (`Panel::drawn`): `Drawn.swift` draws each piece
    `wake`'s `pieces.rs` spells. A list made of several panels is always rows.
  - What is unread is known on the device alone, since what a person read is sealed for their own devices. The app keeps
    the newest unread notice of each conversation by its number (`push`'s `Registrar::stand`), and that one is over as a
    background push says so (`wake::over`), for iOS hands those to the app and never to an extension. The `Wake`
    extension keeps what came since, and the widget reads the words themselves from the network (`wake`'s `talks.rs`).
    Words that were said sealed are kept in the keychain alone.
  - A row may carry an answer one press gives, and the button says it whole. iOS runs the press in the app's process with
    no window, once the phone is unlocked (`PressIntent.swift`), since a widget holds no key that signs: `push::press` sends
    the op to the program that made the panel and to no other. One that was not sent is said in a notice.
  - What a widget says is `.privacySensitive()`, in rows, in a program's drawing and on a button, so the person's own iOS
    setting hides it on a locked phone.
  - Every widget is read again when a push comes, when the app goes behind, and every hour; where the network does not
    answer, what it said last stands with a mark. The registrar keeps the reader key on every network the phone has an
    account on, pushes or not (`Device::reads_unwoken`), for this.
  - A Mac draws the same widgets on its desktop and in Notification Center from these files (`HomeWidgets.swift` lists
    them for both; `packaging/widgets` builds them, and `src/widgets.rs` is the app's side). It has no lock screen's sizes,
    and no press that is sent with no window open: a row there has no button, and a press on it opens what it asks.
- **A card on the lock screen** and in the Dynamic Island (iOS 16.2; `ios/Cards.swift` puts it up,
  `ios/Widgets/ProgressCard.swift` draws it): how far along one thing is, put up by a person's press in a view
  (`host.card`), never by a network. ActivityKit's own list is what is up, and all this app needs of a card again is in
  its attributes (`wake::Card`), so nothing else here keeps which there are. The network that has the thing moves it by
  pushes sealed to a key the card alone carries: Apple and the relay read the stage's number and no words, and a phone
  that opens none still shows the stages the card was put up with. How it looks is its program's, which comes with each
  move (the store crate's `drawn`, frames `Card`, `Sign` and `Tail`), or the usual look of a thing that moves
  (`store::progress::look`), so no build of this app changes it. The extension draws that from what the card carries
  alone, for iOS opens no keychain while it draws one, so a card stays in the highlight the app drew in as it was put
  up. `push::cards` keeps the network's rows to the OS's list each time
  the registrar looks: a card the person took off is taken off there, and one a push missed is redrawn or ended.

The first two's pictures are files in each extension's own caches (`ios/Pictured.swift`), named by the blobs they are,
which iOS empties when it needs the room.

## The icons a person can wear

Settings › Appearance offers the icons in `crates/phone/src/shell/app_icon.rs`, and a press has iOS wear one on the home
screen. iOS lets an app wear only icons that came in its bundle, keeps by itself which one is worn, and says so to the
person in an alert of its own at each change, so the app asks it (`os::app_icon`) and keeps nothing. Where the system lets
no app change its icon, `os::app_icon` is none and Settings shows no such row.

An icon is a drawing in `assets/app-icons`, one square filled to its edges, whose corners iOS rounds. To add one: put
`<Name>.svg` there and run `ops/icons.sh`, which writes its icon set (`ios/Assets.xcassets`) and the picture Settings shows of
it; name it in `ios/project.yml`'s `ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES`; and give it its row, with its names in
English and Korean, in `app_icon.rs`. A test holds the three to each other. One that has once gone out stays, for someone may
be wearing it.

## HTTPS links

The phone accepts `https://ducktape.industries/link/<chain>/<program>/<tail>`.
The part after `/link/` is the canonical `duck://` authority and path, with its
original percent encoding. It names the same network, program and target as the
custom-scheme link. The phone validates that grammar, then uses its existing
login, network selection and view routing. Unrelated web pages stay web pages.
Malformed link targets are rejected rather than sent back to the browser.

## Invites

The iPhone opens with Join with invite and Start a workspace, after any recent workspaces. The first
opens Scan a QR code and the invite field. The second explains how to start on a computer, copies the
publisher’s download link on request and offers to scan the computer’s code to add this phone. The
keyboard stays down until a field is tapped. A workspace name, link or address goes below the choices;
only a web address offers Verify everything. On the desk, Add a workspace still opens its field directly.

An invite is `duck://#…`, access info written and read by core's `node_seal::reach::Pass`: what the
computer's QR code holds and what a person copies. It opens here by the app's own scheme, from a press on it or
from the phone's Camera, and by the app's Scan a QR code (`crates/phone/src/shell/scan.rs`,
over `crates/av`'s `Scanner`). An invite an earlier app made, access info after the `#` of the HTTPS page above,
opens the same way. Whichever way it came, the node it names is reached at once, over
Add a workspace where the phone is on a network already, which stays until the switch
is done. The link of the network in hand leaves no such form, also where the app has just started and that network
has yet to answer, or is away: its own screen says how far it has come. The scan takes what leads to a network (`backend::leads_to_a_network`): an invite, a network's link, or the
web address of a network that has no link, with nothing after it. Any other code is said to be none. That is what a
device that is in shows on Add a device and the network's own page (README, "A network opened by its link").
The link alone gets a new phone to the network, not into an account.
A browser reads no access info (host feature `reach`), so it offers no scan.
On a network that answers its own accounts alone an account is made by invite alone: joined there with no
invite, the phone says so where it would ask for a name, and Open an invite leads back to where one is scanned
or pasted (`crates/phone/src/shell/join.rs`).

## The HTTPS links on iOS

`Ducktape.entitlements` declares `applinks:ducktape.industries`. The scene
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

`ducktape::perf` `blob_download` records count the answer's own bytes each single-blob, batched
whole-blob or range stream read, including framing and partial/cancelled responses, after the content
coding they travelled in is undone: a node that compresses put fewer on the line. Sum `bytes_received`
for what a cold join reads; disk-cache hits produce no download record. Whole-blob streams can
also carry images: these are not uniquely component-identified counts. Other RPC
bodies, HTTP headers and TLS overhead are outside this decoder metric.

`join_start` and `home_drawn` use `since_start_ms` from the same monotonic startup clock, independently of
the debug counters. For one cold connection attempt, subtract its `join_start` value from the first
`home_drawn` value. `first=true` is the first painted network Home in that shell, not the offline browser
Home. `ready=false` means its programs were still on their way, with the network's logo, the app's mark or the
download of its main view (the sidebar) in their place; the
first subsequent ready paint records `first=false ready=true`. Where the network has a main view, that view's tab
takes Home's place as soon as it was read, and that second record doesn't come. If the first paint is already ready, one
record has both flags true. This makes first paint and loading completion distinguishable without an AX
poll or a render-function timestamp. The marker runs in GPUI paint after Home's children; it does not
measure the compositor's scanout.

The phone writes the desktop's log format (`ducktape_host::backend::app_log`: tracing's lines at `info` plus what
`RUST_LOG` adds, a panic's backtrace as `app_panic`) to `app.log` in the app container's caches (`<Caches>/ducktape/`). Each launch begins it afresh and keeps the one before as `app.previous.log`, and a launch whose log
would pass 64 MiB turns it over the same way, so the two files hold at most 128 MiB.
It goes to stderr too (Xcode's console). Account › This phone › **Share the app's log**
copies what the app took of the phone (below) and then both, the older first, to `ducktape-<phone>-<day>-<hhmm>Z.log` and hands the copy to the OS (the share
sheet). Until the OS answers, the row says the log is being made ready and takes no
second press. The shell removes the copy once the person is through.

## What the app takes of the phone

`spent.log`, beside the app's log and over launches, is what a hot phone is read by: Debug mode is not needed, nothing is
sent anywhere, and it leaves the phone only at the top of the shared log. `crates/phone/src/shell/spent.rs` writes a line
of JSON each time one of these changes, about the time since the line before: the program or tab on show, whether the app
is in front, the heat iOS reports, the battery and its cable, and power saving. No clock writes one: a phone left alone
on one screen writes one as its battery moves, and the time the app was ended in goes unwritten.

Each launch begins with a line of its own: `began` (Unix seconds), the `build`'s commit, and how the phone `stands`,
with `in_front` false until iOS says that the app came to the front, for a push may launch it behind. It says how the run
before it ended. A person who closes the app puts it behind first, so the line above says `stands` with `in_front` false.
Where that says true, the app ended on screen: it crashed, iOS ended it or the phone went off, and the line above has the
heat, the processor's time and the memory until then. iOS ends an app that is behind whenever it likes, and a launch with
nothing after it ended before it ever came to the front.

- `until` (Unix seconds) and `awake_ms`: when that time ended, and how much of it the phone was awake.
- `screen`, `in_front`, `heat`, `battery`, `charging`, `saves_power`: how the phone stood all through it, and the same
  six under `stands`, how it stands from there.
- `memory`: what iOS counts against the app's limit, in bytes, as that time ended.
- `processor_ms`, `main_thread_ms`: the processor's time the app's process took, and its main thread's share, where
  screens are drawn. Views run in WebKit's own process on iOS and are in neither.
- `frames_drawn`, `frames_shown`: how often the window, or a part of it alone, was laid out and painted anew, and how
  often what changed was handed to the display. Neither says how much of the window it was: a mark that loops counts in
  both, and draws and shows its own place alone.
- `views`, by program: `ticks`, `ticking_ms` (from a tick's call to its landing, its wait to run included), `fuel`, and
  `renders`, how often the host built that program's drawing again.
- `draws`, only while Debug mode is on: what each draw was for and its time since the counters were last cleared, not
  since the line before (`docs/perf/draws.md`).

## The artifact sheet

On iOS an artifact piece is a card, in a message as in the view of the program that keeps the page, and its press opens
the page full screen in WebKit, since a hand needs the whole screen for one: `ios/Artifact.swift`, its Rust side `crates/phone/src/os/ios/artifact.rs`, the host's `contract::Artifacts`.
- Every `duck://` request is the host's read (`runtime::artifact`), answered with `crates/artifact-fence`'s policy and
  `no-store` (`ios/Pages.swift`); `duck` is the only scheme registered, and the data store is the sheet's own and not kept.
- When a page wants the camera or the microphone, the app asks the person (`ios/PageAsks.swift`), here and in a web piece
  alike. WebKit's own question names a site by its domain and everything else by the app, which is nobody who asks. The
  app's names the page, in the words of the card a computer asks with (`consent::for_document_in_no_view`), by the address it was loaded
  from, since a page can give itself another (`history.pushState`). It is iOS's alert, since the page may stand over all
  the app draws. A page nobody has in front of them is refused, and a question goes with its page.
- A yes is the page's alone. WebKit keeps one for the page's origin, and all files of a network have one origin, so the
  app has WebKit forget every yes of the web view as a page of a network comes (`didCommit`), before it can ask. It keeps
  none itself.
- For the same reason a file the page frames would use what that page was given: whatever a page asks for gets
  `framed_policy`, whose sandbox gives a framed file an origin of its own. It can ask only where the page lets it (`allow`
  on the frame), and is then asked for as that page. WebKit names the page it shows as each request's main document, and
  the page itself is the request whose address that is.
- The fence's content rule list, compiled once a launch, is on the web view before its first load; a list that does
  not compile shows why and loads nothing.
- The main frame stays on an address the host serves. A link the person taps (a trusted click, heard in an isolated
  world the page can't reach) opens in place when the host serves it, else closes the sheet and opens in the app. A
  script's popup or departure is refused.
- A script at document start, in every frame, deletes WebRTC's constructors.
- Back or Escape closes it; a change to the followed file reloads it.

## Web pieces

A view's web piece (`Node::Web`, the Browser view's tabs) draws in the phone's own web view: a WKWebView
(`ios/InlinePages.swift`, Rust `crates/phone/src/os/ios/pages.rs`), one per page, laid over the app at the box its piece last painted and hidden
when the piece is not painted (another tab, a pane away). `crates/web`'s feature `native` owns the page and the rule
(`ducktape_web::loads`): https, or http on this device; anything else the page asks for goes to the app as a link, so
a `duck://` address opens in the artifact sheet. A piece's own `duck://` page opens in place:
each request is the host's read, as in the sheet, behind the same fence (its
content rules, policies, no WebRTC, no stored data), and what it wishes to use is asked as there. A page of the web is
WebKit's to ask for, by its site's name. A link in it to the web opens in the same web view, so
`ios/Pages.swift` reads only what a page of a network asks for: a request whose main document isn't a `duck://` page is
refused unread, or any site such a page leads to could read the network's files. A popup a person's tap asks for goes to the view when it takes new
windows (the Browser opens a tab), else loads in place.
A page its view wrote itself (`data:text/html`, `ducktape_web::owned`) opens as the page's own address and as no
navigation the page makes. On iOS a page's WebSockets to an address its view serves (`Web::serves`) are its view's: a
document-start script stands each one in, its traffic crosses a script message handler and `evaluateJavaScript`, and
a new document or a changed served list closes them.

## How a build reaches TestFlight

The phone has a release of its own: a `phone` dispatch at a `main` commit runs `.forge/workflows/release-phone.toml`, and
nothing else uploads a build, a `stable` dispatch included.

**At most one goes up a day, and none when nothing that landed changes the app on a phone** (eddy, engineering 22297).
Apple mails every tester about every build, and while each desktop release sent a phone build along, 18 went up in 28
hours (task 2794). The day is New Zealand's, where eddy reads that mail. Only a security fix or an app that can't be used
goes up beside the day's build. Whoever sends the build keeps this: no code counts the days.

Apple documents no way for an upload to keep that mail from the team's own testers. Each tester can turn it off for
themselves: in the TestFlight app, the app's page, Notifications.

This lists what landed since the newest build in anything the phone's libraries are built from, once `git fetch --tags`
has run:

```sh
cargo tree --locked -p ducktape-phone -p ducktape-wake-extension --target aarch64-apple-ios -e normal,build --prefix none |
  sed -n "s|.*($PWD/\([^)]*\)).*|\1|p" | sort -u |
  xargs git log "$(git tag --list 'testflight/*' --sort=-version:refname | head -1)..origin/main" -- \
    phone assets pack publisher.env Cargo.lock
```

Most days it lists something, since `crates/host` is the desktop's and the pages' too. So read each one: it is a reason to
send when a person on a phone would notice it, or when a view waits for it (a view that asks the app something new is Set
only once the newest TestFlight build answers it too, tools `docs/deploy-check.md`). What a view or a program changes
reaches the phone without a build.

The dispatch runs three jobs:

1. **archive** (a halo compute run on the Mac release slot, `mac-release`): `ops/testflight-archive.sh` takes the commit's committer time
   (`git show -s --format=%ct`) as the build number, as the desktop release's sequence. One commit is always one
   number, a later `main` commit a higher one, all far above the Expo builds' 2 and 3. It runs `tools/dep-gate.sh`
   and the Swift tests (`make -C phone ios-store-test ios-wake-test ios-pages-test ios-asks-test`),
   sources `ops/neutral-paths.sh` (the build machine's paths compile as neutral ones, and the archived binary is
   checked to hold none of them), then `make -C phone ios-archive BUILD=<build>`, which builds the phone's library for `aarch64-apple-ios` (its AX door
   opens only while Debug mode is on) and archives the app unsigned. An unsigned archive has no team, and the export
   fills the team's prefix into the entitlements alone, so `ios-archive` passes the prefix itself (`APPLE_TEAM` of `publisher.env`) and
   fails unless the app and its Wake and Widgets extensions name their shared keychain group (`WakeAccessGroup`) under
   it: iOS refuses an app any other group, and the phone then enrolls for no notices. The app must link WebKit, and `ios/privacy-scan.sh` fails the run if the binary
   reaches a required-reason API that `ios/PrivacyInfo.xcprivacy` does not declare. The only job that runs the
   commit's code; it holds no key. The Mac release slot takes one build at a time, the oldest
   queued first, so an archive sent just before a `stable` goes ahead of that release's long Mac build, and one sent after
   it waits for it.
2. **testflight** (the signer, account 63, `sign:dev.ducktape.app`, after `archive`): its `testflight` tool (`ops/signer/README.md`) runs
   nothing of the built commit. It takes the archive the `archive` job kept, as the signer hands it over. `xcodebuild -exportArchive` signs the archive with a cloud-managed distribution
   certificate through the App Store Connect API key (`-allowProvisioningUpdates`) and uploads it, and the signer tags
   the commit `testflight/<build>` on forge. App Store Connect processes the build (minutes) and offers it to the
   internal testers. TestFlight refuses a build number it already has, so a second run of one commit fails there.
3. **outside-testers** (the signer, after `testflight`): gives that build to the outside testers and sends it to Apple's
   beta review (External testers, below). It uploads nothing.

### External testers

`ios/testflight/external.json` is what outside testers read: the beta app description, feedback email, marketing and
privacy policy urls, what to test, and the external group's name with its public link cap (`public_link_limit`, `null`
for invitations only).

Every upload goes to outside testers: the job after it runs
`ops/app-store-connect.swift beta <bundle id> <build> <external.json>` with the notary key. It writes
the file to App Store Connect, finds or makes the group with its public link, and reads the build once a minute until
Apple has processed it (Apple sends a signer no event; a minute spends 60 of the key's 3600 hourly requests). Then it adds
the build to the group and sends it to beta review when its external state is `READY_FOR_BETA_SUBMISSION`. It fails on a build
that failed processing, and on an external state other than waiting, in or past review.

Apple's approval alone lets nobody install a build. It is held until testers are told of it, which Apple does by itself
only for a build with `autoNotifyEnabled`. So `beta` turns that on for each build that is not approved yet, and one
approved without it `beta` releases by telling the testers itself (`buildBetaNotifications`; `outcome` `released`). Either
way Apple mails everyone in the group about that build: there is no release without that mail.

Apple reviews one build of a version at a time, and ours is always `0.1.0`. While it reviews another, `beta` gives a
build that has yet to be sent there to nobody outside, and the job passes with `outcome` `waits` in its `outside.json`, `in_review` naming the other
build. Outside testers get it from a rerun of that job (forge-ci `rerun`) once Apple has answered, or they get the next upload in its
place. Nothing asks again by itself, and nothing takes a build out of its review.

A change to the file reaches App Store Connect with the next uploaded build, once the signer's pinned checkout holds it.
What Apple's reviewer alone reads is typed once into App Store Connect (TestFlight, Test Information) by the person the
review may call: that person's name, phone and email, without which Apple takes no build for review, and the review notes,
which hold the address of the network kept for the reviewer, with sign-in marked as not required, since the app has no
account to hand out. No command writes, reads or holds any of it, since everyone
reads this repository and whoever has that address can join.

Version `0.1.0` (`ios/Info.plist`), bundle id `industries.ducktape.mobile`, team `APPLE_TEAM` in `publisher.env`: the Expo app's App Store
Connect record, so this build replaces it for testers.

### The key

The signer's keychain holds the team's App Store Connect API key, the one the desktop DMG's notarization uses
(`notary-key`, `notary-key-id` and `notary-issuer`, `ops/signer/README.md`). Cloud-managed signing and the upload need the key's role to be **Admin** (or App Manager with access to cloud-managed
distribution certificates); notarization alone works with less.

### Running it by hand

- Forge `{"dispatch": {"repo": "app", "at": {"oid": "<commit>"}, "event_type": "phone", "payload": ""}}` at a commit of
  `main`: `testflight` uploads once `archive` passes, and `outside-testers` follows it. A failed job is that job's rerun. A second dispatch of the same
  commit uploads nothing new: a run going or passed there answers it, and one that archives again fails on the build
  number TestFlight already has.
- On a Mac with Xcode, XcodeGen and the Rust targets: `make -C phone ios-archive BUILD=1` gives
  `phone/ios/build/Ducktape.xcarchive`; Xcode's Organizer (or `xcodebuild -exportArchive`) signs and uploads it.

App Store Connect takes builds only from a current Xcode: the machine behind the Mac release slot keeps Xcode at a current major version. The archive fetches XcodeGen itself (`ops/xcodegen-macos.sh`, pinned by sha256).

## Swipe back

Two recognizers of UIKit's follow a finger (`App.swift` `Swipe`): the left edge's always begins, and one from anywhere
asks Rust first (`swipe::begins`). The OS asks inside its touch
handling, where the app cannot be reached, so the answer is read off a copy (`swipe::publish`), and a screen that is
still draws no other: what a copy says wrong, it says until something else draws. So

- the copy is taken in one place, `Root::framed`, once a draw is over and what it no longer drew is gone, never in it;
- whatever holds a swipe is read from what owns it then, and never from a note something must remember to take back: a
  box that takes the drag itself counts while the last draw placed it (`render/sideways.rs`), and a sheet or a menu
  while the view's tree holds it (`Index::is_covered`);
- a change to any of it draws: a finger lifts by `Root::finger_lifts` alone, however its swipe ended, and a page that
  comes on top is drawn even where nothing in it changed (`ViewTree::page_yet_to_move`), since its slide starts and
  ends with its own draws;
- how long the finger rested is between two times of its touches (`RestedPan`), so a phone running behind hears a
  swipe late but as a swipe.

UIKit asks the view under the finger too before any of these begins, or the pinch below, since they take the finger
from it (`gestureRecognizerShouldBegin:`), and its no stops them. gpui's view gives no answer (`vendor/gpui-ios`
README, No view answers whether a gesture begins).

Over a web page a view shows (a canvas, a tab of the Browser) the swipe begins at the edge alone, as in a browser. The OS
lays the page over gpui's view, and a page that pans under a finger neither stops a recognizer of the window nor says
that it pans. So the box of every page takes both ways (`ViewTree::mark_page`), of one that is only read too.

`crates/phone/src/shell/tests/back_swipe.rs` ends each thing that holds a swipe every way it can end; what can hold
one next goes there too. A web page is held to it in the host instead (`render/web.rs`): a seat's page starts
the browser engine in the test program, which it can take down with it.

## What goes on when the person leaves its screen

A call goes on when its screen is left, and so does whatever else has the person's camera, microphone or screen. No
screen of the phone may hide that. The shell asks every seat it does not show what goes on in it (`Seat::goes_on`: a
live room, a voice call, a device that is on, in the view or in a view it frames), and a strip under the status bar has
a row for each: what the view calls its window, what of the person's is on now, and the way back, which the whole row is
(`crates/phone/src/shell/going_on.rs`). It names no program and a view does nothing for it. What is shown is what the
frame draws (`InSight`): the view that stays over every screen has a row while it is not drawn, and the way back
there is that what has its place goes: the keyboard, or the sheet or the page that covers it. A form of the account's
stands in place of every page, so the strip over it tells of each seat and leads to none: the way out is the form's own.
A tab's view is gone back to as it was left, not from its top as the bar opens it. The page begins under the strip, as
under what failed, which stands below it (`strip.rs`). A device is on while it says it is live (`Piece::is_on`), so one
refused, muted or taken by another app is not said to be on, and the seat tells the shell when any of it changes
(`Intent::GoesOn`). While something goes on in a seat, neither the stack nor a want of memory lets that seat go
(`Stack::told_what_goes_on`).

## A view's own whole screen

A view that draws a photo whole itself marks the modal (`Interactivity.full_bleed`, view-wire's
README). The shell tells a program's seat how far the screen goes on past it (`Placed::screen_past`: the
status bar, the strips under it, the title row, the home bar, the keyboard), the host draws that modal
over all of it and pads it by the same. The main view is told nothing of it, and what it opens over
itself, a modal or a sheet, stays between the header and the tabs. The view itself stands there too, or
goes on up under the header when its title row rises into it (`TitleRow.rises`, view-wire's README): the
name of the network and that title are then in one bar, each drawn by its own side
(`networks::header`, the host's `render/stays.rs`). `Root::tell_the_bars` is the one place that sets the clock's colour:
the modal's while one is up, else the theme's.

The header says which network this is and who reads it, and opens the networks, however far the view is scrolled. While
the network does not answer and the phone knows why, that stands in the reader's place (`networks::under_the_name`). At
its top the network's name stands over the reader's. Once a title is up there, the two stand small under it on one
line with the same down mark; where they do not fit, the network's name is cut first, since its mark stands beside it.
The header takes every press from the network's mark to where the row's own controls start, the title's too
(`Risen::room_as_last_drawn`, which the host measures as it draws the row), and a view hears none of them. What the
row keeps before its title, a way back, stays the view's. A screen reader has one button for all of it, the mark's,
which says both names.

The current network's row in that drawer opens its own page, with the same title and destination as its row
in Settings (`Placed::network_page`). Until all the choices are in, or where there is no single such row,
it opens Workspaces in Settings, where the phone lists every choice. A press on another network switches to it.
While switching, every row chooses a network, even the one in hand: a person can still choose to stay there.

A node that refused the app is not asked again until a person asks (`Heading::refused`). Every place that person may be
standing says so with Try again: Home, the network's page, and a strip under the main view.

gpui hears one finger, so the launcher reads two with the platform's own recognizer (`App.swift`
`Pinch`, `MainActivity.pinched`), only where the last draw showed a node that hears a pinch
(`swipe::pinches`), and `Signal::Pinch` goes to the window as gpui's own `PinchEvent`. The touches a
pinch takes are cancelled for what is under it, as a swipe's are.

On iOS `host.share_text` hands a view's plain text to the share sheet. Each handoff takes a fresh
press or key in the open view. The presenter receives the whole string, including any zero bytes,
never a file or URL. Only the app's own link goes to that sheet as a URL so AirDrop can open it.
The system takes the person's choice; neither the app nor the view asks what they did with it.

`file.save` on iOS opens the share sheet for a picture as for any file. Save Image there needs
`NSPhotoLibraryAddUsageDescription`; without it the system ends the app.

## Videos in the window

`Movies` opens the same video piece as the desktop, not a file preview. It follows the app's
`Backgrounded` state from the moment it opens. Leaving the app stops playback, as does an audio
interruption or unplugging headphones. Returning to the app does not resume it. A move from a
message to the whole window and back keeps the same player on builds that carry moving videos;
an older host opens the file again at its new place. The share sheet remains `file.save`, and a
view can still offer `file.preview` for a format the player refused.

## Native image galleries

The shared host's `file.preview` accepts ordered network-held file chunks and a
selected index under the existing File capability and user-activation boundary.
It uses the verified bulk blob cache, writes unique temporary files through the
existing cancellable file lifecycle, and removes them after native completion.
iOS presents a fullscreen multi-item Quick Look controller at the selected item.
Its file presentations are serialized: a later request waits for native dismissal,
retaining the active viewer's files and data source; cancelled queued requests are skipped.
Back/Close returns to the chat message; this does not itself save a device file. Distribute a client
with wire-level-8 `file.preview` support before deploying a view that uses it.
