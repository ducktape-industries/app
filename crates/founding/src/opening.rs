//! Bind setup consent to the status that identified the node. Only that chain's account can arrive.

use crate::Consent;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    chain: String,
    signer: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrival {
    Waiting,
    Stopped(String),
    NoAccount,
    Desk,
}

pub struct Lookup<'a> {
    pub chain: &'a str,
    pub signer: &'a str,
    pub account: Option<bool>,
    pub failure: Option<&'a str>,
}

impl Opening {
    pub fn identify(
        consent: &Consent,
        network: &str,
        founded: u64,
        chain: String,
        previous: Option<&Self>,
    ) -> Result<Self, String> {
        let consented = network == consent.network && founded == consent.founded;
        let changed = previous.is_some_and(|old| old.chain != chain);
        let wrong = !consented || changed || chain.is_empty();
        if wrong {
            return Err("This node answered for a different network. Check its address before trying again.".into());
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
            return Arrival::Stopped("The app is connected to a different network.".into());
        }
        if lookup.chain != self.chain {
            return Arrival::Waiting;
        }
        if let Some(error) = lookup.failure {
            return Arrival::Stopped(error.into());
        }
        if lookup.signer.is_empty() {
            return Arrival::Waiting;
        }
        if lookup.signer != self.signer {
            return Arrival::Stopped(
                "This device opened a different key from the founder's.".into(),
            );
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
        let read = |chain, signer, account, failure| {
            opening.arrival(
                Some("pond-a"),
                Lookup {
                    chain,
                    signer,
                    account,
                    failure,
                },
            )
        };
        assert_eq!(read("pond-b", "05", Some(true), None), Arrival::Waiting);
        assert!(matches!(
            read("pond-a", "06", Some(true), None),
            Arrival::Stopped(_)
        ));
        assert_eq!(read("pond-a", "05", None, None), Arrival::Waiting);
        assert_eq!(
            read("pond-a", "05", None, Some("offline")),
            Arrival::Stopped("offline".into())
        );
        assert_eq!(read("pond-a", "05", Some(false), None), Arrival::NoAccount);
        assert_eq!(read("pond-a", "05", Some(true), None), Arrival::Desk);
    }
}
