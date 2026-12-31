use commonware_cryptography::Signer as _;
use commonware_cryptography::ed25519::PrivateKey;
use finding::testkit::{self, FIRST, SECOND, founded_by};
use node_seal::invite::Invite;
use noded_client::identity::WaysThere;
use noded_client::wire::Whereabouts;

use super::*;
use crate::backend::known_by::note_card;
use crate::backend::leads_in::{lead_to, link_into, note_ways_there};
use crate::backend::networks::Access;
use crate::backend::{
    Holder, LeadBy, RecentEndpoint, WayThere, forget_endpoint, held_access, note_access,
    note_account, note_endpoint,
};

const ADDRESS: &str = "http://10.0.0.7:8080";
const BY_ACCESS: &str = "https://ab.cd.invalid";
const KEY: &str = "ab";

fn genesis() -> [u8; 32] {
    founded_by(FIRST).genesis()
}

fn link(brings: Option<Lets>) -> NetworkLink {
    let card = card(false);
    let whole = card
        .link(brings.clone().unwrap_or(Lets::OwnDevice), Vec::new())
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

/// `card` as an introducer gave it.
fn found_by(card: finding::Card) -> ItsCard {
    let seated = card.seated.clone();
    ItsCard {
        known: Known { card, seated },
        is_introduced: true,
    }
}

/// `card` as its own computer gave it.
fn shown_by(card: finding::Card) -> ItsCard {
    ItsCard {
        is_introduced: false,
        ..found_by(card)
    }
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

/// What the network's computers say of whether the introducer every app asks finds it by its link.
fn its_link_leads(by_link: bool) -> WaysThere {
    let through = by_link.then(|| default_introducer().key);
    WaysThere {
        by_link,
        through: Some(through.into_iter().collect()),
        on_the_web: None,
        alone: None,
    }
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
    assert!(note_ways_there(&chain(), &its_link_leads(true)));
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
fn an_invite_names_the_computers_checked_last_and_each_introducer_of_the_network() {
    reached(ADDRESS);
    let into = |lets| link_into(&networks(), ADDRESS, lets);
    assert_eq!(into(Lets::OwnDevice), None, "no card yet");
    note_card(&genesis(), &card_of_a_listed_introducer());
    assert_eq!(into(Lets::OwnDevice), None, "no introducer finds it");
    assert!(note_ways_there(&chain(), &its_link_leads(true)));
    let secret = Invite::mint().0;
    let text = into(Lets::Invited(secret)).unwrap();
    let brings = NetworkLink::read(&text).unwrap().brings.unwrap();
    assert_eq!(brings.lets, Lets::Invited(secret));
    assert_eq!(brings.genesis, genesis());
    assert_eq!(brings.set, testkit::seated(1, FIRST).set());
    assert_eq!(brings.introducers, [default_introducer()]);
    assert_eq!(brings.computers, []);

    note_let_in(&chain(), KEY);
    assert!(lead_to(&networks(), ADDRESS).lead().is_some());
    assert!(note_ways_there(&chain(), &its_link_leads(false)));
    assert!(
        !note_ways_there(&chain(), &its_link_leads(false)),
        "that is no news"
    );
    assert_eq!(into(Lets::OwnDevice), None, "the network took it back");
    assert_eq!(lead_to(&networks(), ADDRESS), WayThere::Nothing);
}

#[test]
fn a_network_found_through_another_introducer_alone_is_not_told_by_its_link() {
    reached(ADDRESS);
    note_card(&genesis(), &card_of_a_listed_introducer());
    let told = || lead_to(&networks(), ADDRESS);
    assert_eq!(told(), WayThere::Unheard);
    let found_through = |through| WaysThere {
        by_link: true,
        through,
        on_the_web: None,
        alone: None,
    };
    let every_apps = default_introducer().key;
    assert!(note_ways_there(
        &chain(),
        &found_through(Some(vec![vec![9; 32]]))
    ));
    assert_eq!(told(), WayThere::Nothing, "no other app opens that link");
    let own_device = link_into(&networks(), ADDRESS, Lets::OwnDevice);
    assert!(own_device.is_some(), "a link that names who to ask");
    let both = Some(vec![vec![9; 32], every_apps]);
    assert!(note_ways_there(&chain(), &found_through(both)));
    assert_eq!(told().lead().map(|lead| lead.by), Some(LeadBy::Link));
    assert!(note_ways_there(&chain(), &found_through(None)));
    assert_eq!(told(), WayThere::Unheard, "nobody says through whom");
}

const WIFI: &str = "192.168.1.5:9000";
const TAILNET: &str = "100.64.0.9:9000";
const ROUTER: &str = "203.0.113.7:9000";

fn at(at: &[&str]) -> Computer {
    Computer {
        key: testkit::computer(1),
        at: at.iter().copied().map(str::to_owned).collect(),
    }
}

fn is_at(inside: &str) -> Whereabouts {
    Whereabouts {
        computer: testkit::computer(1),
        inside: vec![inside.to_owned()],
        outside: vec![ROUTER.to_owned()],
    }
}

fn invite_to(inside: &str) -> NetworkLink {
    let link = card(false).link(Lets::Invited([5; 32]), vec![at(&[inside])]);
    link.unwrap()
}

#[test]
fn a_network_that_lists_nobody_is_gone_to_where_its_computer_says_it_is() {
    reached(ADDRESS);
    on_an_account(ADDRESS);
    note_card(&genesis(), &card(false));
    let into = || link_into(&networks(), ADDRESS, Lets::OwnDevice);
    assert_eq!(into(), None, "nothing leads there");
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), None);

    assert!(note_whereabouts(&chain(), &is_at(WIFI)));
    assert!(!note_whereabouts(&chain(), &is_at(WIFI)), "that is no news");
    let brings = NetworkLink::read(&into().unwrap()).unwrap().brings.unwrap();
    assert_eq!(brings.introducers, []);
    assert_eq!(
        brings.computers,
        [at(&[WIFI])],
        "it says nothing of where it is on the internet"
    );
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), Some(name()));

    note_let_in(&chain(), KEY);
    assert!(note_whereabouts(&chain(), &is_at(TAILNET)));
    let network = the_one().network;
    assert_eq!(network.introducers, []);
    assert_eq!(network.computers, [at(&[TAILNET, ROUTER])]);

    note_card(&genesis(), &card_of_a_listed_introducer());
    let network = the_one().network;
    assert_eq!(network.introducers, [default_introducer()]);
    assert_eq!(
        network.computers,
        [at(&[ROUTER])],
        "that one says whether the two are on the same network"
    );
}

