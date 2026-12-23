//! The release keys an install trusts: the one this build pins and the signed handovers leading on from it.
//! Every channel file carries the whole chain, so an install reaches the newest key however many releases it missed.
//! A key nobody signs releases with yet is held in reserve by a handover from [`RESERVE`]: it signs only the next handover.

use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};

use crate::manifest::SuccessorKey;
use crate::release::{PublicKey, RELEASE_KEY, Signature, signing_key_from_hex};
use crate::verify::Refusal;

pub const RESERVE: u64 = u64::MAX;

const PUBLISHED: &str = include_str!("../release-keys.json");

/// `from` hands release signing to `to`, which alone signs from `from_sequence` on; `from` signs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handover {
    pub from: PublicKey,
    pub to: PublicKey,
    pub from_sequence: u64,
    pub signature: Signature,
}

impl Handover {
    pub fn signed(signer: &SigningKey, to: PublicKey, from_sequence: u64) -> Handover {
        let from = PublicKey::of(signer);
        Handover {
            from,
            to,
            from_sequence,
            signature: Signature::sign_handover(signer, &statement(&from, &to, from_sequence)),
        }
    }

    fn verifies(&self) -> bool {
        self.signature.verifies_handover(
            &self.from,
            &statement(&self.from, &self.to, self.from_sequence),
        )
    }

    fn says_the_same(&self, other: &Handover) -> bool {
        (self.from, self.to, self.from_sequence) == (other.from, other.to, other.from_sequence)
    }
}

fn statement(from: &PublicKey, to: &PublicKey, from_sequence: u64) -> Vec<u8> {
    [
        &from.as_bytes()[..],
        &to.as_bytes()[..],
        &from_sequence.to_be_bytes()[..],
    ]
    .concat()
}

/// The pinned key and the handovers walked from it, each one checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedKeys {
    pinned: PublicKey,
    handovers: Vec<Handover>,
}

impl TrustedKeys {
    pub fn pinned(pinned: PublicKey) -> TrustedKeys {
        TrustedKeys {
            pinned,
            handovers: Vec::new(),
        }
    }

    pub fn published() -> TrustedKeys {
        let handovers: Vec<Handover> =
            serde_json::from_str(PUBLISHED).expect("release-keys.json holds handovers");
        TrustedKeys::pinned(RELEASE_KEY)
            .walked(&handovers)
            .expect("release-keys.json holds a chain that verifies")
    }

    pub fn handovers(&self) -> &[Handover] {
        &self.handovers
    }

    pub fn newest(&self) -> PublicKey {
        self.handovers.last().map_or(self.pinned, |last| last.to)
    }

    pub fn walked(&self, offered: &[Handover]) -> Result<TrustedKeys, Refusal> {
        let mut keys = self.clone();
        let from_the_pinned = offered
            .iter()
            .skip_while(|handover| handover.from != self.pinned);
        for (at, handover) in from_the_pinned.enumerate() {
            match self.handovers.get(at) {
                Some(walked) if walked.says_the_same(handover) => {}
                Some(_) => return Err(Refusal::HandoverForked),
                None => {
                    let carries_on = handover.from == keys.newest() && handover.verifies();
                    if !carries_on {
                        return Err(Refusal::HandoverInvalid);
                    }
                    keys.handovers.push(handover.clone());
                }
            }
        }
        Ok(keys)
    }

    pub fn signer_at(&self, sequence: u64) -> PublicKey {
        self.keys_until(sequence).1
    }

    pub fn signing_since(&self, sequence: u64) -> Vec<PublicKey> {
        let (replaced, signer) = self.keys_until(sequence);
        let later = self.handovers.iter().skip(replaced.len());
        std::iter::once(signer)
            .chain(later.map(|handover| handover.to))
            .collect()
    }

    pub fn signing_key_for(&self, seed: &str, sequence: u64) -> Result<SigningKey, String> {
        let signer = signing_key_from_hex(seed)
            .ok_or("RELEASE_SIGNING_KEY is not 64 hex characters (a 32-byte ed25519 seed)")?;
        let derived = PublicKey::of(&signer);
        let expected = self.signer_at(sequence);
        if derived != expected {
            return Err(format!(
                "the seed's public key {derived} is not {expected}, which signs at {sequence}: nothing was signed"
            ));
        }
        Ok(signer)
    }

