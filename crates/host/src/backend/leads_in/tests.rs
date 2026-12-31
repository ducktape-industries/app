use finding::testkit::{self, FIRST, founded_by};
use noded_client::hex::hex_encode;

use super::super::networks::NodeRecord;
use super::*;

const AT_HOME: &str = "http://192.168.0.7:8080";
const HERE: &str = "http://127.0.0.1:8080";
const ON_THE_WEB: &str = "https://garage.example.org";
const NEXT_TO_IT: &str = "https://attic.example.org";
const NAMED: &str = "https://ab.cd.invalid";

/// A network of the nodes at `urls`, whose card lists the introducer every app asks.
fn garage(urls: &[&str]) -> NetworkRecord {
    let mut card = testkit::card(&founded_by(FIRST), 1, FIRST, 1);
    card.coordinators.list = vec![default_introducer()];
    let node = |url: &&str| NodeRecord {
        url: (*url).to_owned(),
        ..NodeRecord::default()
    };
    let mut record = NetworkRecord {
        network: "garage".into(),
        genesis: Some([1; 32]),
        nodes: urls.iter().map(node).collect(),
        ..NetworkRecord::default()
    };
    record.by_link.card = Some(hex_encode(&abi::encode(&card)));
    record
}

fn leads(record: &NetworkRecord, url: &str) -> Option<(LeadBy, String)> {
    let way_there = lead_to(std::slice::from_ref(record), url);
    let lead = way_there.lead()?;
    Some((lead.by, lead.to.clone()))
}

#[test]
fn a_network_is_told_by_its_link_where_the_introducer_every_app_asks_finds_it() {
    let link = Some((LeadBy::Link, "duck://garage-01010101".to_owned()));
    let address = Some((LeadBy::Address, ON_THE_WEB.to_owned()));
    let mut known = garage(&[ON_THE_WEB]);
    known.by_link.found = true;
    for (every_app_finds, told) in [
        (None, &address),
        (Some(false), &address),
        (Some(true), &link),
    ] {
        known.by_link.every_app_finds = every_app_finds;
        assert_eq!(&leads(&known, ON_THE_WEB), told, "{every_app_finds:?}");
    }
}

#[test]
fn that_nothing_leads_there_is_told_once_its_computers_said_so() {
    let mut known = garage(&[AT_HOME]);
    let told = |known: &NetworkRecord| lead_to(std::slice::from_ref(known), AT_HOME);
    assert_eq!(told(&known), WayThere::Unheard);
    known.by_link.every_app_finds = Some(false);
    assert_eq!(told(&known), WayThere::Nothing);
    assert_eq!(lead_to(&[], AT_HOME), WayThere::Unheard);
}

#[test]
fn only_an_address_that_opens_from_anywhere_stands_in_for_the_link() {
    let known = garage(&[AT_HOME, HERE, NAMED]);
    for url in [AT_HOME, HERE, NAMED] {
        assert_eq!(leads(&known, url), None, "{url}");
    }
    let known = garage(&[AT_HOME, NEXT_TO_IT, ON_THE_WEB]);
    let address = |url: &str| Some((LeadBy::Address, url.to_owned()));
    assert_eq!(leads(&known, AT_HOME), address(NEXT_TO_IT));
    assert_eq!(
        leads(&known, ON_THE_WEB),
        address(ON_THE_WEB),
        "the one in use"
    );
}

#[test]
fn whoever_asks_is_told_the_address_the_network_registered() {
    let mut known = garage(&[HERE, NEXT_TO_IT]);
    known.on_the_web = Some(ON_THE_WEB.to_owned());
    for url in [HERE, NEXT_TO_IT] {
        let told = Some((LeadBy::Address, ON_THE_WEB.to_owned()));
        assert_eq!(leads(&known, url), told, "{url}");
    }
    known.on_the_web = Some(NAMED.to_owned());
    let told = Some((LeadBy::Address, NEXT_TO_IT.to_owned()));
    assert_eq!(
        leads(&known, HERE),
        told,
        "a name no browser finds was told"
    );
}

#[test]
fn another_device_is_told_an_address_that_opens_on_it_whichever_way_this_one_came() {
    let address =
        |known: &NetworkRecord, url: &str| address_of_a_device(std::slice::from_ref(known), url);
    let mut known = garage(&[HERE, AT_HOME, NAMED]);
    assert_eq!(address(&known, AT_HOME).as_deref(), Some(AT_HOME));
    for url in [HERE, NAMED, ""] {
        assert_eq!(address(&known, url), None, "{url}");
    }
    known.on_the_web = Some(ON_THE_WEB.to_owned());
    for url in [HERE, AT_HOME, NAMED] {
        assert_eq!(address(&known, url).as_deref(), Some(ON_THE_WEB), "{url}");
    }
}

#[test]
fn who_gets_in_by_it_is_what_the_networks_card_says() {
    let joins = |record: &NetworkRecord| {
        let way_there = lead_to(std::slice::from_ref(record), ON_THE_WEB);
        way_there.lead().map(|lead| lead.anyone_joins)
    };
    let mut known = garage(&[ON_THE_WEB]);
    assert_eq!(joins(&known), Some(Some(false)));
    known.by_link.card = None;
    assert_eq!(joins(&known), Some(None), "nobody said");
}
