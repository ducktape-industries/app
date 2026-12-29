//! The app's own words. Each crate that says something keeps its sentences in its `pack/`, in every language the app
//! brings, and code says one by its name: [`phrase!`] is the sentence, no reader's yet, and [`say!`] what it says to one.
//! A label, a notice or a sheet takes [`Words`] or a [`Phrase`], and neither is made from a bare string: what is no word
//! of the app's (a name, a number, an answer someone else wrote) says so with `as_is`.

pub mod kit;
mod network;
mod phrase;
#[cfg(feature = "ui")]
mod reader;
mod told;
mod tongue;
mod words;

pub use network::{OPEN_IN, OWN_NAME, Put, Says, Written, forget, put};
pub use phrase::{InEach, InPack, Phrase};
#[cfg(feature = "ui")]
pub use reader::{Languages, languages};
pub use told::{Told, told};
pub use tongue::{BRINGS, Spoken, Tongue, speaks};
pub use words::Words;

/// A text as a language's words are given.
pub type Text = std::borrow::Cow<'static, str>;

/// The crate's pack as its build script read it (`sentences::build`): every name its code says its sentences by.
#[macro_export]
macro_rules! sentences {
    () => {
        #[allow(dead_code, non_camel_case_types, non_upper_case_globals)]
        mod sentences {
            use $crate::kit;
            include!(concat!(env!("OUT_DIR"), "/sentences.rs"));
        }
    };
}

/// A sentence of the crate's pack by its name, with its values by theirs, for whichever reader it comes to:
/// `phrase!(save)`, `phrase!(left, by, room = of(it))`. A value may be a [`Phrase`] itself, said to that reader too.
#[macro_export]
#[allow(clippy::crate_in_macro_def)]
macro_rules! phrase {
    (@ $value:ident) => { $crate::kit::Value::of(&$value).given() };
    (@ $value:ident = $given:expr) => { $crate::kit::Value::of(&$given).given() };
    ($name:ident) => { crate::sentences::$name };
    ($name:ident, $($value:ident $(= $given:expr)?),+ $(,)?) => {
        crate::sentences::$name { $($value: $crate::phrase!(@ $value $(= $given)?)),+ }.said()
    };
}

/// What a sentence says to the reader a [`Tongue`] is for: `say!(t, save)`, `say!(t, left, by, room = of(it))`.
#[macro_export]
macro_rules! say {
    ($tongue:expr, $($sentence:tt)+) => {
        $crate::phrase!($($sentence)+).said($tongue)
    };
}

#[cfg(test)]
mod bare;
#[cfg(test)]
mod tests;
