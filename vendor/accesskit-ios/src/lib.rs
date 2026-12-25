// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

//! iOS adapter for AccessKit.
//!
//! [`Adapter`] exposes an AccessKit accessibility tree to iOS via UIKit's
//! accessibility API. It gives you full control over when the accessibility
//! tree is initialized and updated, and requires you to forward the UIKit
//! accessibility methods it names from your `UIView` subclass.
//!
//! What VoiceOver meets, in what order and with what words, is worked out in
//! `elements`, which knows nothing of UIKit and is tested on any machine.

#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(any(target_os = "ios", test))]
mod elements;

#[cfg(target_os = "ios")]
mod adapter;
#[cfg(target_os = "ios")]
mod context;
#[cfg(target_os = "ios")]
mod event;
#[cfg(target_os = "ios")]
mod node;
#[cfg(target_os = "ios")]
mod text;
#[cfg(target_os = "ios")]
mod text_input;
#[cfg(target_os = "ios")]
mod util;

#[cfg(target_os = "ios")]
pub use adapter::Adapter;
#[cfg(target_os = "ios")]
pub use event::QueuedEvents;
#[cfg(target_os = "ios")]
pub use objc2_foundation::{CGPoint, NSArray, NSInteger, NSObject};
#[cfg(target_os = "ios")]
pub use text::{TextPosition, TextRange, TextSelectionRect, TextTokenizer};