#[test]
fn a_node_held_by_its_access_info_is_dialed_where_it_said_it_is_on_the_internet_and_stays_held_so()
{
    reached(ADDRESS);
    on_an_account(ADDRESS);
    note_card(&genesis(), &card_of_a_listed_introducer());
    let node = PrivateKey::from_seed(1);
    let access = node_seal::reach::Access {
        node: testkit::computer(1).try_into().unwrap(),
        chain: chain(),
        coordinators: Vec::new(),
        sequence: 1,
    };
    let pass = node_seal::reach::Pass {
        signed: access.sign(&node),
        invite: None,
    };
    assert!(note_access(ADDRESS, pass));
    let is_dialed_at = || held_access()[0].at.clone();
    assert!(is_dialed_at().is_empty());

    assert!(note_whereabouts(&chain(), &is_at(WIFI)));
    assert_eq!(is_dialed_at(), [ROUTER]);
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), None);
    assert_eq!(found_in(&networks()), []);
}

#[test]
fn an_invite_that_says_where_a_computer_is_asks_nobody_and_a_later_one_says_it_moved() {
    let url = open_link(&invite_to(WIFI)).unwrap();
    let network = the_one().network;
    assert_eq!(network.introducers, []);
    assert_eq!(network.computers, [at(&[WIFI])]);

    note_found(&name(), &shown_by(card(false)));
    reached(&url);
    on_an_account(&url);
    assert!(!networks()[0].by_link.found, "no introducer led there");
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), Some(name()));
    note_let_in(&chain(), KEY);
    assert_eq!(open_link(&invite_to(TAILNET)), Ok(url));
    let known = || the_one().network.computers;
    assert_eq!(known(), [at(&[TAILNET])]);

    let mut forged = invite_to("10.0.0.66:9000");
    forged.brings.as_mut().unwrap().genesis[31] ^= 1;
    open_link(&forged).unwrap();
    assert_eq!(known(), [at(&[TAILNET])], "that is another network");
}

#[test]
fn an_invite_opened_once_the_network_lists_an_introducer_lets_the_device_in_too() {
    let url = open_link(&invite_to(WIFI)).unwrap();
    note_found(&name(), &shown_by(card_of_a_listed_introducer()));
    reached(&url);
    on_an_account(&url);
    assert!(!networks()[0].by_link.found);
    assert_eq!(lets_in_next(&networks(), &chain(), KEY), Some(name()));

    note_found(&name(), &found_by(card_of_a_listed_introducer()));
    assert!(networks()[0].by_link.found, "an introducer led there");
}

/// Anybody who holds an invite of the network can write another that names a computer of theirs.
#[test]
fn what_a_link_says_of_computers_stands_in_no_link_and_takes_nothing_from_what_they_say() {
    reached(ADDRESS);
    on_an_account(ADDRESS);
    note_card(&genesis(), &card(false));
    note_let_in(&chain(), KEY);
    note_whereabouts(&chain(), &is_at(WIFI));
    let known = || the_one().network.computers;
    let own = || {
        let text = link_into(&networks(), ADDRESS, Lets::OwnDevice).unwrap();
        NetworkLink::read(&text).unwrap().brings.unwrap().computers
    };
    let theirs = Computer {
        key: testkit::computer(2),
        at: vec!["203.0.113.66:9000".to_owned()],
    };
    let mut forged = invite_to(TAILNET);
    forged.brings.as_mut().unwrap().computers = vec![at(&[TAILNET]), theirs.clone()];
    open_link(&forged).unwrap();
    assert_eq!(known(), [at(&[WIFI, ROUTER, TAILNET]), theirs.clone()]);
    assert_eq!(own(), [at(&[WIFI])]);

    let of_theirs = Whereabouts {
        computer: theirs.key,
        ..is_at(TAILNET)
    };
    let was = known();
    assert!(!note_whereabouts(&chain(), &of_theirs));
    assert_eq!(known(), was, "this device is on no such computer");

    open_link(&invite_to(TAILNET)).unwrap();
    assert_eq!(known(), [at(&[WIFI, ROUTER, TAILNET])]);
    note_whereabouts(&chain(), &is_at(TAILNET));
    assert_eq!(known(), [at(&[TAILNET, ROUTER])]);
    assert_eq!(own(), [at(&[TAILNET])]);
}
