//! The app's side of founding a network: the setup channel a founding node answers under its setup
//! code, and what the app does for each thing the founding waits on.

mod account;
pub mod flow;
mod next;
pub mod opening;
mod setup;

use abi::Refusal;
use ducktape_locale::{Phrase, Tongue, phrase};
use noded_client::{Asked, Client, Error, SignError, Signer, words};
use serde_json::Value;

pub use account::account;
pub use next::{
    Consent, FOUNDED_ALREADY, Next, Press, Unnamed, keyed, moved, named, next, over, signed,
};
pub use setup::{Heard, Said, asking, tell, watch};

/// The network a step acts on, the key that signs for it and the app's services it reads through.
pub struct Node<'a> {
    pub client: &'a Client,
    pub network: &'a str,
    pub signer: &'a dyn Signer,
    pub host: &'a dyn Host,
}

/// Why a step got nothing from a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// The network refused it: its reason, and the program's own words.
    Refused(Refusal),
    /// The network runs no program of this name.
    Absent(String),
    /// The op was sent, and nothing tells whether it ran.
    InDoubt,
    /// No node answered, as the app says it.
    Unreached(Phrase),
    /// It was not asked or its answer does not read, as the app says it.
    Unasked(Phrase),
}

impl Unanswered {
    /// The refusal's token; none where the network refused nothing.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Unanswered::Refused(refusal) => Some(&refusal.reason),
            Unanswered::Absent(_) => Some(abi::reason::UNKNOWN_PROGRAM),
            Unanswered::InDoubt | Unanswered::Unreached(_) | Unanswered::Unasked(_) => None,
        }
    }

    /// Why, to the person.
    pub fn said(self) -> Phrase {
        match self {
            Unanswered::Refused(refusal) => words::refused(&refusal.sentence),
            Unanswered::Absent(program) => phrase(
                format!("The network runs no {program}."),
                format!("네트워크에 {program}이(가) 없습니다."),
            ),
            Unanswered::InDoubt => phrase(
                "Sent, but there was no word on whether it went through.",
                "보냈지만 반영됐는지 확인하지 못했습니다.",
            ),
            Unanswered::Unreached(said) | Unanswered::Unasked(said) => said,
        }
    }

    /// Why, to the log: a refusal in the program's own words alone.
    pub fn logged(self) -> String {
        match self {
            Unanswered::Refused(refusal) => refusal.sentence,
            other => other.said().of(Tongue::English).to_string(),
        }
    }
}

impl From<Error> for Unanswered {
    fn from(error: Error) -> Self {
        match error {
            Error::Refused(refusal) => Unanswered::Refused(refusal),
            error @ Error::Decode(_) => Unanswered::Unasked(error.said()),
            error => Unanswered::Unreached(error.said()),
        }
    }
}

impl From<SignError> for Unanswered {
    fn from(refused: SignError) -> Self {
        Unanswered::Unasked(refused.0)
    }
}

impl From<Asked> for Unanswered {
    fn from(asked: Asked) -> Self {
        match asked {
            Asked::Unsigned(refused) => refused.into(),
            Asked::Node(error) => error.into(),
        }
    }
}

/// What the app does for a step: a program asked and sent ops in its own JSON, by the interface its
/// code publishes. Each answer is what a block holds, never what the node asked predicts.
pub trait Host: Send + Sync {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Unanswered>>;
    fn encode<'a>(
        &'a self,
        program: &'a str,
        op: Value,
    ) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>>;
    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>>;
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_that_did_not_answer_is_told_from_a_program_that_refused() {
        let cut = Unanswered::from(Error::Unreachable(phrase("no route", "길이 없음")));
        assert!(matches!(cut, Unanswered::Unreached(_)), "{cut:?}");
        assert_eq!(cut.reason(), None);
        let refusal = Refusal::new("not_owner", "not the owner");
        let refused = Unanswered::from(Error::Refused(refusal.clone()));
        assert_eq!(refused, Unanswered::Refused(refusal));
    }

    #[test]
    fn a_locked_key_and_a_refusal_are_told_apart_and_both_said_in_korean() {
        let locked = phrase("The key is locked.", "키가 잠겨 있습니다.");
        let unsigned = Unanswered::from(Asked::Unsigned(SignError(locked.clone())));
        assert_eq!(unsigned.reason(), None);
        assert_eq!(unsigned.said(), locked);
        let refusal = Refusal::new(abi::reason::UNKNOWN_PROGRAM, "no program runs there");
        let refused = Unanswered::from(Error::Refused(refusal));
        assert_eq!(refused.reason(), Some(abi::reason::UNKNOWN_PROGRAM));
        assert_eq!(
            refused.said().of(Tongue::Korean),
            &"네트워크가 거절했습니다: no program runs there"
        );
    }

    #[test]
    fn a_program_the_network_does_not_run_and_a_send_in_doubt_are_told_apart() {
        let absent = Unanswered::Absent("model".to_owned());
        assert_eq!(absent.reason(), Some(abi::reason::UNKNOWN_PROGRAM));
        assert_eq!(
            absent.said().of(Tongue::Korean),
            &"네트워크에 model이(가) 없습니다."
        );
        assert_eq!(Unanswered::InDoubt.reason(), None);
        let unsent = Unanswered::Unasked(phrase("The node is away.", "노드가 없습니다."));
        assert_ne!(Unanswered::InDoubt, unsent);
        assert_eq!(unsent.logged(), "The node is away.");
    }

    #[test]
    fn bytes_go_out_as_the_hex_they_come_back_as() {
        assert_eq!(hex(&[0, 15, 16, 255]), "000f10ff");
    }
}
