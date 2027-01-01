//! The app's side of founding a network: the setup channel a founding node answers under its setup
//! code, and what the app does for each thing the founding waits on.

#[macro_use(phrase)]
extern crate ducktape_locale as _;

pub mod flow;
mod next;
pub mod opening;
mod setup;

pub use next::{
    Consent, FOUNDED_ALREADY, Next, Press, Unnamed, keyed, moved, named, next, signed,
    workspace_name,
};
pub use setup::{Heard, SETUP_CODE, Said, asking, tell, watch};

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_go_out_as_the_hex_they_come_back_as() {
        assert_eq!(hex(&[0, 15, 16, 255]), "000f10ff");
    }
}

ducktape_locale::sentences!();
