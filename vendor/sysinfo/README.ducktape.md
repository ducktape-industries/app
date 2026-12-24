# sysinfo, ours

The root `Cargo.toml` patches it in for `commonware-runtime`, which takes it with every feature on. No crate
of ours calls it, and its tests read the machine they run on, so it is outside the app's workspace.

commonware 2026.11.0 requires 0.39 (`line` in `UPSTREAM.toml`). sysinfo 0.40 has our one change, so this
copy goes once commonware takes 0.40 or later: the patch line leaves the root `Cargo.toml`, with its name in
the workspace's `exclude`, and this folder is deleted.

Published sources and the MIT license retained.

## Changes

- **The network code compiles for the iPhone.** It reads `RTM_IFINFO2` from libc on every Apple system, and
  since 0.2.191 libc declares that constant for macOS alone, so the file holds the value itself. libc cannot
  go back: `parking_lot_core` 0.10, which commonware takes, requires 0.2.191.
  Files: `src/unix/apple/network.rs`.
  Tests: none, no gate builds the iPhone app.
