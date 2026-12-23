//! Bind setup consent to the status that identified the node. Only that chain's account can arrive.

use crate::Consent;
use ducktape_locale::{Phrase, phrase};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    chain: String,
    signer: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrival {
    Waiting,
    Stopped(Phrase),
    NoAccount,
    Desk,
}

pub struct Lookup<'a> {
    pub chain: &'a str,
    pub signers: &'a [String],
    pub account: Option<bool>,
    pub failure: Option<&'a Phrase>,
}

impl Opening {
    pub fn identify(
        consent: &Consent,
        network: &str,
        founded: u64,
        chain: String,
        previous: Option<&Self>,
    ) -> Result<Self, Phrase> {
        let consented = consent.is_for(network, founded);
        let changed = previous.is_some_and(|old| old.chain != chain);
        let wrong = !consented || changed || chain.is_empty();
        if wrong {
            return Err(phrase(
                "This node answered for a different network. Check its address before trying again.",
                "이 노드는 다른 네트워크로 응답했습니다. 주소를 확인하고 다시 시도하세요.",
            ));
        }
        Ok(Self {
            chain,
            signer: crate::hex(&consent.key),
        })
    }

    pub fn arrival(&self, connected: Option<&str>, lookup: Lookup<'_>) -> Arrival {
        let Some(chain) = connected else {
            return Arrival::Waiting;
        };
        if chain != self.chain {
            return Arrival::Stopped(phrase(
                "The app is connected to a different network.",
                "앱이 다른 네트워크에 연결돼 있습니다.",
            ));
        }
        if lookup.chain != self.chain {
            return Arrival::Waiting;
        }
        if let Some(error) = lookup.failure {
            return Arrival::Stopped(error.clone());
        }
        if lookup.signers.is_empty() {
            return Arrival::Waiting;
        }
        if !lookup.signers.contains(&self.signer) {
            return Arrival::Stopped(phrase(
                "This device opened a different key from the founder's.",
                "이 기기가 창립자 키가 아닌 다른 키를 열었습니다.",
            ));
        }
        match lookup.account {
            None => Arrival::Waiting,
            Some(false) => Arrival::NoAccount,
            Some(true) => Arrival::Desk,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_status_binds_the_chain_and_a_retry_cannot_change_it() {
        let consent = Consent {
            network: "pond".into(),
            founded: 7,
            key: vec![5],
        };
        let bind = |time, chain: &str, previous| {
            Opening::identify(&consent, "pond", time, chain.into(), previous)
        };
        assert!(bind(6, "pond-a", None).is_err());
        let opening = bind(7, "pond-a", None).unwrap();
        assert!(bind(7, "pond-b", Some(&opening)).is_err());
        assert_eq!(bind(7, "pond-a", Some(&opening)).unwrap(), opening);
    }

    #[test]
    fn only_the_founders_lookup_on_the_identified_chain_opens_the_desk() {
        let opening = Opening {
            chain: "pond-a".into(),
            signer: "05".into(),
        };
        let read_as = |signers: &[&str], chain, account, failure| {
            let signers: Vec<String> = signers.iter().map(|key| (*key).to_owned()).collect();
            opening.arrival(
                Some("pond-a"),
                Lookup {
                    chain,
                    signers: &signers,
                    account,
                    failure,
                },
            )
        };
        let read = |chain, signer, account, failure| read_as(&[signer], chain, account, failure);
        assert_eq!(read("pond-b", "05", Some(true), None), Arrival::Waiting);
        assert!(matches!(
            read("pond-a", "06", Some(true), None),
            Arrival::Stopped(_)
        ));
        assert_eq!(read("pond-a", "05", None, None), Arrival::Waiting);
        let offline = Phrase::as_is("offline");
        assert_eq!(
            read("pond-a", "05", None, Some(&offline)),
            Arrival::Stopped(offline.clone())
        );
        assert_eq!(read("pond-a", "05", Some(false), None), Arrival::NoAccount);
        assert_eq!(read("pond-a", "05", Some(true), None), Arrival::Desk);
        let moved = read_as(&["05", "06"], "pond-a", Some(true), None);
        assert_eq!(moved, Arrival::Desk, "the founder's device moved its key");
        let unseated = read_as(&[], "pond-a", Some(true), None);
        assert_eq!(unseated, Arrival::Waiting);
    }
}
