# ducktape-av

This crate owns capture and playback devices. The host maps wire camera and microphone pieces to Camera and Meter; it does not open OS streams itself. The Cargo.toml header describes supported backends and build features.

## Call voice I/O

The call feature shares one voice I/O pair so mixed remote playback is available to echo cancellation. `voice::select_devices` records the publishing microphone and speaker selection. `voice::select_output` changes only playback selection; receiving audio must not reset the selected microphone. `voice::hold()` acquires that shared I/O without changing its selected devices.

The host records new publisher, unmute and changed-output selections while processing current media pieces. Ordinary redraws do not reapply an older piece’s selection. Background publisher startup cannot overwrite a newer selection. The device worker observes one selection snapshot, closes a changed stream and its release guards, then opens the replacement. A changed selection resets that device's existing retry state, including a previously denied device.

Capture holders keep the microphone open; playback consumers keep the speaker open. Muting drops capture without ending remote playback. The last holder releases the I/O. Selection alone neither opens a device nor keeps a device alive. Device-open failures continue through the existing status feeds.
