use abi::Root;
use abi::session::{
    Failure, Keyframe, PRECONF_NAMESPACE, Preconf, Session as Room, Signed, Update, Write, unled,
};
use commonware_cryptography::{Signer as _, ed25519};

use super::{Mirror, Missed, Pieces, SessionItem, StateKeys, rooted, said, wire};
use crate::backend::live as pipe;
use crate::runtime::kernel::tests::{Mode, fake_node, view};
use wire::methods;

struct Unasked;

impl pipe::Session for Unasked {
    fn open(
        &self,
        _: pipe::Ask,
    ) -> futures::future::BoxFuture<'static, Result<pipe::Request, wire::Error>> {
        unreachable!("no leader was named")
    }
}

#[test]
fn a_watch_is_opened_again_on_the_node_a_reconnect_took_up() {
    let mut view = view();
    let node_heard = || {
        let (told, asked) = std::sync::mpsc::channel();
        (fake_node(vec![("/", Mode::Told(told))]), asked)
    };
    let on =
        |view: &crate::runtime::View, node: &super::Node, moved: u64| crate::runtime::Connection {
            client: Some(node.client.clone()),
            network: node.network.clone(),
            live: Some(std::sync::Arc::new(Unasked)),
            rev: view.connection.rev + moved,
            ..view.connection.clone()
        };
    let (first, asked_first) = node_heard();
    view.connection = on(&view, &first.node, 0);
    let session = methods::Session {
        connected: true,
        chain_id: "net#1".into(),
        signer: "ed25519:7".into(),
        account: Some(7),
        endpoint: String::new(),
    };
    let watch = wire::Request {
        id: 4,
        kind: "session.watch".into(),
        payload: wire::encode(&"plaza".to_owned()),
    };
    view.answer(watch, &Some(wire::encode(&session)));
    assert_eq!(view.pending, [], "the watch was refused");
    asked_first
        .recv()
        .expect("its node is asked who leads the room");
    view.tracks.sessions[0].activated = true;

    let (second, asked_second) = node_heard();
    let connection = on(&view, &second.node, 1);
    view.reconnect(&connection);
    assert_eq!(view.pending, [], "the watch was not opened again");
    asked_second.recv().expect("the node it moved to is asked");
    let mut told = view.pending.clone();
    view.replies.drain_into(&mut told);
    let reopening = wire::encode(&SessionItem::Reopening);
    let [
        wire::Event::Response {
            id: 4,
            result,
            done: false,
        },
    ] = &told[..]
    else {
        panic!("the watch was told {told:?}")
    };
    assert_eq!(result.as_ref().ok(), Some(&reopening));
    let watched: Vec<bool> = (view.tracks.sessions.iter())
        .map(|controller| controller.activated)
        .collect();
    assert_eq!(watched, [true], "one watch, sending on the press it had");
}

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

fn stands(mirror: &Mirror) -> Option<(u64, StateKeys)> {
    let state = mirror.state.clone()?;
    Some((mirror.numbers.tick, state))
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
    assert_eq!(stands(&mirror), Some((5, walked())));
}

#[test]
fn a_lost_tick_asks_once_skips_its_group_again_and_takes_the_next_groups_keyframe() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &leader, 0, keyframe(&leader, 1)).is_ok());
    let forged = take(&mut mirror, &leader, 0, preconf(&leader, 2, Root([9; 32])));
    assert!(forged.is_err_and(|missed| missed.refetch));
    assert_eq!(stands(&mirror), None);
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
    assert_eq!(stands(&mirror), Some((3, StateKeys::new())));
}

#[test]
fn a_keyframe_that_continues_the_told_state_from_the_same_leader_is_not_told_again() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &leader, 0, keyframe(&leader, 4)).is_ok());
    let newcomer = take(&mut mirror, &leader, 1, keyframe(&leader, 9));
    assert!(matches!(newcomer, Ok(None)));
    assert_eq!(stands(&mirror), Some((9, StateKeys::new())));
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
fn an_input_is_numbered_past_the_last_tick_heard_and_the_input_before_it() {
    let (first, second) = (key(21), key(22));
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &first, 0, keyframe(&first, 40)).is_ok());
    let sent = (mirror.numbers.take(), mirror.numbers.take());
    assert_eq!(sent, (41, 42));
    let walks = |tick| preconf(&first, tick, rooted(&walked()));
    assert!(take(&mut mirror, &first, 0, walks(41)).is_ok());
    assert_eq!(mirror.numbers.take(), 43);
    assert!(take(&mut mirror, &first, 0, walks(90)).is_ok());
    assert_eq!(mirror.numbers.take(), 91);
    let forged = preconf(&first, 91, Root([9; 32]));
    assert!(take(&mut mirror, &first, 0, forged).is_err());
    assert!(mirror.state.is_none(), "an input waits for the state");
    assert!(take(&mut mirror, &first, 1, keyframe(&first, 90)).is_ok());
    assert_eq!(
        mirror.numbers.take(),
        92,
        "the same leader ran 91 already, though its state was lost since"
    );
    assert!(take(&mut mirror, &second, 2, keyframe(&second, 60)).is_ok());
    assert_eq!(
        mirror.numbers.take(),
        61,
        "another leader goes on from the last commit"
    );
    assert!(take(&mut mirror, &second, 3, keyframe(&second, 50)).is_ok());
    assert_eq!(mirror.numbers.take(), 51, "the same leader starting over");
}

