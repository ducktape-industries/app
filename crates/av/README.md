# ducktape-av

This crate owns capture and playback devices. The host maps wire camera and microphone pieces to Camera and Meter; it does not open OS streams itself. The Cargo.toml header describes supported backends and build features.

## Sharing a screen

`Screen::here` chooses the source once, before opening. A browser, the Wayland portal, ReplayKit on iPhone and the Mac's sharing picker ask for the stream themselves. Cancelling or failing never falls through to another source. The first Mac choice has no stream id, so the shared picker takes only one new question at a time, even if the piece has gone by the time it answers. A later choice names its own stream. On the phone only one share can leave its token for the broadcast extension at a time.

X11 and Macs without a picker read a whole display. There the host asks once per opening, including whether it will take the computer's sound. A yes belongs to the waiting feed alone. Dropping the piece withdraws its ask even if a call still holds the camera. A no ends sharing as dismissing a picker does, not as an OS permission failure.

## One owner a device

`Owner` (`src/owner.rs`) opens a device once while anything leases it, and tells each lease where the device is and how it ended. There is one for the cameras, one for the microphones (`src/backend.rs`) and one for the speakers (`src/speaker.rs`), which plays the sum of what its leases give it: a recording played back, a monitor, a chime, a sound and a placed sound all go through it. Nothing else opens a device, and what the window draws opens none: the host leases one for a piece its tree places, never for a copy of the tree (`crates/host/src/render/placed.rs`).

A stream that ends is told to every lease as `Status::Gone` with why. A device that comes or goes is an event of the system's (`src/changes.rs`): Core Audio's and AVFoundation's on Apple, PulseAudio's or `/dev/snd` and `/dev/video*` on Linux, and `devicechange` in a browser. Nothing asks again on a clock. The clocks that stay are the camera's: no system says that a camera stopped delivering, so one silent for 1.5 s after its pictures came is opened again at once, and one that showed none in 5 s has failed (`CAMERA_FRAME_SILENCE_TIMEOUT`, `CAMERA_FIRST_FRAME_TIMEOUT`). A pause is not a loss: only a camera that does not open again is told gone, and no other camera is taken for it. One the system says it ended is gone at once.

What iOS calls an interruption is no end: it stops the camera while the app is in the background, another app has it or the phone is hot, and starts it again itself. The stream is kept through it, however long, and its leases are told `Status::Paused` with why until iOS says the camera is given back; a picture that was on its way as it stopped ends no pause. A lease taken meanwhile is a person's Try again: the owner opens the camera anew for it (`Owner::asked_again`). A phone's scan waits a pause out. A view is told `Gone`, as of any camera that stopped, because it lets go of the piece then and stops publishing it, so others in a call see no frozen picture; its Try again leases the camera anew. iOS also says another app shares the screen when none does, a fault of its own that Apple's engineers confirm (https://developer.apple.com/forums/thread/791671), so a session is set to go on beside other apps wherever iOS lets it (`ios::beside_other_apps`), which it does since iOS 18 for an app with `voip` in its background modes. A browser ends the camera instead, and it is opened again on Try again.

## Codes read off a camera

`Scanner` (`src/scan.rs`, feature `scan`) opens the camera that looks away from the person and says what the QR codes in its pictures hold. It reads one picture at a time on a background thread, always the newest, so a slow phone reads fewer pictures and never falls behind. It is one reader for every system, over the same `Camera` a view's piece draws, so no system's own scanner is used. What a code's text means is the shell's: the phone takes only what leads to a network (`crates/phone/src/shell/scan.rs`). A code on a laptop is smaller than a phone's lens focuses close enough to, so a camera leased for a scan asks to be drawn nearer (`CameraFeed::near`), which iOS does with its zoom; a call that shares the camera is drawn nearer with it for as long.

## Call voice I/O

Every call shares one voice I/O (`voice::hold`), so echo cancellation hears all that plays. It lives while anything holds it, begins on the system's own devices, and has one choice of microphone and speaker. Only a device a view had not named yet changes that choice (`choice::Named` turns what a view names into a `Pick`): a call or a voice that opens naming no device, or the one it named before, leaves the devices of the call already up. `voice::route_output` moves the speaker and tells once sound plays there.

A capture keeps the microphone open and a voice the speaker; muting drops the capture and leaves the voices playing. There is no limit on how many voices play.

