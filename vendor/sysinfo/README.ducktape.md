# sysinfo, ducktape's

The root `Cargo.toml` patches sysinfo 0.39.6, which `commonware-runtime` takes with every feature on.
No crate of ours calls it.

## Changes

- **The network code compiles for the iPhone** (`src/unix/apple/network.rs`). It reads
  `RTM_IFINFO2` from libc on every Apple system, and since 0.2.191 libc declares that constant for
  macOS alone. The file now holds the value itself. libc can't go back: `parking_lot_core` 0.10,
  which commonware takes, requires 0.2.191.

sysinfo 0.40 keeps that code to macOS, but commonware 2026.11.0 requires 0.39. This copy goes once
commonware takes 0.40 or later: the patch line leaves the root `Cargo.toml`, with its name in the
workspace's `exclude`, and this folder is deleted.
