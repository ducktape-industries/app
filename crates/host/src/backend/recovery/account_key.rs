//! The account's key, which whatever is encrypted for the account is sealed to: its devices leave the secret of it
//! for the recovery words with the program in the role `mls`, beside the computers that run the network. The app opens
//! it as the words are typed and leaves it to that program's view, as it leaves each other program its archive keys.

use ducktape_locale::Phrase;
use mls_keys::recovery::Words;
use mls_role::{BY_WORDS, ByWords, ForWords, PageRequest, Query, ROLE, Reply};
use noded_client::wire::Layer;
use noded_client::{Asked, Signer, words};
#[cfg(feature = "reach")]
use std::collections::BTreeMap;

#[cfg(feature = "reach")]
use super::noted::Computers;
use crate::backend::blobs::Fetch;
use crate::backend::views::roles;
use crate::backend::{NetworkSeat, RpcClient};
use crate::secrets::Owner;

const PAGE: u64 = 100;

/// The secrets of the account's key that the words opened, for the program that keeps them on this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Left {
    pub(super) program: String,
    pub(super) secrets: Vec<(u32, ForWords)>,
}

impl Left {
    pub(super) fn of(program: String, secrets: Vec<(u32, ForWords)>) -> Option<Self> {
        (!secrets.is_empty()).then_some(Left { program, secrets })
    }

    /// The computers that run the network, as each copy names them.
    #[cfg(feature = "reach")]
    pub(super) fn computers(&self) -> impl Iterator<Item = &Computers> {
        self.secrets.iter().map(|(_, left)| &left.computers)
    }

    /// Those that name computers which lead to the ones that run this network now.
    #[cfg(feature = "reach")]
    pub(super) fn led_here(mut self, leads_here: &BTreeMap<Computers, bool>) -> Option<Self> {
        (self.secrets).retain(|(_, left)| leads_here.get(&left.computers) == Some(&true));
        Left::of(self.program, self.secrets)
    }

    /// The name it is kept under here, and what is kept.
    pub(super) fn kept(&self, chain: &str, signer: &str) -> (String, Vec<u8>) {
        let owner = Owner {
            chain,
            signer,
            program: &self.program,
        };
        let secrets = self.secrets.iter().map(|(version, left)| ByWords {
            version: *version,
            secret: left.secret,
        });
        let secrets: Vec<ByWords> = secrets.collect();
        (owner.named(BY_WORDS), abi::encode(&secrets))
    }
}

/// What the account's devices left for the words that sign as `recovery`, or none where the network has no program in
/// that role.
pub(super) async fn left(
    client: &RpcClient,
    seat: &NetworkSeat,
    (account, recovery): (u64, &dyn Signer),
    typed: &Words,
) -> Result<Option<Left>, Phrase> {
    let network = seat.network();
    let filled = roles(client, network, recovery).await;
    let filled = filled.map_err(|error: Fetch| error.said())?.every;
    let Some(program) = filled.get(ROLE).cloned() else {
        return Ok(None);
    };
    let mut copies = Vec::new();
    let mut page = PageRequest::first(PAGE);
    loop {
        let asked = Query::Words {
            words: recovery.public_key(),
            account,
            page,
        };
        let answer = client
            .query(
                Layer::Confirmed,
                recovery,
                network.as_bytes(),
                &program,
                abi::encode(&asked),
            )
            .await
            .map_err(Asked::said)?;
        let answer = abi::decode(&answer);
        let answer: Reply = answer.map_err(|refusal| words::unread(&refusal.sentence))?;
        let Reply::Words(answered) = answer else {
            return Err(words::misanswered(&program, network));
        };
        copies.extend(answered.items);
        match answered.next {
            Some(next) => page = PageRequest::resume(Some(next), PAGE),
            None => break,
        }
    }
    let network = mls_keys::network(seat.chain());
    let open = |sealed: &[u8], bound_to: &[u8]| typed.open_bound(sealed, bound_to);
    let secrets = mls_role::opened_by(open, network.as_bytes(), account, &copies);
    Ok(Left::of(program, secrets))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::a_query_answered_by;
    use mls_role::{PageResponse, SealedSecret, words_bound_to};
    use noded_client::wire::Tip;

    const CHAIN: &str = "words-left-725bcad1";
    const KEEPER: &str = "ducktape-industries/keys";

    fn left_by(version: u32, words: &Words, left: &ForWords) -> SealedSecret {
        let network = mls_keys::network(CHAIN);
        let bound_to = words_bound_to(network.as_bytes(), 7, version);
        let (to, random) = (words.sealing_key(), [6; mls_keys::recovery::RANDOM]);
        SealedSecret {
            version,
            device: vec![1; 32],
            sealed: seal::hybrid::seal(&to, &abi::encode(left), &bound_to, random).unwrap(),
        }
    }

    #[tokio::test]
    async fn the_key_left_for_the_words_is_read_of_whoever_fills_the_role_and_opens_by_them_alone()
    {
        let node = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = crate::backend::rpc_client(format!("http://{}", node.local_addr().unwrap()));
        client.heard_roles(&abi::Roles::from_iter([(abi::role::PROGRAMS, "programs")]));
        client.heard(Tip {
            height: 7,
            id: [3; 32],
        });
        let (words, others) = (Words::of(&[5; 32]), Words::of(&[8; 32]));
        let for_words = ForWords {
            secret: [4; 32],
            computers: vec![vec![1; 32]],
        };
        let copies = [&others, &words].map(|to| left_by(2, to, &for_words));
        let answers = async {
            let filled = ::programs::Filled {
                role: ROLE.into(),
                program: KEEPER.into(),
                office: true,
            };
            let filled = ::programs::Reply::Filled(vec![filled]);
            a_query_answered_by(&node, |_| abi::encode(&filled)).await;
            let copies = Reply::Words(PageResponse {
                height: 9,
                items: copies.into(),
                next: None,
            });
            let read_of_the_keeper = |asked: &[u8]| {
                assert!(String::from_utf8_lossy(asked).contains(KEEPER));
                abi::encode(&copies)
            };
            a_query_answered_by(&node, read_of_the_keeper).await;
        };
        let seat = crate::backend::test_seat(CHAIN);
        let signer = mldsa::SigningKey::from_seed(&[9; 32]);
        let asked = left(&client, &seat, (7, &signer), &words);
        let (found, ()) = tokio::join!(asked, answers);
        assert_eq!(
            found.unwrap(),
            Left::of(KEEPER.into(), vec![(2, for_words)])
        );
    }

    #[cfg(feature = "reach")]
    #[test]
    fn a_key_counts_by_the_computers_named_beside_it_alone() {
        let (theirs, home) = (vec![vec![1; 32]], vec![vec![2; 32]]);
        let secret = |secret, computers: &Computers| ForWords {
            secret: [secret; 32],
            computers: computers.clone(),
        };
        let left = Left::of(
            KEEPER.into(),
            vec![(1, secret(1, &home)), (2, secret(2, &theirs))],
        );
        let leads_here = BTreeMap::from([(theirs.clone(), true), (home, false)]);
        let counts = left.clone().and_then(|left| left.led_here(&leads_here));
        assert_eq!(
            counts,
            Left::of(KEEPER.into(), vec![(2, secret(2, &theirs))])
        );
        let nothing_leads = left.and_then(|left| left.led_here(&BTreeMap::new()));
        assert_eq!(nothing_leads, None);
    }
}
