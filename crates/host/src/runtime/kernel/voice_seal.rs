//! `voice.seal` and `voice.accept`'s sealing, the same on every voice backend: a call's offer
//! sealed to the node its program runs on, and the answer opened with the call's one-time key.
use delivery::Pending;

pub(super) fn sealed(node: &[u8], program: &str, sdp: &str) -> Result<(Vec<u8>, Pending), String> {
    let node: [u8; delivery::KEY] = node
        .try_into()
        .map_err(|_| format!("a node's key is {} bytes", delivery::KEY))?;
    let recipient = delivery::node_recipient(&node).map_err(|refused| refused.to_string())?;
    let seeds = delivery::Seeds {
        ephemeral: rand::random(),
        file_key: rand::random(),
        nonce: rand::random(),
    };
    let plain = abi::encode(&(program.to_owned(), sdp.as_bytes().to_vec()));
    let offer = delivery::seal(recipient, &seeds, &plain).map_err(|refused| refused.to_string())?;
    Ok((offer, Pending::from_seed(rand::random())))
}

pub(super) fn opened(pending: Pending, sealed: &[u8]) -> Result<String, String> {
    let answer = pending
        .accept(sealed)
        .map_err(|refused| format!("the answer does not open: {refused}"))?;
    String::from_utf8(answer).map_err(|_| "the answer is not text".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeds() -> delivery::Seeds {
        delivery::Seeds {
            ephemeral: [1; delivery::KEY],
            file_key: [2; delivery::FILE_KEY],
            nonce: [3; delivery::PAYLOAD_NONCE],
        }
    }

    #[test]
    fn the_offer_opens_on_its_node_for_its_program_and_the_answer_with_the_calls_key() {
        let seed = [7; delivery::KEY];
        let node = ed25519_dalek::SigningKey::from_bytes(&seed)
            .verifying_key()
            .to_bytes();
        let (offer, pending) = sealed(&node, "speech", "v=0 offer").unwrap();
        let plain = delivery::open_as_node(&seed, &offer).unwrap();
        let (program, sdp): (String, Vec<u8>) = abi::decode(&plain).unwrap();
        assert_eq!(program, "speech");
        assert_eq!(sdp, b"v=0 offer");
        let answer = delivery::seal(pending.recipient(), &seeds(), b"v=0 answer").unwrap();
        assert_eq!(opened(pending, &answer).unwrap(), "v=0 answer");
    }

    #[test]
    fn an_answer_sealed_to_another_key_does_not_open() {
        let other = Pending::from_seed([9; delivery::KEY]);
        let answer = delivery::seal(other.recipient(), &seeds(), b"v=0 answer").unwrap();
        let pending = Pending::from_seed([8; delivery::KEY]);
        assert!(opened(pending, &answer).is_err());
    }

    #[test]
    fn a_node_key_of_the_wrong_length_is_refused() {
        assert!(sealed(&[1; 5], "speech", "v=0 offer").is_err());
    }
}
