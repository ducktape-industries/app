# ducktape-av

This crate owns capture and playback devices. The host maps wire camera and microphone pieces to Camera and Meter; it does not open OS streams itself. The Cargo.toml header describes supported backends and build features.

## Call voice I/O

The call feature shares one voice I/O pair so mixed remote playback is available to echo cancellation. `voice::select_devices` records the publishing microphone and speaker selection. `voice::select_output` changes only playback selection; receiving audio must not reset the selected microphone. `voice::hold()` acquires that shared I/O without changing its selected devices.

The host records new publisher, unmute and changed-output selections while processing current media pieces. Ordinary redraws do not reapply an older piece’s selection. Background publisher startup cannot overwrite a newer selection. The device worker observes one selection snapshot, closes a changed stream and its release guards, then opens the replacement. A changed selection resets that device's existing retry state, including a previously denied device.

Capture holders keep the microphone open; playback consumers keep the speaker open. Muting drops capture without ending remote playback. The last holder releases the I/O. Selection alone neither opens a device nor keeps a device alive. Device-open failures continue through the existing status feeds.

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
