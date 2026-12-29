use finding::testkit::{self, FIRST, SECOND, founded_by};
use node_seal::invite::Invite;

use super::*;
use crate::backend::known_by::note_card;
use crate::backend::networks::Access;
use crate::backend::{Holder, RecentEndpoint, forget_endpoint, note_account, note_endpoint};

const ADDRESS: &str = "http://10.0.0.7:8080";
const BY_ACCESS: &str = "https://ab.cd.invalid";
const KEY: &str = "ab";

fn genesis() -> [u8; 32] {
    founded_by(FIRST).genesis()
}

fn link(brings: Option<Lets>) -> NetworkLink {
    let card = card(false);
    let whole = card
        .link(brings.clone().unwrap_or(Lets::OwnDevice))
        .unwrap();
    NetworkLink {
        brings: whole.brings.filter(|_| brings.is_some()),
        network: whole.network,
    }
}

fn invite() -> NetworkLink {
    link(Some(Lets::Invited([5; 32])))
}

fn card(anyone_joins: bool) -> finding::Card {
    finding::Card {
        anyone_joins,
        ..testkit::card(&founded_by(FIRST), 1, FIRST, 1)
    }
}

/// Of a network that lists the introducer every app asks.
fn card_of_a_listed_introducer() -> finding::Card {
    let mut card = card(false);
    card.coordinators.list = vec![default_introducer()];
    card
}

fn found_by(card: finding::Card) -> Known {
    let seated = card.seated.clone();
    Known { card, seated }
}

fn name() -> String {
    link(None).network.authority()
}

fn the_one() -> Found {
    let [found]: [Found; 1] = found_in(&networks()).try_into().unwrap();
    found
}

fn chain() -> String {
    networks()[0].chain().unwrap()
}

fn reached(url: &str) {
    let node = RecentEndpoint {
        url: url.into(),
        network: founded_by(FIRST).network,
        founded: 7,
        genesis: Some(genesis()),
        signed_in: false,
    };
    note_endpoint(node, None);
}

fn on_an_account(url: &str) {
    let holder = Holder {
        key: KEY.into(),
        name: "ada".into(),
    };
    note_account(url, Some((18, holder)));
}

#[test]
fn a_link_is_looked_up_by_its_letters_until_a_card_says_which_network_it_is() {
    let url = open_link(&link(None)).unwrap();
    assert_eq!(url, format!("https://{}.invalid", name()));
    let Found {
        name: known_as,
        network,
        bases,
    } = the_one();
    assert_eq!(known_as, name());
    assert_eq!(network.sought, Sought::Id(link(None).network));
    assert_eq!(network.introducers, [default_introducer()]);
    let at = At::Nowhere;
    assert_eq!(
        bases,
        [Base {
            url: url.clone(),
            at
        }]
    );
    assert_eq!(told(&url), Some(Told::Nothing));

    note_found(&name(), &found_by(card(false)));
    assert_eq!(told(&url), Some(Told::ByInvite));
    let set = testkit::seated(1, FIRST).set();
    let goes_by = GoesBy {
        genesis: genesis(),
        set,
    };
    assert_eq!(the_one().network.sought, Sought::Known(goes_by));
    note_found(&name(), &found_by(card(true)));
    assert_eq!(told(&url), Some(Told::Open));
}

#[test]
fn whoever_brings_an_invite_may_ask_and_spends_it_once() {
    let url = open_link(&invite()).unwrap();
    note_found(&name(), &found_by(card(false)));
    assert_eq!(told(&url), Some(Told::Open));
    let held = || invite_at(&networks(), &url).map(|invite| invite.0);
    assert_eq!(held(), Some([5; 32]));
    assert_eq!(open_link(&link(None)), Ok(url.clone()));
    assert_eq!(held(), Some([5; 32]), "a bare link takes no invite away");
    crate::backend::spend_invite(&url);
    assert_eq!(held(), None);
    assert_eq!(told(&url), Some(Told::ByInvite));
}

#[test]
fn an_account_that_let_this_device_in_has_every_node_found_by_the_link_and_no_access_held() {
    reached(ADDRESS);
    on_an_account(ADDRESS);
    assert_eq!(
        lets_in_next(&networks(), &chain(), KEY),
        None,
        "no card yet"
    );
    note_card(&genesis(), &card_of_a_listed_introducer());
    assert_eq!(
        lets_in_next(&networks(), &chain(), KEY),
        None,
        "no introducer finds it"
    );
    assert!(note_whether_found(&chain(), true));
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), Some(name()));
    assert_eq!(found_in(&networks()), [], "its address leads there alone");
    note_let_in(&chain(), KEY);
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), None);
    let another_key = "cd";
    assert_eq!(
        lets_in_next(&networks(), &chain(), another_key),
        Some(name())
    );
    let found = the_one();
    assert!(found.network.let_in);
    let at = At::Network {
        genesis: genesis(),
        node: None,
    };
    let url = ADDRESS.to_owned();
    assert_eq!(found.bases, [Base { url, at }]);
    assert_eq!(open_link(&invite()), Ok(ADDRESS.to_owned()));
    note_account(ADDRESS, None);
    assert_eq!(found_in(&networks()), [], "no account there holds its key");
}

