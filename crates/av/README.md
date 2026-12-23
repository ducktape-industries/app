# ducktape-av

This crate owns capture and playback devices. The host maps wire camera and microphone pieces to Camera and Meter; it does not open OS streams itself. The Cargo.toml header describes supported backends and build features.

## One owner a device

`Owner` (`src/owner.rs`) opens a device once while anything leases it, and tells each lease where the device is and how it ended. There is one for the cameras, one for the microphones (`src/backend.rs`) and one for the speakers (`src/speaker.rs`), which plays the sum of what its leases give it: a recording played back, a monitor, a chime and a sound all go through it. Nothing else opens a device, and what the window draws opens none: the host leases one for a piece its tree places, never for a copy of the tree (`crates/host/src/render/placed.rs`).

A stream that ends is told to every lease as `Status::Gone` with why. A device that comes or goes is an event of the system's (`src/changes.rs`): Core Audio's and AVFoundation's on Apple, PulseAudio's or `/dev/snd` and `/dev/video*` on Linux, `devicechange` in a browser, and on Android what the app hands `devices_changed`, `recordings_changed` and `display_turned` from its callbacks (`Devices.kt`). Nothing asks again on a clock. The clocks that stay are the camera's: no system says that a camera stopped delivering, so one silent for 1.5 s, or 5 s before its first picture, is gone (`CAMERA_FRAME_SILENCE_TIMEOUT`, `CAMERA_FIRST_FRAME_TIMEOUT`).

## Call voice I/O

Every call shares one voice I/O (`voice::hold`), so echo cancellation hears all that plays. It lives while anything holds it, begins on the system's own devices, and has one choice of microphone and speaker. Only a device a view had not named yet changes that choice (`choice::Named` turns what a view names into a `Pick`): a call or a voice that opens naming no device, or the one it named before, leaves the devices of the call already up. `voice::route_output` moves the speaker and tells once sound plays there.

A capture keeps the microphone open and a voice the speaker; muting drops the capture and leaves the voices playing. There is no limit on how many voices play.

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

## Video files

`Movie` plays a video file (`Node::Video`, `crates/host/src/render/video.rs`), opened through the shell's `contract::Videos` (the desktop's `src/os.rs`, the phone's `crates/phone/src/os.rs`). It reads the file through `MovieBytes`, range by range as the player asks: on Apple a resource loader of ours answers AVFoundation's content information (kind, length, ranged access) and each data request from the host's reads of the file's chunks on the network, and a cancelled request stops its read, so a play reads the parts it plays and never the whole file first. On macOS and iOS AVFoundation's player decodes it (HEVC and H.264 alike), plays its sound and keeps its time; a composition of the file's own tracks turns its pictures upright, and a video output hands them over as BGRA. The piece takes the picture for the moment each time the window draws a frame while it plays, and asks for the next frame only then; paused or ended, it asks for none. The player's end and failure notifications tell the piece it is over. On iOS the piece holds the app's audio session while it plays. `PLAYS_VIDEO` is false elsewhere; there the shells offer no player, and the host tells the view `Unsupported` without fetching the file.
