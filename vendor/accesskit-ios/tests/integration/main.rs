// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

#[cfg(target_os = "ios")]
mod accessibility_tree;
#[cfg(target_os = "ios")]
mod actions;
#[cfg(target_os = "ios")]
mod exploration;
#[cfg(target_os = "ios")]
mod fixtures;
#[cfg(target_os = "ios")]
mod harness;
#[cfg(target_os = "ios")]
mod text;
#[cfg(target_os = "ios")]
mod text_input;
#[cfg(target_os = "ios")]
mod updates;
#[cfg(target_os = "ios")]
mod util;

#[cfg(target_os = "ios")]
fn main() -> std::process::ExitCode {
    harness::run(&[
        ("exploration", exploration::TESTS),
        ("actions", actions::TESTS),
        ("updates", updates::TESTS),
        ("text", text::TESTS),
        ("text_input", text_input::TESTS),
    ])
}

#[cfg(not(target_os = "ios"))]
fn main() {}
