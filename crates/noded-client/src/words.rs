//! Sentences for the person, off errors the transport produced.

use ducktape_locale::Phrase;
pub use ducktape_locale::{Told, told};

/// `program` on `network` answered, but not what it was asked for.
pub fn misanswered(program: &str, network: &str) -> Phrase {
    phrase!(program_on_network_answered_in, program, network)
}

/// The network turned it down, for the reason its program gives.
pub fn refused(why: &str) -> Phrase {
    phrase!(network_refused_why, why)
}

/// The node answered in bytes that do not read, for the reason their reader gives.
pub fn unread(why: &str) -> Phrase {
    phrase!(nodes_answer_does_not_read, why)
}

/// What was tried at `at` (a file, an address, a tool) did not work, for the reason it gives.
pub fn failed_at(at: impl std::fmt::Display, why: impl std::fmt::Display) -> Phrase {
    failed_for(at, &own(why))
}

/// [`failed_at`], for a reason the app may say itself.
pub fn failed_for(at: impl std::fmt::Display, why: &Phrase) -> Phrase {
    phrase!(at_failed_why, at, why)
}

/// No connection was made.
pub fn unreached(why: &Phrase) -> Phrase {
    phrase!(node_could_not_be_reached, why)
}

/// The app is on no node to ask.
pub fn no_node() -> Phrase {
    phrase!(no_node_is_connected)
}

/// The words an error of the system's or a library's came with, to stand inside a sentence of the app's.
pub fn own(error: impl std::fmt::Display) -> Phrase {
    Phrase::as_is(format!("{error}"))
}

/// Why `error` came: as the app says it where it carries [`Told`], else in its own words.
pub fn why(error: &std::io::Error) -> Phrase {
    told(error).unwrap_or_else(|| own(error))
}

/// A sentence for a connection attempt that did not reach a node at `host`: nothing answered, or
/// something that is no node did; `None` for a node's own answer. `device` is what the person calls
/// this device ("phone", "computer"): the network it is on is this device's.
pub fn unreachable(host: &Phrase, error: &crate::Error, device: &Phrase) -> Option<Phrase> {
    if error.unanswered() {
        return Some(phrase!(nothing_answered_at_host_check, host, device));
    }
    if matches!(error, crate::Error::NotANode { .. }) {
        return Some(phrase!(something_answered_at_host_but, host));
    }
    None
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::Error;
    use ducktape_locale::Tongue;

    #[test]
    fn what_the_app_refuses_itself_is_said_in_both_languages_whatever_carries_it() {
        let refused = crate::sentences::this_device_is_offline;
        let carried = std::io::Error::other(Told(refused.clone()));
        assert_eq!(carried.to_string(), "this device is offline");
        assert_eq!(why(&carried), refused);
        assert_eq!(why(&std::io::Error::other("no")), own("no"));
        let failed = failed_for("key", &why(&carried));
        assert_eq!(
            failed.said(Tongue::brought("ko")),
            "key 작업에 실패했습니다: 이 기기가 오프라인입니다"
        );
        let silent = Error::Transport(crate::sentences::it_stayed_silent);
        assert_eq!(silent.to_string(), "it stayed silent");
        assert_eq!(
            silent.said().said(Tongue::brought("ko")),
            "컴퓨터의 응답을 받지 못했습니다: 응답이 없습니다"
        );
    }

    #[test]
    fn a_nodes_own_words_are_never_all_a_reader_gets() {
        let refusal = || abi::Refusal::new(abi::reason::INVALID_INPUT, "why");
        let answers = [
            Error::Refused(refusal()),
            Error::Decode(refusal()),
            Error::Failed {
                status: 503,
                sentence: "why".into(),
            },
            Error::NotANode { status: 200 },
            Error::Unreachable(own("why")),
            Error::Offline(own("why")),
            Error::Transport(own("why")),
            Error::Another(phrase!(this_isnt_network_this_device)),
        ];
        for error in answers {
            let said = error.said();
            let korean = said.said(Tongue::brought("ko"));
            assert!(korean.contains("니다"), "{error:?}: {korean}");
            assert!(!korean.contains(crate::NOT_A_NODE), "{error:?}: {korean}");
        }
    }

    #[test]
    fn a_transport_failure_names_the_node_not_the_raw_error() {
        let sentence = unreachable(
            &own("127.0.0.1:33835"),
            &Error::Transport(own("Failed to fetch")),
            &phrase!(phone),
        );
        let sentence = sentence.expect("a sentence for no answer");
        assert!(
            sentence
                .said(Tongue::brought("ko"))
                .contains("이 휴대폰에서 접속")
        );
        assert_eq!(
            Some(sentence.english().as_str()),
            Some(
                "Nothing answered at 127.0.0.1:33835. Check the address and make sure Ducktape is \
                 running there and reachable from this phone."
            )
        );
        let other = unreachable(
            &phrase!(node),
            &Error::NotANode { status: 301 },
            &phrase!(computer),
        );
        assert_eq!(
            other.as_ref().map(|other| other.english()).as_deref(),
            Some("Something other than Ducktape answered at the computer. Check the address.")
        );
        assert_eq!(
            other
                .as_ref()
                .map(|other| other.said(Tongue::brought("ko")))
                .as_deref(),
            Some("이 컴퓨터에서 Ducktape가 아닌 다른 프로그램이 응답했습니다. 주소를 확인하세요.")
        );
    }
}