#[test]
fn a_keyframe_of_the_state_held_is_not_told_and_still_moves_the_next_input() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &leader, 0, keyframe(&leader, 4)).is_ok());
    let sent = (mirror.numbers.take(), mirror.numbers.take());
    assert_eq!(sent, (5, 6));
    let same_state = take(&mut mirror, &leader, 1, keyframe(&leader, 9));
    assert!(matches!(same_state, Ok(None)));
    assert_eq!(
        mirror.numbers.take(),
        10,
        "ticks were lost, and a player who joined again in them signs past its joining"
    );
}

#[test]
fn a_subscription_opened_again_waits_for_the_state_and_numbers_on() {
    let leader = key(21);
    let mut mirror = Mirror::default();
    assert!(take(&mut mirror, &leader, 0, keyframe(&leader, 90)).is_ok());
    assert_eq!(mirror.numbers.take(), 91);
    mirror.subscribed_again();
    assert!(mirror.state.is_none());
    let told = take(&mut mirror, &leader, 0, keyframe(&leader, 90));
    assert!(matches!(
        told,
        Ok(Some(SessionItem::Reset { tick: 90, .. }))
    ));
    assert_eq!(mirror.numbers.take(), 92, "the leader ran 91 already");
}

fn in_pieces(update: &Update, size: usize) -> Vec<Update> {
    let whole = abi::encode(update);
    let last = whole.len().div_ceil(size) - 1;
    whole
        .chunks(size)
        .enumerate()
        .map(|(at, bytes)| Update::Part {
            last: at == last,
            bytes: bytes.to_vec(),
        })
        .collect()
}

#[test]
fn updates_in_pieces_of_two_groups_that_come_mixed_are_each_whole() {
    let leader = key(21);
    let (older, newer) = (keyframe(&leader, 4), keyframe(&leader, 5));
    let (of_older, of_newer) = (in_pieces(&older, 40), in_pieces(&newer, 40));
    let last = of_older.len() - 1;
    assert!(last > 1);
    assert_eq!(of_newer.len(), of_older.len());
    let mut held = Pieces::default();
    for at in 0..last {
        assert_eq!(held.whole(3, of_older[at].clone()), Ok(None));
        assert_eq!(held.whole(4, of_newer[at].clone()), Ok(None));
    }
    assert_eq!(held.whole(3, of_older[last].clone()), Ok(Some(older)));
    let tick = preconf(&leader, 5, rooted(&walked()));
    assert_eq!(held.whole(3, tick.clone()), Ok(Some(tick)));
    assert_eq!(held.whole(4, of_newer[last].clone()), Ok(Some(newer)));
}

#[test]
fn a_group_that_ended_leaves_no_piece_behind() {
    let leader = key(21);
    let update = keyframe(&leader, 4);
    let pieces = in_pieces(&update, 40);
    let (last, before) = pieces.split_last().expect("pieces");
    let mut held = Pieces::default();
    assert_eq!(held.whole(3, pieces[0].clone()), Ok(None));
    held.ended(3);
    assert!(held.groups.is_empty());
    for piece in before {
        assert_eq!(held.whole(3, piece.clone()), Ok(None));
    }
    assert_eq!(held.whole(3, last.clone()), Ok(Some(update)));
}

#[test]
fn pieces_of_every_group_stay_within_one_groups_size_and_the_newest_is_kept() {
    let leader = key(21);
    let update = keyframe(&leader, 4);
    let pieces = in_pieces(&update, 40);
    let (last, before) = pieces.split_last().expect("pieces");
    let mut held = Pieces::default();
    let full = Update::Part {
        last: false,
        bytes: vec![0; live_wire::MAX_GROUP_BYTES],
    };
    assert_eq!(held.whole(3, full), Ok(None));
    for piece in before {
        assert_eq!(held.whole(4, piece.clone()), Ok(None));
        let bytes: usize = held.groups.values().map(Vec::len).sum();
        assert!(bytes <= live_wire::MAX_GROUP_BYTES);
    }
    assert_eq!(held.whole(3, last.clone()), Ok(None));
    let tick = preconf(&leader, 5, rooted(&walked()));
    assert_eq!(held.whole(3, tick), Ok(None));
    assert_eq!(held.whole(4, last.clone()), Ok(Some(update)));
}

#[test]
fn pieces_past_a_groups_size_or_of_no_update_are_refused() {
    let part = |last, bytes| Update::Part { last, bytes };
    let mut held = Pieces::default();
    assert!(held.whole(1, part(true, vec![9; 40])).is_err());
    let nested = abi::encode(&part(true, vec![1]));
    assert!(held.whole(1, part(true, nested)).is_err());
    let past = vec![0; live_wire::MAX_GROUP_BYTES + 1];
    assert!(held.whole(1, part(false, past)).is_err());
}

#[test]
fn a_room_no_node_leads_is_refused_with_the_reason_its_node_gave() {
    let failure = Failure {
        code: abi::BlobId::Sha256([3; 32]),
        by: vec![7; 32],
        height: 9,
        reason: unled::CODE_MISSING.into(),
        detail: "this network names no such blob".into(),
    };
    let unknown = wire::Error::new("unknown_track", "no one publishes this track");
    let told = said(unknown, &failure);
    assert_eq!(told.code, "unknown_track");
    assert_eq!(
        told.message,
        "no node can run this room (code_missing): this network names no such blob"
    );
}
