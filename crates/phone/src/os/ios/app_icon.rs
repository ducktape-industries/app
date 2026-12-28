//! The icon an iPhone's home screen shows this app by. iOS keeps which one, and tells the person itself as it changes.
#![allow(unsafe_code, reason = "the error UIKit hands the answer")]

use crate::os::{INSTALLED_ICON, IconAnswered};
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_foundation::{NSError, NSString};
use objc2_ui_kit::UIApplication;
use std::cell::Cell;

pub fn worn() -> Option<String> {
    let app = UIApplication::sharedApplication(MainThreadMarker::new()?);
    let alternate = app.alternateIconName().map(|name| name.to_string());
    app.supportsAlternateIcons()
        .then(|| alternate.unwrap_or_else(|| INSTALLED_ICON.to_owned()))
}

pub fn wear(set: &str, done: IconAnswered) {
    let Some(main) = MainThreadMarker::new() else {
        return done(Err("not asked on the main thread".to_owned()));
    };
    let alternate = (set != INSTALLED_ICON).then(|| NSString::from_str(set));
    let done = Cell::new(Some(done));
    let answered = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: null, or an error UIKit keeps for the length of the call.
        let error = unsafe { error.as_ref() };
        let why = error.map(|error| error.localizedDescription().to_string());
        if let Some(done) = done.take() {
            done(why.map_or(Ok(()), Err));
        }
    });
    UIApplication::sharedApplication(main)
        .setAlternateIconName_completionHandler(alternate.as_deref(), Some(&answered));
}
