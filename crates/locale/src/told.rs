//! The app's own refusal on an `io::Error`, both languages together, through whatever reads or writes for the app and
//! hands on only the error it met.

use crate::{Phrase, Tongue};

/// Why the app itself refused, on an `io::Error`: a reader gets both languages by [`told`], a log the English.
#[derive(Debug)]
pub struct Told(pub Phrase);

impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.of(Tongue::English))
    }
}

impl std::error::Error for Told {}

/// What the app itself refused with, in `error` or what caused it.
pub fn told(error: &(dyn std::error::Error + 'static)) -> Option<Phrase> {
    let mut cause = Some(error);
    while let Some(inner) = cause {
        let io = inner.downcast_ref::<std::io::Error>();
        let carried = io.and_then(std::io::Error::get_ref);
        if let Some(Told(said)) = carried.and_then(|why| why.downcast_ref::<Told>()) {
            return Some(said.clone());
        }
        cause = inner.source();
    }
    None
}