How loud a voice is stands in its `Loudness` (`src/meter.rs`): each voice played has one, and each microphone's `Meter`. It rises at once with a level and falls by a share at each one after it, and whoever draws the voice reads it at its own frames, so no level is sent to anyone.

What happens to a lost, refused or returned device is decided in `src/route.rs`, for every system and the browser alike, and only on events: a device change, a pick, a capture or a voice where there was none.

- A stream that ended after it had sounded is opened again at once, one time.
- One that ended before it sounded waits for a device change. A change that came while it was still opening counts, and it is opened again at once: a headset plugged in is taken also when the first try came too early for it.
- A picked speaker that is gone leaves the voices going on on the system's own, and they move back once it is listed again; one that was back before its loss was heard is asked for again itself. Each voice is told so from the first moment and for as long as it holds (`Played::Speaker`, whose `Speaker::problem` is the one wording of what is wrong with a call's speaker).
- A microphone that is gone is told to each capture (`Captured::Status`) and no other is taken for it: which microphone hears a person is the person's choice. It opens again once it is listed.
- A refused microphone waits for the person: a pick, or a new capture.

In a browser the page's own peer connection sends the shared microphone's track (`Io::track`), which its sender never stops, and plays through `Io::voice_of`.

## Call send pressure

The native QUIC publication writer waits for transport datagram buffer space.
The publication queue still keeps the newest audio when full, but reports an
old datagram's replacement to the native publisher. The host's `VoiceRate`
owns the voice bitrate: a replacement or a cut halves it once, and it halves
again only after every packet queued at the old rate has left the queue. It
never goes under `AudioEncoder::LOWEST_BITRATE`, libopus's 500 bit/s. A packet
queued with nothing ahead of it (the writer caught up) puts it back at the
cap, 32 kbit/s. There is no timer. A new publication starts at the cap. Stream-mode video retains its group-cut
feedback and existing quality ladder. This describes local send pressure,
not receiver-loss feedback or WebSocket congestion control.

## A voice kept, and a sound held

A microphone told to take (`Meter::take`) writes what it hears into one Ogg Opus file: 48 kHz mono at 32 kbit/s, coded a tenth of a second at a time on the meter's own thread as the sound comes (`src/take.rs`), so a long take holds only its coded bytes. `src/ogg.rs` writes the file, because the crate that reads Ogg writes none. Each slice tells how loud it was and how long the take is by then; slices the window has not taken yet are told as one, the loudest of them at the newest length (`feed.rs`, `Loudest`). The take ends when it is kept, or when the microphone goes away or fails, which hands over what was heard; an encoder that fails ends it with nothing and says so. The meter's end throws it away. In a browser the page's own Opus coder codes it (`src/web.rs`, `src/web/call.rs`) into the same file. It needs feature `call`, whose codec it is; a build without it says it keeps no recordings.

`Player` plays a sound file that can be held (`Node::Sound`, `crates/host/src/render/sound.rs`). It leases the speaker only while it plays and decodes one second ahead of what is heard, so a held or ended sound costs nothing. It tells where it is as it begins, at each second of the sound, as it is held and at its end, from what the speaker took and not from a clock. The files it reads are those `src/sound.rs` does: WAV, FLAC, Ogg Vorbis, MP3, and with feature `call` Ogg Opus. Why one does not play is a `Phrase`: a refusal of the app's own, handed in on the file's `io::Error` as `ducktape_locale::Told`, comes out of the decoder as it went in, and a decoder's words stand inside a sentence of the app's.

## Video files

