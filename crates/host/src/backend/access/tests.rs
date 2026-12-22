use commonware_codec::DecodeExt as _;
use commonware_cryptography::Signer as _;
use commonware_cryptography::ed25519::PrivateKey;
use node_seal::reach::{Access, Coordinator};

use super::*;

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

fn held(prefs: &serde_json::Value) -> Pass {
    let held = held_in(prefs).into_iter().find(|held| held.url == URL);
    held.unwrap().pass
}

#[test]
fn a_nodes_access_is_replaced_only_by_its_own_higher_sequence() {
    let node = PrivateKey::decode([1; 32].as_slice()).unwrap();
    let other = PrivateKey::decode([2; 32].as_slice()).unwrap();
    let mut prefs = serde_json::json!({});
    assert!(noted(&mut prefs, URL, pass(&node, 2, None)));
    assert!(!noted(&mut prefs, URL, pass(&node, 1, None)));
    assert!(!noted(&mut prefs, URL, pass(&other, 9, None)));
    assert_eq!(held(&prefs), pass(&node, 2, None));
    assert!(noted(&mut prefs, URL, pass(&node, 3, None)));
    assert_eq!(held(&prefs), pass(&node, 3, None));
}

#[test]
fn an_invite_joins_what_is_held_and_a_forgotten_node_takes_its_access_along() {
    let node = PrivateKey::decode([1; 32].as_slice()).unwrap();
    let mut prefs = serde_json::json!({});
    assert!(noted(&mut prefs, URL, pass(&node, 2, None)));
    assert!(noted(&mut prefs, URL, pass(&node, 1, Some([5; 32]))));
    assert_eq!(held(&prefs), pass(&node, 2, Some([5; 32])));
    keep_only(&mut prefs, &["https://elsewhere.example".to_owned()]);
    assert!(held_in(&prefs).is_empty());
}

#[test]
fn another_node_at_a_url_drops_the_access_held_there_and_its_own_node_keeps_it() {
    let node = PrivateKey::decode([1; 32].as_slice()).unwrap();
    let other = PrivateKey::decode([2; 32].as_slice()).unwrap();
    let mut prefs = serde_json::json!({});
    assert!(!another_dropped(
        &mut prefs,
        URL,
        node.public_key().as_ref()
    ));
    assert!(noted(&mut prefs, URL, pass(&node, 2, None)));
    assert!(!another_dropped(
        &mut prefs,
        URL,
        node.public_key().as_ref()
    ));
    assert_eq!(held(&prefs), pass(&node, 2, None));
    assert!(another_dropped(
        &mut prefs,
        URL,
        other.public_key().as_ref()
    ));
    assert!(held_in(&prefs).is_empty());
}
