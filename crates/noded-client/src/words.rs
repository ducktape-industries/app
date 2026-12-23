//! Sentences for the person, off errors the transport produced.

use ducktape_locale::{Phrase, Tongue, phrase};

/// `program` on `network` answered, but not what it was asked for.
pub fn misanswered(program: &str, network: &str) -> Phrase {
    phrase(
        format!("{program} on {network} answered in a shape this app does not read."),
        format!("{network}의 {program}이(가) 이 앱이 읽지 못하는 형태로 답했습니다."),
    )
}

/// The network turned it down, for the reason its program gives.
pub fn refused(why: &str) -> Phrase {
    phrase(
        format!("The network refused: {why}"),
        format!("네트워크가 거절했습니다: {why}"),
    )
}

/// The node answered in bytes that do not read, for the reason their reader gives.
pub fn unread(why: &str) -> Phrase {
    phrase(
        format!("The node's answer does not read: {why}"),
        format!("노드의 답을 읽지 못했습니다: {why}"),
    )
}

/// What was tried at `at` (a file, an address, a tool) did not work, for the reason it gives.
pub fn failed_at(at: impl std::fmt::Display, why: impl std::fmt::Display) -> Phrase {
    failed_for(at, &own(why))
}

/// [`failed_at`], for a reason the app may say itself.
pub fn failed_for(at: impl std::fmt::Display, why: &Phrase) -> Phrase {
    because(
        format!("{at} failed"),
        format!("{at} 작업에 실패했습니다"),
        why,
    )
}

/// No connection was made.
pub fn unreached(why: &Phrase) -> Phrase {
    because(
        "The node could not be reached",
        "노드에 연결하지 못했습니다",
        why,
    )
}

/// The app is on no node to ask.
pub fn no_node() -> Phrase {
    phrase("no node is connected", "연결된 노드가 없습니다")
}

/// What did not work, then why, each in the reader's language.
pub fn because(
    english: impl std::fmt::Display,
    korean: impl std::fmt::Display,
    why: &Phrase,
) -> Phrase {
    let (in_english, in_korean) = (why.of(Tongue::English), why.of(Tongue::Korean));
    phrase(
        format!("{english}: {in_english}"),
        format!("{korean}: {in_korean}"),
    )
}

/// The words an error of the system's or a library's came with, to stand inside a sentence of the app's.
pub fn own(error: impl std::fmt::Display) -> Phrase {
    Phrase::as_is(format!("{error}"))
}

/// Why the app itself refused, on an `io::Error`: a reader gets both languages by [`why`], a log the English.
#[derive(Debug)]
pub struct Told(pub Phrase);

impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.of(Tongue::English))
    }
}

impl std::error::Error for Told {}

/// Why `error` came: as the app says it where it carries [`Told`], else in its own words.
pub fn why(error: &std::io::Error) -> Phrase {
    told(error).unwrap_or_else(|| own(error))
}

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

/// A sentence for a connection attempt that did not reach a node at `host`,
/// for the common shapes of `message`: nothing answered (reqwest's "error
/// sending request for url (...)"), something answered but not as a node
/// ([`crate::NOT_A_NODE`]), the connect step's own timeout; `None` for any
/// other. `device` is what the person calls this device ("phone",
/// "computer"): the network it is on is this device's.
pub fn unreachable(host: &Phrase, message: &str, device: &Phrase) -> Option<Phrase> {
    if message.contains("error sending request") {
        return Some(Phrase::each(|tongue| {
            let (host, device) = (host.of(tongue), device.of(tongue));
            tongue.says(
                format!(
                    "Nothing answered at {host}. Check the address, and that the node is up and \
                     reachable from this {device}'s network."
                ),
                format!(
                    "{host}에서 아무 응답이 없습니다. 주소가 맞는지, 노드가 켜져 있고 이 {device}의 \
                     네트워크에서 닿을 수 있는지 확인하세요."
                ),
            )
        }));
    }
    if message.contains(crate::NOT_A_NODE) {
        return Some(Phrase::each(|tongue| {
            let host = host.of(tongue);
            tongue.says(
                format!(
                    "Something answered at {host}, but not a ducktape node. Check the address."
                ),
                format!("{host}에서 응답이 왔지만 ducktape 노드가 아닙니다. 주소를 확인하세요."),
            )
        }));
    }
    if message.contains("did not answer in time") {
        return Some(Phrase::each(|tongue| {
            let host = host.of(tongue);
            tongue.says(
                format!(
                    "{host} has not answered. Check that the node is running, then Connect again."
                ),
                format!(
                    "{host}이(가) 응답하지 않습니다. 노드가 켜져 있는지 확인한 뒤 다시 연결하세요."
                ),
            )
        }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    #[test]
    fn what_the_app_refuses_itself_is_said_in_both_languages_whatever_carries_it() {
        let refused = phrase("The file is elsewhere.", "파일이 다른 곳에 있습니다.");
        let carried = std::io::Error::other(Told(refused.clone()));
        assert_eq!(carried.to_string(), "The file is elsewhere.");
        assert_eq!(why(&carried), refused);
        assert_eq!(why(&std::io::Error::other("no")), own("no"));
        let failed = failed_for("key", &why(&carried));
        assert_eq!(
            failed.of(Tongue::Korean),
            "key 작업에 실패했습니다: 파일이 다른 곳에 있습니다."
        );
        let silent = Error::Transport(phrase("It did not answer.", "답하지 않았습니다."));
        assert_eq!(silent.to_string(), "It did not answer.");
        assert_eq!(
            silent.said().of(Tongue::Korean),
            "노드의 답이 돌아오지 않았습니다: 답하지 않았습니다."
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
        ];
        for error in answers {
            let said = error.said();
            let korean = said.of(Tongue::Korean);
            assert!(korean.contains("니다"), "{error:?}: {korean}");
            assert!(!korean.contains(crate::NOT_A_NODE), "{error:?}: {korean}");
        }
    }

    #[test]
    fn a_transport_failure_names_the_node_not_the_raw_error() {
        let sentence = unreachable(
            &own("127.0.0.1:33835"),
            "error sending request for url (http://127.0.0.1:33835/v1/status)",
            &phrase("phone", "휴대폰"),
        );
        let sentence = sentence.expect("a sentence for no answer");
        assert!(sentence.of(Tongue::Korean).contains("이 휴대폰의 네트워크"));
        assert_eq!(
            Some(sentence.of(Tongue::English).as_str()),
            Some(
                "Nothing answered at 127.0.0.1:33835. Check the address, and that the node is up \
                 and reachable from this phone's network."
            )
        );
        let other = unreachable(
            &phrase("the node", "이 노드"),
            &format!("node answered 301: {}", crate::NOT_A_NODE),
            &phrase("computer", "컴퓨터"),
        );
        assert_eq!(
            other
                .as_ref()
                .map(|other| other.of(Tongue::English).as_str()),
            Some("Something answered at the node, but not a ducktape node. Check the address.")
        );
        assert_eq!(
            other
                .as_ref()
                .map(|other| other.of(Tongue::Korean).as_str()),
            Some("이 노드에서 응답이 왔지만 ducktape 노드가 아닙니다. 주소를 확인하세요.")
        );
    }
}
