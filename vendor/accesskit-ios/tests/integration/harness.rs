// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

//! UIKit must be used from the main thread, where libtest doesn't run tests, so these run one after
//! another in `main`.

use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};
use std::panic::catch_unwind;
use std::process::ExitCode;

pub struct Test {
    pub name: &'static str,
    pub run: fn(),
}

macro_rules! tests {
    ($($name:ident),* $(,)?) => {
        &[$($crate::harness::Test { name: stringify!($name), run: $name }),*]
    };
}
pub(crate) use tests;

pub fn run(suites: &[(&str, &[Test])]) -> ExitCode {
    // On a Mac (Catalyst) a window can be made only once the process has an application.
    if let Some(application) = AnyClass::get("NSApplication") {
        let _: *mut AnyObject = unsafe { msg_send![application, sharedApplication] };
    }
    let only = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    let mut failed = 0;
    let mut passed = 0;
    for (suite, tests) in suites {
        for test in *tests {
            let name = format!("{suite}::{}", test.name);
            if only.as_ref().is_some_and(|only| !name.contains(only)) {
                continue;
            }
            match catch_unwind(test.run) {
                Ok(()) => passed += 1,
                Err(_) => {
                    failed += 1;
                    eprintln!("{name} FAILED");
                }
            }
        }
    }
    println!("{passed} passed, {failed} failed");
    match failed {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
