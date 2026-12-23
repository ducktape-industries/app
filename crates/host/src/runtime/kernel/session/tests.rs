use abi::Root;
use abi::session::{Keyframe, PRECONF_NAMESPACE, Preconf, Session as Room, Signed, Update, Write};
use commonware_cryptography::{Signer as _, ed25519};
use std::collections::BTreeMap;

use super::{Mirror, Missed, SessionItem, StateKeys, highest, rooted};

fn room() -> Room {
    Room {
        program: "town".into(),
        room: "plaza".into(),
    }
}

fn key(seed: u64) -> ed25519::PrivateKey {
    ed25519::PrivateKey::from_seed(seed)
}

fn public(key: &ed25519::PrivateKey) -> Vec<u8> {
    key.public_key().to_vec()
}

fn signed<T: borsh::BorshSerialize>(key: &ed25519::PrivateKey, body: T) -> Signed<T> {
    let signature = key
        .sign(PRECONF_NAMESPACE, &abi::encode(&body))
        .as_ref()
        .to_vec();
    Signed {
        body,
        key: public(key),
        signature,
    }
}

fn keyframe(key: &ed25519::PrivateKey, tick: u64) -> Update {
    let state = StateKeys::new();
    Update::Keyframe(signed(
        key,
        Keyframe {
            session: room(),
            tick,
            root: rooted(&state),
            state: Vec::new(),
        },
    ))
}

fn preconf(key: &ed25519::PrivateKey, tick: u64, root: Root) -> Update {
    let writes: Vec<Write> = vec![(b"pos/7".to_vec(), Some(b"1".to_vec()))];
    Update::Preconf(signed(
        key,
        Preconf {
            session: room(),
            tick,
            root,
            inputs: Vec::new(),
            writes,
        },
    ))
}

fn walked() -> StateKeys {
    StateKeys::from([(b"pos/7".to_vec(), b"1".to_vec())])
}

fn take(
    mirror: &mut Mirror,
    named: &ed25519::PrivateKey,
    group: u64,
    update: Update,
) -> Result<Option<SessionItem>, Missed> {
    mirror.take(&room(), &public(named), group, update, 0)
}

#[test]
fn a_keyframe_then_a_tick_the_leader_signed_are_taken() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    let reset = take(&mut mirror, &leader, 0, keyframe(&leader, 4));
    assert!(matches!(
        reset,
        Ok(Some(SessionItem::Reset { tick: 4, .. }))
    ));
    let tick = take(
        &mut mirror,
        &leader,
        0,
        preconf(&leader, 5, rooted(&walked())),
    );
    assert!(matches!(tick, Ok(Some(SessionItem::Tick { tick: 5, .. }))));
    assert_eq!(mirror.open, Some((5, walked())));
}

#[test]
fn a_lost_tick_asks_once_skips_its_group_again_and_takes_the_next_groups_keyframe() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &leader, 0, keyframe(&leader, 1)).is_ok());
    let forged = take(&mut mirror, &leader, 0, preconf(&leader, 2, Root([9; 32])));
    assert!(forged.is_err_and(|missed| missed.refetch));
    assert_eq!(mirror.open, None);
    let replayed = take(&mut mirror, &leader, 0, keyframe(&leader, 1));
    assert!(matches!(replayed, Ok(None)));
    let replayed = take(&mut mirror, &leader, 0, preconf(&leader, 2, Root([9; 32])));
    assert!(matches!(replayed, Ok(None)));
    let fresh = take(&mut mirror, &leader, 1, keyframe(&leader, 2));
    assert!(matches!(
        fresh,
        Ok(Some(SessionItem::Reset { tick: 2, .. }))
    ));
}