`Movie` plays a video file (`Node::Video`, `crates/host/src/render/video.rs`), opened through the shell's `contract::Videos` (the desktop's `src/os.rs`, the phone's `crates/phone/src/os.rs`). It reads the file through `MovieBytes`, range by range as the player asks: on Apple a resource loader of ours answers AVFoundation's content information (kind, length, ranged access) and each data request from the host's reads of the file's chunks on the network, and a cancelled request stops its read, so a play reads the parts it plays and never the whole file first. The system holds whoever asks a file for what it has not read of it yet, and the piece asks on the thread that draws the window, so a play first has the file read as far as making a player asks for, its tracks and its length (`Opening`, `NEEDED`), and makes the player once both are here. The host's reads answer on its runtime's threads, which live as long as the app and never drain an autorelease pool, so each answer drains its own (`Loader::load`): a request left in such a thread's pool holds the file's asset, and with it all the player had read of a file long closed. On macOS and iOS AVFoundation's player decodes it (H.264, HEVC, and VP9, which clips saved from Instagram often are), plays its sound and keeps its time. The system decodes VP9 only for an app that asked it to (`VTRegisterSupplementalVideoDecoderIfAvailable`, macOS 11 and iOS 26.2 on), which the first film opened does once for the process; the player takes a film whose format this device has no decoder for, shows no picture and then fails with a reason that names no format, so the piece names it (and, for VP9 on an older iOS, the version that plays it). A composition of the file's own tracks turns its pictures upright, and a video output hands them over as BGRA; a file with no picture gets no composition, which the player would throw on. The piece takes the picture for the moment each time the window draws a frame while it plays, and asks for the next frame only then; paused or ended, it asks for none.

A person sees how far a film is and takes it elsewhere, so `Movie` emits `Watched`: its state, whether it plays or is held, and where it is of how long (`Reached`), told as any of that changes and at each second. `Movie::go_to` has the player go to that very picture, played or held, and after the film's end too, whose player is made anew there; a film sent somewhere before it is open opens there. A held film asks for frames until its player gave the picture there, which one sent where it stands already did: AVFoundation has no second one for the same moment. Of AVFoundation and of the browser it goes to one place at a time and then to the newest it was sent to: a player sent on before it came shows nothing on the way, and a hand that drags is to see the pictures it passes. It goes no nearer to the end than 50 ms, where there is a picture to show; AVFoundation, sent to the very end, never says that it came.

The player's end and failure notifications tell the piece it is over, the failure's with why. AVFoundation tells of no read that failed in the middle of a film: it plays what it has and asks again meanwhile, then waits for good and asks no more until the film is sent somewhere. So the piece says that the film failed once it is to play, has nothing to go on with, and a read was refused with none on its way (`Loader::lacks_bytes`). On iOS the piece holds the app's audio session while it plays. In a browser a video element no page shows plays the file, its ranges asked through the page's service worker (`movies_fed_by`: the page's registration of it) and answered by the page; a film no worker feeds, a read that stopped and a page that went are each the film's failure, said as its state. `MovieBytes` answers a failed read with a `Phrase`; AVFoundation and the browser hand an error back in one language, so the piece keeps why its last read failed and says that when the player fails.

Linux has no player every machine is sure to have, so there, with feature `call`, `Movie` plays by our own (`src/movie/linux.rs`), from the file to the speaker:

- `bytes.rs` reads the file a megabyte at a time, one ahead of what is played, and keeps only the few around it.
- `film.rs` reads the `moov` box of an mp4 or QuickTime file (`mp4parse`): where each packet is, when it is shown by the file's edit lists, and the turn that sets the pictures upright. A download or a recording may list its packets in fragments through the file instead: `boxes.rs` reads them all, box by box, before the film begins.
- `frames.rs` decodes the pictures: H.264 by Cisco's OpenH264, the build a call uses (`src/codec/openh264.rs`), and VP9 by `rusty_vp9`. Both 8 bits a sample, 4:2:0 and whole pictures: a file of another kind (HEVC, AV1, 10 bits, interlaced) is refused in words before anything is played. A picture is known by its packet, because OpenH264 lets some out in another order than they are shown. A play that falls behind its sound goes on from the newest key that is due and that a decoder can begin at, and so does one sent elsewhere.
- `paint.rs` turns a picture into BGRA by the film's own matrix and range (the `yuv` crate), and upright.
- `heard.rs` decodes AAC-LC (symphonia) a second ahead of what is heard. A sound it can't decode leaves the pictures playing without it, and the log says why.
- `play.rs` keeps the time. The pictures follow the samples the speaker took; a film with no sound, and one whose sound is over, follow time itself. The window takes the picture that is due each time it draws, and what it does not take stops the decoding, never the sound. Sent elsewhere, a film begins anew there: with the picture that is seen then, decoded from the key before it, and with the sound from that sample on. The window and the thread meet in `Seen` alone, so what was on its way to the window is let go as the window asks.

A play has a thread of its own, which ends with it; a poster has one until its picture is drawn.

Anywhere else `PLAYS_VIDEO` is false: the shells offer no player there, and the host tells the view `Unsupported` without fetching the file.