    pub(crate) fn keys_until(&self, sequence: u64) -> (Vec<PublicKey>, PublicKey) {
        let taken_over = self
            .handovers
            .iter()
            .rposition(|handover| handover.from_sequence <= sequence);
        match taken_over {
            None => (Vec::new(), self.pinned),
            Some(last) => (
                self.handovers[..=last]
                    .iter()
                    .map(|handover| handover.from)
                    .collect(),
                self.handovers[last].to,
            ),
        }
    }

    pub fn successor_at(&self, sequence: u64) -> Option<SuccessorKey> {
        let signer = self.signer_at(sequence);
        self.handovers
            .iter()
            .find(|handover| handover.from == signer && handover.from_sequence > sequence)
            .map(|handover| SuccessorKey {
                pubkey: handover.to,
                from_sequence: handover.from_sequence,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::testkit::key_pair;

    fn key(seed: u8) -> PublicKey {
        PublicKey::of(&key_pair(seed))
    }

    #[test]
    fn the_published_chain_verifies_from_the_release_key() {
        let keys = TrustedKeys::published();
        assert_eq!(keys.pinned, RELEASE_KEY);
        let walked_again = TrustedKeys::pinned(RELEASE_KEY).walked(keys.handovers());
        assert_eq!(walked_again, Ok(keys));
    }

    #[test]
    fn two_rotations_in_a_row_are_walked_from_the_first_key() {
        let chain = [
            Handover::signed(&key_pair(1), key(2), 110),
            Handover::signed(&key_pair(2), key(3), 200),
        ];
        let keys = TrustedKeys::pinned(key(1)).walked(&chain).unwrap();
        for (sequence, signer) in [(109, 1), (110, 2), (199, 2), (200, 3), (900, 3)] {
            assert_eq!(keys.signer_at(sequence), key(signer), "at {sequence}");
        }
        let later_pin = TrustedKeys::pinned(key(2)).walked(&chain).unwrap();
        assert_eq!(
            later_pin.signer_at(200),
            key(3),
            "from whichever key it holds"
        );
        assert_eq!(keys.walked(&chain[..1]), Ok(keys.clone()), "an older file");
        assert_eq!(keys.walked(&[]), Ok(keys));
    }

    #[test]
    fn a_reserve_key_signs_no_release_and_replaces_a_lost_one() {
        let reserve = Handover::signed(&key_pair(1), key(9), RESERVE);
        let keys = TrustedKeys::pinned(key(1))
            .walked(std::slice::from_ref(&reserve))
            .unwrap();
        assert_eq!(keys.signer_at(1_800_000_000), key(1));
        let replaced = [reserve, Handover::signed(&key_pair(9), key(2), 200)];
        let keys = keys.walked(&replaced).unwrap();
        assert_eq!(keys.signer_at(199), key(1));
        assert_eq!(keys.signer_at(200), key(2));
    }

    #[test]
    fn a_leaked_key_cannot_lead_an_install_that_walked_past_it_elsewhere() {
        let keys = TrustedKeys::pinned(key(1))
            .walked(&[Handover::signed(&key_pair(1), key(9), RESERVE)])
            .unwrap();
        let forged = Handover::signed(&key_pair(1), key(66), 5);
        assert_eq!(keys.walked(&[forged]), Err(Refusal::HandoverForked));
    }

    #[test]
    fn a_link_nobody_in_the_chain_signed_is_refused() {
        let pinned = TrustedKeys::pinned(key(1));
        let mut edited = Handover::signed(&key_pair(1), key(2), 110);
        edited.to = key(66);
        assert_eq!(pinned.walked(&[edited]), Err(Refusal::HandoverInvalid));
        let gap = [
            Handover::signed(&key_pair(1), key(2), 110),
            Handover::signed(&key_pair(3), key(4), 120),
        ];
        assert_eq!(pinned.walked(&gap), Err(Refusal::HandoverInvalid));
    }

    #[test]
    fn a_release_announces_the_handover_its_signer_makes_next() {
        let keys = TrustedKeys::pinned(key(1))
            .walked(&[Handover::signed(&key_pair(1), key(2), 110)])
            .unwrap();
        let announced = keys.successor_at(109).unwrap();
        assert_eq!((announced.pubkey, announced.from_sequence), (key(2), 110));
        assert_eq!(keys.successor_at(110), None);
    }
}
