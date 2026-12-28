use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::Signer as _;
use commonware_cryptography::ed25519::PrivateKey;
use node_seal::reach::{Access, Coordinator};

use super::*;
use crate::locale::{Phrase, phrase};

const URL: &str = "https://home.example";

fn pass(node: &PrivateKey, sequence: u64, invite: Option<[u8; 32]>) -> Pass {
    let access = Access {
        node: node.public_key().as_ref().try_into().unwrap(),
        chain: "home".into(),
        coordinators: vec![Coordinator {
            key: [7; 32],
            at: "coordinator.example:4433".into(),
        }],
        sequence,
    };
    Pass {
        signed: access.sign(node),
        invite,
    }
}

fn known() -> Vec<NetworkRecord> {
    let node = crate::backend::RecentEndpoint {
        url: URL.into(),
        network: "home".into(),
        ..Default::default()
    };
    crate::backend::records_of(vec![node])
}

fn held(records: &[NetworkRecord]) -> Pass {
    let held = held_in(records).into_iter().find(|held| held.url == URL);
    held.unwrap().pass
}

#[test]
fn a_nodes_access_is_replaced_only_by_its_own_higher_sequence() {
    let node = PrivateKey::decode(Copying(&[1; 32])).unwrap();
    let other = PrivateKey::decode(Copying(&[2; 32])).unwrap();
    let mut known = known();
    assert!(noted(&mut known, URL, pass(&node, 2, None)));
    assert!(!noted(&mut known, URL, pass(&node, 1, None)));
    assert!(!noted(&mut known, URL, pass(&other, 9, None)));
    assert_eq!(held(&known), pass(&node, 2, None));
    assert!(noted(&mut known, URL, pass(&node, 3, None)));
    assert_eq!(held(&known), pass(&node, 3, None));
}

#[test]
fn access_info_is_read_from_the_apps_link_and_the_older_ones_and_is_no_address() {
    let node = PrivateKey::decode(Copying(&[1; 32])).unwrap();
    let pass = pass(&node, 2, Some([5; 32]));
    let older = format!("{}#{}", publisher::LINKS, pass.write().to_ascii_uppercase());
    for text in [pass.linked(), older, pass.write()] {
        assert_eq!(access_pasted(&format!(" {text}\n")), Some(Ok(pass.clone())));
        assert_eq!(noded_client::endpoint::endpoint_origin(&text), None);
    }
    assert!(
        holds_access("duck://#AB"),
        "a cut link is told as no invite"
    );
    for other in [URL, publisher::LINKS, "duck://home-725bcad1/chat/general"] {
        assert_eq!(access_pasted(other), None, "{other}");
    }
}

#[test]
fn a_node_with_no_address_is_shown_by_its_networks_name() {
    let node = crate::backend::RecentEndpoint {
        url: reached_only(&[7; 32]),
        network: "home".into(),
        ..Default::default()
    };
    assert_eq!((node.host(), node.named()), ("home", "home"));
    assert_eq!(node.label(), "home");
    let known = crate::session::KnownState::reached(vec![node.clone()]);
    assert_eq!(known.named(&node.url), Phrase::as_is("home"));
    let unknown = known.named(&reached_only(&[8; 32]));
    assert_eq!(unknown, phrase("the node", "이 노드"));
    assert_eq!(known.named(URL), Phrase::as_is(URL));
}

#[test]
fn an_invite_joins_what_is_held() {
    let node = PrivateKey::decode(Copying(&[1; 32])).unwrap();
    let mut known = known();
    assert!(noted(&mut known, URL, pass(&node, 2, None)));
    assert!(noted(&mut known, URL, pass(&node, 1, Some([5; 32]))));
    assert_eq!(held(&known), pass(&node, 2, Some([5; 32])));
}

#[test]
fn a_device_invite_carries_the_newest_word_of_its_own_node() {
    let node = PrivateKey::decode(Copying(&[1; 32])).unwrap();
    let other = PrivateKey::decode(Copying(&[2; 32])).unwrap();
    let mut known = known();
    let carries = |known: &[NetworkRecord], now: Option<Pass>| {
        let (key, text) = inviting(known, URL, now)?;
        let invite = Pass::read(&text).unwrap();
        assert_eq!(invite.invite_key().map(Vec::from), Some(key));
        Some(invite.signed)
    };
    let held = pass(&node, 2, None);
    let newer = pass(&node, 3, None);
    let says_newer = Some(newer.signed.clone());
    assert_eq!(carries(&known, None), None);
    assert_eq!(carries(&known, Some(newer.clone())), says_newer);
    assert!(noted(&mut known, URL, held.clone()));
    assert_eq!(carries(&known, Some(newer)), says_newer);
    for stands in [
        None,
        Some(pass(&node, 1, None)),
        Some(pass(&other, 9, None)),
    ] {
        assert_eq!(carries(&known, stands), Some(held.signed.clone()));
    }
}

#[test]
fn another_node_at_a_url_drops_the_access_held_there_and_its_own_node_keeps_it() {
    let node = PrivateKey::decode(Copying(&[1; 32])).unwrap();
    let other = PrivateKey::decode(Copying(&[2; 32])).unwrap();
    let mut known = known();
    assert!(!another_dropped(
        &mut known,
        URL,
        node.public_key().as_ref()
    ));
    assert!(noted(&mut known, URL, pass(&node, 2, None)));
    assert!(!another_dropped(
        &mut known,
        URL,
        node.public_key().as_ref()
    ));
    assert_eq!(held(&known), pass(&node, 2, None));
    assert!(another_dropped(
        &mut known,
        URL,
        other.public_key().as_ref()
    ));
    assert!(held_in(&known).is_empty());
}