#[test]
fn ticks_before_any_keyframe_ask_once_while_one_is_awaited() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    let first = take(
        &mut mirror,
        &leader,
        3,
        preconf(&leader, 7, rooted(&walked())),
    );
    assert!(first.is_err_and(|missed| missed.refetch));
    let same_group = take(
        &mut mirror,
        &leader,
        3,
        preconf(&leader, 8, rooted(&walked())),
    );
    assert!(matches!(same_group, Ok(None)));
    let next_group = take(
        &mut mirror,
        &leader,
        4,
        preconf(&leader, 9, rooted(&walked())),
    );
    assert!(next_group.is_err_and(|missed| !missed.refetch));
    assert!(take(&mut mirror, &leader, 4, keyframe(&leader, 9)).is_ok());
}

#[test]
fn a_keyframe_from_a_leader_not_yet_named_asks_again_only_while_no_state_is_held() {
    let named = key(21);
    let next = key(22);
    let mut mirror = Mirror::default();
    let early = take(&mut mirror, &named, 0, keyframe(&next, 1));
    assert!(early.is_err_and(|missed| missed.refetch));
    assert!(matches!(
        take(&mut mirror, &named, 0, keyframe(&next, 1)),
        Ok(None)
    ));
    let again = take(&mut mirror, &named, 1, keyframe(&next, 2));
    assert!(again.is_err_and(|missed| missed.refetch));
    assert!(take(&mut mirror, &named, 5, keyframe(&named, 3)).is_ok());
    let held = take(&mut mirror, &named, 2, keyframe(&next, 4));
    assert!(held.is_err_and(|missed| !missed.refetch));
    assert_eq!(mirror.open, Some((3, StateKeys::new())));
}

#[test]
fn a_keyframe_that_continues_the_told_state_from_the_same_leader_is_not_told_again() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &leader, 0, keyframe(&leader, 4)).is_ok());
    let newcomer = take(&mut mirror, &leader, 1, keyframe(&leader, 9));
    assert!(matches!(newcomer, Ok(None)));
    assert_eq!(mirror.open, Some((9, StateKeys::new())));
    let other = key(22);
    let new_leader = take(&mut mirror, &other, 2, keyframe(&other, 9));
    assert!(matches!(
        new_leader,
        Ok(Some(SessionItem::Reset { tick: 9, .. }))
    ));
    let tick = take(
        &mut mirror,
        &other,
        2,
        preconf(&other, 10, rooted(&walked())),
    );
    assert!(matches!(tick, Ok(Some(SessionItem::Tick { tick: 10, .. }))));
    let another_root = take(&mut mirror, &other, 3, keyframe(&other, 11));
    assert!(matches!(
        another_root,
        Ok(Some(SessionItem::Reset { tick: 11, .. }))
    ));
    let earlier = take(&mut mirror, &other, 4, keyframe(&other, 5));
    assert!(matches!(
        earlier,
        Ok(Some(SessionItem::Reset { tick: 5, .. }))
    ));
}

#[test]
fn an_accounts_seqs_start_from_the_highest_its_keys_kept() {
    let folder = std::env::temp_dir().join(format!("ducktape-seqs-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&folder).unwrap();
    let (classical, moved, gone) = (folder.join("a"), folder.join("b"), folder.join("c"));
    let kept = |seqs: &[(&str, u64)]| {
        let seqs: BTreeMap<String, u64> = seqs
            .iter()
            .map(|(room, seq)| (room.to_string(), *seq))
            .collect();
        abi::encode(&seqs)
    };
    std::fs::write(&classical, kept(&[("room", 7), ("hall", 2)])).unwrap();
    std::fs::write(&moved, kept(&[("room", 3), ("yard", 5)])).unwrap();
    let seqs = futures::executor::block_on(highest(&[classical, moved, gone]));
    let want: BTreeMap<String, u64> = [("hall", 2), ("room", 7), ("yard", 5)]
        .into_iter()
        .map(|(room, seq)| (room.to_owned(), seq))
        .collect();
    assert_eq!(seqs, want);
    let _ = std::fs::remove_dir_all(folder);
}