#[test]
fn a_link_to_another_network_of_the_same_name_opens_nothing_on_a_device_that_was_there() {
    let url = open_link(&invite()).unwrap();
    note_found(&name(), &found_by(card(false)));
    let mut forged = invite();
    if let Some(brings) = &mut forged.brings {
        brings.genesis[31] ^= 1;
    }
    assert_eq!(open_link(&forged), Ok(url.clone()), "it never was on it");
    assert_eq!(told(&url), Some(Told::Nothing));
    open_link(&invite()).unwrap();
    note_found(&name(), &found_by(card(false)));
    reached(&url);
    assert!(open_link(&forged).is_err());
    assert_eq!(is_another(&url, &genesis()), None);
    assert!(is_another(&url, &[9; 32]).is_some());
}

#[test]
fn an_invite_is_taken_over_an_introducers_word_and_not_over_what_an_account_knows() {
    let url = open_link(&link(None)).unwrap();
    note_found(&name(), &found_by(card(false)));
    reached(&url);
    let mut other = invite();
    other.brings.as_mut().unwrap().genesis[31] ^= 1;
    on_an_account(&url);
    assert!(open_link(&other).is_err());
    note_account(&url, None);
    assert_eq!(open_link(&other), Ok(url.clone()));
    assert_eq!(told(&url), Some(Told::Nothing), "it is looked up anew");
}

#[test]
fn a_network_first_reached_by_access_info_is_found_by_its_link_once_that_info_is_gone() {
    reached(BY_ACCESS);
    on_an_account(BY_ACCESS);
    edit_networks(|records| {
        records[0].nodes[0].access = Some(Access::default());
    });
    note_card(&genesis(), &card(false));
    assert_eq!(found_in(&networks()), [], "its access info leads there");
    note_let_in(&chain(), KEY);
    forget_let_in(&chain());
    assert!(!the_one().network.let_in);
    assert_eq!(told(BY_ACCESS), Some(Told::Open));
}

#[test]
fn a_device_on_an_account_goes_by_the_computers_it_knows_and_another_by_its_invite() {
    let others = |lets| {
        let mut link = link(Some(lets));
        let set = testkit::seated(1, SECOND).set();
        link.brings.as_mut().unwrap().set = set;
        link
    };
    let url = open_link(&link(None)).unwrap();
    note_found(&name(), &found_by(card(false)));
    reached(&url);
    let set = || match the_one().network.sought {
        Sought::Known(goes_by) => goes_by.set,
        Sought::Id(_) => panic!("the device knows more than an id"),
    };
    open_link(&others(Lets::OwnDevice)).unwrap();
    assert_eq!(set(), testkit::seated(1, SECOND).set());
    on_an_account(&url);
    assert_eq!(set(), testkit::seated(1, FIRST).set());
    forget_endpoint(&url);
    open_link(&others(Lets::Invited([5; 32]))).unwrap();
    assert_eq!(set(), testkit::seated(1, SECOND).set());
}

#[test]
fn an_introducers_word_alone_says_who_runs_a_network_opened_by_a_bare_link() {
    let url = open_link(&link(None)).unwrap();
    note_found(&name(), &found_by(card(false)));
    assert!(is_on_an_introducers_word(&chain()));
    reached(&url);
    assert!(is_on_an_introducers_word(&chain()));
    open_link(&invite()).unwrap();
    assert!(!is_on_an_introducers_word(&chain()));
    crate::backend::spend_invite(&url);
    assert!(is_on_an_introducers_word(&chain()));
    on_an_account(&url);
    assert!(!is_on_an_introducers_word(&chain()));
}

#[test]
fn a_network_reached_at_its_address_is_on_nobodys_word() {
    reached(ADDRESS);
    assert!(!is_on_an_introducers_word(&chain()));
}

#[tokio::test]
async fn computers_noted_before_are_the_networks_whatever_order_they_are_named_in() {
    open_link(&link(None)).unwrap();
    note_found(&name(), &found_by(card(false)));
    let mut noted = testkit::seated(1, FIRST).validators;
    noted.reverse();
    assert!(follow_on(&chain(), noted.clone()).await);
    assert!(!follow_on("elsewhere-00000000", noted).await);
}

#[test]
fn an_invite_names_the_computers_checked_last_and_no_introducer_every_app_asks_anyway() {
    reached(ADDRESS);
    let into = |lets| link_into(&networks(), ADDRESS, lets);
    assert_eq!(into(Lets::OwnDevice), None, "no card yet");
    note_card(&genesis(), &card_of_a_listed_introducer());
    assert_eq!(into(Lets::OwnDevice), None, "no introducer finds it");
    assert!(note_whether_found(&chain(), true));
    let secret = Invite::mint().0;
    let text = into(Lets::Invited(secret)).unwrap();
    let brings = NetworkLink::read(&text).unwrap().brings.unwrap();
    assert_eq!(brings.lets, Lets::Invited(secret));
    assert_eq!(brings.genesis, genesis());
    assert_eq!(brings.set, testkit::seated(1, FIRST).set());
    assert_eq!(brings.introducers, []);

    note_let_in(&chain(), KEY);
    assert!(short_link(&networks(), ADDRESS).is_some());
    assert!(note_whether_found(&chain(), false));
    assert!(!note_whether_found(&chain(), false), "that is no news");
    assert_eq!(into(Lets::OwnDevice), None, "the network took it back");
    assert_eq!(short_link(&networks(), ADDRESS), None);
}
