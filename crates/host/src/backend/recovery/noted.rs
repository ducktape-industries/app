//! Which computers run the network, as an account's devices noted it beside each key they sealed to its recovery words
//! (the account's own key and its note are sealed as one).
//! A network others run can show copies of those seals, or a key and a note of its own, so where only an introducer's
//! word says who runs it, a key the words open counts by its own note alone.

use ducktape_locale::Phrase;
use mls_keys::computers::Beside;
use noded_client::Signer;
use noded_client::identity::shared_secret;
use std::collections::BTreeMap;

use super::account_key::Left;
use super::{Opened, Unsealed};
use crate::backend::by_link::{follow_on, is_on_an_introducers_word};
use crate::backend::{NetworkSeat, RpcClient};

type Whose<'a> = (u64, &'a dyn Signer);
pub(super) type Computers = Vec<Vec<u8>>;

struct Noted {
    program: String,
    archive: Opened,
    computers: Option<Computers>,
}

pub(super) async fn borne_out(
    client: &RpcClient,
    seat: &NetworkSeat,
    whose: Whose<'_>,
    unsealed: Unsealed,
) -> Result<Unsealed, Phrase> {
    let none = Unsealed::default();
    let takes_a_word = unsealed != none && is_on_an_introducers_word(seat.chain());
    if !takes_a_word {
        return Ok(unsealed);
    }
    let Unsealed {
        archives,
        account_key,
    } = unsealed;
    let noted = noted(client, seat, whose, archives).await?;
    let with_archives = noted.iter().filter_map(|noted| noted.computers.as_ref());
    let with_the_key = account_key.iter().flat_map(Left::computers);
    let mut leads_here = BTreeMap::new();
    for computers in with_archives.chain(with_the_key) {
        if !leads_here.contains_key(computers) {
            let follows = follow_on(seat.chain(), computers.clone()).await;
            leads_here.insert(computers.clone(), follows);
        }
    }
    let kept = Unsealed {
        archives: by_its_own_note(noted, &leads_here),
        account_key: account_key.and_then(|left| left.led_here(&leads_here)),
    };
    if kept != none {
        return Ok(kept);
    }
    let network = seat.network();
    Err(match leads_here.is_empty() {
        true => phrase!(these_words_open_old_messages, network),
        false => phrase!(this_isnt_network_your_account, network),
    })
}

fn by_its_own_note(
    noted: Vec<Noted>,
    leads_here: &BTreeMap<Computers, bool>,
) -> BTreeMap<String, Vec<Opened>> {
    let mut kept: BTreeMap<String, Vec<Opened>> = BTreeMap::new();
    for Noted {
        program,
        archive,
        computers,
    } in noted
    {
        let leads = computers.and_then(|computers| leads_here.get(&computers));
        if leads == Some(&true) {
            kept.entry(program).or_default().push(archive);
        }
    }
    kept
}

async fn noted(
    client: &RpcClient,
    seat: &NetworkSeat,
    (account, recovery): Whose<'_>,
    opened: BTreeMap<String, Vec<Opened>>,
) -> Result<Vec<Noted>, Phrase> {
    let chain = mls_keys::network(seat.chain());
    let archives = (opened.into_iter()).flat_map(|(program, archives)| {
        archives.into_iter().map(move |key| (program.clone(), key))
    });
    let mut noted = Vec::new();
    for (program, archive) in archives {
        let beside = Beside {
            chain: chain.as_bytes(),
            account,
            program: &program,
            archive: &archive,
        };
        let sealed = match beside.name() {
            Ok(name) => {
                let kept = (program.as_str(), name);
                shared_secret(client, seat.network(), account, kept, recovery).await?
            }
            Err(_) => None,
        };
        let computers = sealed.and_then(|sealed| beside.open(&sealed));
        noted.push(Noted {
            program,
            archive,
            computers,
        });
    }
    Ok(noted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_bears_out_the_key_it_stands_beside_and_no_other() {
        let archive = |epoch, key| Opened {
            generation: 1,
            epoch,
            key: [key; 32],
        };
        let (theirs, home) = (vec![vec![1; 32]], vec![vec![2; 32]]);
        let noted = |archive, computers: Option<&Computers>| Noted {
            program: "chat".into(),
            archive,
            computers: computers.cloned(),
        };
        let shown_by_a_look_alike = vec![
            noted(archive(3, 7), None),
            noted(archive(4, 8), Some(&home)),
            noted(archive(5, 9), Some(&theirs)),
        ];
        let leads_here = BTreeMap::from([(theirs, true), (home, false)]);
        assert_eq!(
            by_its_own_note(shown_by_a_look_alike, &leads_here),
            BTreeMap::from([("chat".to_owned(), vec![archive(5, 9)])]),
            "the account's own keys stay closed, noted or not"
        );
    }
}
