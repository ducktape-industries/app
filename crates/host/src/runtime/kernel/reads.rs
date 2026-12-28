//! `host.read_places`, `host.notice_counts` and `host.shown`: where the person has read each
//! conversation to and how many of their notices linked into each show as new, per program; and
//! `host.reads_*`, by which one notifier of each network shares how far they read with their other
//! devices.
use tokio::sync::oneshot;

use super::node::{land_unasked, spawn_on};
use super::*;
use crate::runtime::notify::{self, NO_READER, reader_of};

type Moved = HashMap<String, tokio::sync::watch::Sender<u64>>;

fn moved() -> std::sync::MutexGuard<'static, Moved> {
    static MOVED: OnceLock<Mutex<Moved>> = OnceLock::new();
    MOVED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn told(view: &mut View, id: u64, payload: &[u8]) {
    match methods::TellShown::decode_request(payload) {
        Ok(place) => match keep(view, &place) {
            Some(_) => view.reply(id, Ok(methods::TellShown::encode_reply(&()))),
            None => view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE),
        },
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn keep(view: &mut View, place: &methods::ReadPlace) -> Option<bool> {
    if super::super::notify::stale(view) {
        return None;
    }
    let chain = view.connection.chain.clone();
    let read = super::super::notify::center().lock().shown(&chain, place);
    let Some(banners) = read else {
        return Some(false);
    };
    super::super::notify::conversation_read(view, &place.conversation, banners);
    view.intents.push(Intent::Notified);
    places_moved(&chain);
    Some(true)
}

pub(in crate::runtime) fn places_moved(chain: &str) {
    slot::watch(&mut moved(), chain).send_modify(|count| *count += 1);
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    let program = match methods::WatchReadPlaces::decode_request(payload) {
        Ok(program) => view.program_named(&program),
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if super::super::notify::stale(view) {
        return view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE);
    }
    let center = super::super::notify::center().clone();
    let chain = view.connection.chain.clone();
    let mut heard = slot::watch(&mut moved(), &chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut sent = None;
        loop {
            let _seen = *heard.borrow_and_update();
            let (places, moves) = center.lock().places(&chain, &program, sent);
            let first = sent.is_none();
            sent = Some(moves);
            let places = methods::ReadPlaces { places };
            let told = first || !places.places.is_empty();
            if told && !items.send(Ok(wire::encode(&places))).await {
                return;
            }
            if heard.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn count(view: &mut View, id: u64, payload: &[u8]) {
    let program = match methods::WatchNoticeCounts::decode_request(payload) {
        Ok(program) => view.program_named(&program),
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if super::super::notify::stale(view) {
        return view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE);
    }
    let center = super::super::notify::center().clone();
    let chain = view.connection.chain.clone();
    let mut heard = center.lock().heard();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut sent = None;
        loop {
            let _seen = *heard.borrow_and_update();
            let (counts, moves) = center.lock().counts(&chain, &program, sent);
            let first = sent.is_none();
            sent = Some(moves);
            let counts = methods::NoticeCounts { counts };
            let told = first || !counts.counts.is_empty();
            if told && !items.send(Ok(wire::encode(&counts))).await {
                return;
            }
            if heard.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn parts(view: &mut View, id: u64, payload: &[u8]) {
    let parts = match methods::WatchReadParts::decode_request(payload) {
        Ok(parts) => parts,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if super::super::notify::stale(view) {
        return view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE);
    }
    let center = super::super::notify::center().clone();
    let chain = view.connection.chain.clone();
    let mut heard = center.lock().heard();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut sent = None;
        loop {
            let _seen = *heard.borrow_and_update();
            let next = center.lock().read_parts(&chain, &parts);
            if sent.as_ref() != Some(&next) {
                let reply = methods::WatchReadParts::encode_reply(&next);
                if !items.send(Ok(reply)).await {
                    return;
                }
                sent = Some(next);
            }
            if heard.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn start(view: &mut View, id: u64, payload: &[u8]) {
    let starts = match methods::StartReadDisplay::decode_request(payload) {
        Ok(starts) => starts,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if super::super::notify::stale(view) {
        return view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE);
    }
    super::super::notify::center()
        .lock()
        .start_display(&view.connection.chain, starts);
    view.reply(id, Ok(methods::StartReadDisplay::encode_reply(&())));
}

/// The notifier that carries what the person read on one network.
struct Carrier {
    program: String,
    seat: oneshot::Sender<std::convert::Infallible>,
}

type Carriers = HashMap<String, Carrier>;

fn carriers() -> std::sync::MutexGuard<'static, Carriers> {
    static CARRIERS: OnceLock<Mutex<Carriers>> = OnceLock::new();
    CARRIERS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn take_seat(chain: &str, program: &str) -> oneshot::Receiver<std::convert::Infallible> {
    let (seat, held) = oneshot::channel();
    let program = program.to_owned();
    carriers().insert(chain.to_owned(), Carrier { program, seat });
    held
}

fn holds_seat(chain: &str, program: &str) -> bool {
    (carriers().get(chain))
        .is_some_and(|carrier| carrier.program == program && !carrier.seat.is_closed())
}

const NO_NOTIFIER: &str =
    "only a notifier running for the person here carries how far they read to their other devices";

const NOT_THE_CARRIER: &str =
    "only the notifier whose `host.reads_owed` stands carries how far the person read";

const ANOTHER_READER: &str = "this device keeps another account's reads by now";

fn reader_here(view: &mut View, id: u64) -> Option<(u64, String)> {
    if notify::stale(view) {
        view.refuse(id, refusal::STALE_CONNECTION, notify::STALE);
        return None;
    }
    let Some((reader, _)) = reader_of(view) else {
        view.refuse(id, refusal::NO_SESSION, NO_READER);
        return None;
    };
    Some((reader, view.connection.chain.clone()))
}

fn carried(view: &mut View, id: u64) -> Option<(u64, String)> {
    let here = view.instance == crate::runtime::notifier::INSTANCE;
    let carries = here && holds_seat(&view.connection.chain, view.program);
    if !carries {
        view.refuse(id, refusal::UNKNOWN_REQUEST, NOT_THE_CARRIER);
        return None;
    }
    reader_here(view, id)
}

pub(super) fn owed(view: &mut View, id: u64, payload: &[u8]) {
    if view.instance != crate::runtime::notifier::INSTANCE {
        return view.refuse(id, refusal::UNKNOWN_REQUEST, NO_NOTIFIER);
    }
    if let Err(error) = methods::WatchReadsOwed::decode_request(payload) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, error);
    }
    if let Some(reads) = reader_here(view, id) {
        carry(view, id, notify::center().clone(), reads);
    }
}

fn carry(view: &mut View, id: u64, center: notify::CenterHandle, (reader, chain): (u64, String)) {
    let mut seat = take_seat(&chain, view.program);
    let mut heard = center.lock().heard();
    let page = notifications_contract::PageRequest::default().limit() as usize;
    spawn_host_subscription(view, id, move |mut items| async move {
        let telling = super::seen::telling(&center, &chain, reader);
        let owing = async {
            let mut sent = None;
            loop {
                let _seen = *heard.borrow_and_update();
                let owed = center.lock().reads_owed(&chain, reader, page);
                let Some(owed) = owed else {
                    return items.last(wire::Error::new(refusal::NO_SESSION, ANOTHER_READER));
                };
                if sent.as_ref() != Some(&owed) {
                    let reply = methods::WatchReadsOwed::encode_reply(&owed);
                    if !items.send(Ok(reply)).await {
                        return;
                    }
                    sent = Some(owed);
                }
                tokio::select! {
                    _ = &mut seat => {
                        let taken = wire::Error::new(refusal::UNKNOWN_REQUEST, NOT_THE_CARRIER);
                        return items.last(taken);
                    }
                    moved = heard.changed() => {
                        if moved.is_err() {
                            return;
                        }
                    }
                }
            }
        };
        tokio::select! {
            () = owing => {}
            () = telling => {}
        }
    });
}

pub(super) fn taken(view: &mut View, id: u64, payload: &[u8]) {
    let Some((reader, chain)) = carried(view, id) else {
        return;
    };
    let taken = match methods::TakeReads::decode_request(payload) {
        Ok(taken) => taken,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if notify::reads_taken(view, reader, &taken).is_none() {
        return view.refuse(id, refusal::NO_SESSION, ANOTHER_READER);
    }
    places_moved(&chain);
    view.reply(id, Ok(methods::TakeReads::encode_reply(&())));
}

pub(super) fn tell(view: &mut View, id: u64, payload: &[u8]) {
    let Some((reader, chain)) = carried(view, id) else {
        return;
    };
    let marks = match methods::TellReads::decode_request(payload) {
        Ok(marks) => marks,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let center = notify::center().clone();
    let stage = "host_call.host.reads_told";
    spawn_on(view, id, stage, move |node| {
        Box::pin(async move {
            let landing =
                |op| async move { land_unasked(&node, notifications_contract::ROLE, op).await };
            let told = tell_record(&center, (&chain, reader), marks, landing).await?;
            Ok(methods::TellReads::encode_reply(&told))
        })
    });
}

async fn tell_record<Landing: Future<Output = Result<(), wire::Error>>>(
    center: &notify::CenterHandle,
    (chain, reader): (&str, u64),
    marks: Vec<methods::SealedMark>,
    land: impl FnOnce(Vec<u8>) -> Landing,
) -> Result<bool, wire::Error> {
    let owed = center.lock().still_owed(chain, reader, marks);
    let (after, owed) =
        owed.ok_or_else(|| wire::Error::new(refusal::NO_SESSION, ANOTHER_READER))?;
    if owed.is_empty() {
        return Ok(false);
    }
    let (marks, reads): (Vec<_>, Vec<_>) = (owed.into_iter())
        .map(|sealed| {
            let read = notifications_contract::SealedRead {
                place: sealed.place,
                sealed: sealed.sealed,
            };
            (sealed.mark, read)
        })
        .unzip();
    land(abi::encode(&notifications_contract::Op::Read {
        after,
        reads,
    }))
    .await?;
    center.lock().recorded(chain, reader, &marks);
    Ok(true)
}

pub(super) fn oldest(view: &mut View, id: u64, payload: &[u8]) {
    let item = match methods::SlotOldestUnread::decode_request(payload) {
        Ok(item) => item,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if super::super::notify::stale(view) {
        return view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE);
    }
    let link = super::super::notify::center()
        .lock()
        .oldest_unread(&view.connection.chain, &item);
    view.reply(id, Ok(methods::SlotOldestUnread::encode_reply(&link)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tokio::sync::oneshot::error::TryRecvError::Empty;

    const CHAIN: &str = "duckpond#725bcad1";

    fn answered(view: &View, id: u64) -> Result<methods::ReadsOwed, String> {
        item(view, id).map(|item| methods::WatchReadsOwed::decode_reply(&item).unwrap())
    }

    fn item(view: &View, id: u64) -> Result<Vec<u8>, String> {
        loop {
            let mut events = Vec::new();
            view.replies.drain_into(&mut events);
            let said = events.into_iter().find_map(|event| match event {
                wire::Event::Response { id: to, result, .. } if to == id => Some(result),
                _ => None,
            });
            match said {
                Some(Ok(item)) => return Ok(item),
                Some(Err(refusal)) => return Err(refusal.code),
                None => std::thread::yield_now(),
            }
        }
    }

    fn nothing_ruled() -> notify::Settings {
        notify::Settings {
            banners: true,
            in_front: false,
            other_network: notify::OpensIn::default(),
            views: Default::default(),
            unasked: None,
        }
    }

    #[test]
    fn a_conversations_banners_come_down_together_once_no_notice_of_it_is_unread() {
        const NET: &str = "pressed-net#0a0b0c0d";
        let mut view = crate::runtime::kernel::tests::view_written_as("acme/talk");
        view.connection.chain = NET.into();
        for seq in [4, 5] {
            let notice = methods::Notification {
                title: "m".into(),
                tag: format!("message/{seq}"),
                link: format!(
                    "duck://pressed-net-0a0b0c0d/@ducktape-industries/conversations/request-test/room/r1/{seq}"
                ),
                ..methods::Notification::default()
            };
            let mut center = notify::center().lock();
            center.post(NET, &nothing_ruled(), "request-test", "Talk", notice, 0);
        }
        let mut told_and_down = |read_to: u64, unseen: methods::Unseen| {
            let place = methods::ReadPlace {
                conversation: "request-test/room/r1".into(),
                read_to,
                unseen,
                ..methods::ReadPlace::default()
            };
            super::told(&mut view, 1, &methods::TellShown::encode_request(&place));
            let (tell, down) = std::sync::mpsc::channel();
            in_order("request-test@banners", move || tell.send(()).unwrap());
            down.recv().unwrap();
            let withdrawn = crate::contract::testing::banners_withdrawn();
            let here = withdrawn.into_iter().filter(|(chain, _)| chain == NET);
            here.map(|(_, tag)| tag).collect::<Vec<String>>()
        };
        assert!(told_and_down(5, methods::Unseen::through(5)).is_empty());
        let through_4 = methods::Unseen {
            timeline: methods::Spans::of(5, 5),
            ..methods::Unseen::default()
        };
        assert_eq!(told_and_down(5, through_4), ["request-test/message/4"]);
        let all = [
            "request-test/message/4",
            "request-test/message/5",
            "request-test/request-test/room/r1",
        ];
        assert_eq!(told_and_down(5, methods::Unseen::default()), all);
    }

    #[test]
    fn what_was_read_of_a_program_is_followed_by_the_id_its_code_was_written_as() {
        let mut view = crate::runtime::kernel::tests::view_written_as("acme/talk");
        view.connection.chain = "written-net#0a0b0c0d".into();
        let read = methods::ReadPlace {
            conversation: "request-test/room/r1".into(),
            read_to: 3,
            ..methods::ReadPlace::default()
        };
        let notice = methods::Notification {
            title: "m".into(),
            link: "duck://written-net-0a0b0c0d/@ducktape-industries/conversations/request-test/room/r1/4"
                .into(),
            ..methods::Notification::default()
        };
        {
            let mut center = notify::center().lock();
            center.shown(&view.connection.chain, &read);
            center.post(
                &view.connection.chain,
                &nothing_ruled(),
                "acme/bell",
                "Bell",
                notice,
                0,
            );
        }
        let asked = "acme/talk".to_owned();
        follow(
            &mut view,
            1,
            &methods::WatchReadPlaces::encode_request(&asked),
        );
        let places = methods::WatchReadPlaces::decode_reply(&item(&view, 1).unwrap()).unwrap();
        assert_eq!(places.places, [read]);
        count(
            &mut view,
            2,
            &methods::WatchNoticeCounts::encode_request(&asked),
        );
        let counts = methods::WatchNoticeCounts::decode_reply(&item(&view, 2).unwrap()).unwrap();
        let unread = methods::NoticeCount {
            conversation: "request-test/room/r1".into(),
            unread: 1,
        };
        assert_eq!(counts.counts, [unread]);
    }

    #[test]
    fn whichever_notifier_follows_what_is_owed_carries_it_and_a_later_one_takes_its_seat() {
        let center = notify::CenterHandle::of("reads-seat-net");
        center.lock().follow_reads("reads-seat-net", 7);
        let carrier = |program: &'static str| {
            let mut view = crate::runtime::kernel::tests::view();
            view.program = program;
            let reads = (7, "reads-seat-net".to_owned());
            carry(&mut view, 1, center.clone(), reads);
            view
        };
        let talk = carrier("acme/talk");
        assert_eq!(answered(&talk, 1), Ok(methods::ReadsOwed::default()));
        assert!(holds_seat("reads-seat-net", "acme/talk"));
        assert!(!holds_seat("reads-seat-net", "acme/mail"));
        assert!(!holds_seat("another-net", "acme/talk"));

        let mail = carrier("acme/mail");
        assert_eq!(answered(&mail, 1), Ok(methods::ReadsOwed::default()));
        let ended = Err(refusal::UNKNOWN_REQUEST.to_owned());
        assert_eq!(answered(&talk, 1), ended);
        assert!(!holds_seat("reads-seat-net", "acme/talk"));
        drop(talk);
        assert!(holds_seat("reads-seat-net", "acme/mail"));
    }

    #[test]
    fn a_seat_its_notifier_left_is_no_ones() {
        let seat = take_seat("reads-left-net", "acme/talk");
        assert!(holds_seat("reads-left-net", "acme/talk"));
        drop(seat);
        assert!(!holds_seat("reads-left-net", "acme/talk"));
    }

    #[test]
    fn a_pane_and_a_notifier_without_the_seat_carry_nothing() {
        let refused = |view: &mut View| match view.pending.pop() {
            Some(wire::Event::Response {
                result: Err(refusal),
                ..
            }) => refusal.code == refusal::UNKNOWN_REQUEST,
            _ => false,
        };
        let mut view = crate::runtime::kernel::tests::view();
        view.connection.chain = "reads-pane-net".into();
        let mut seat = take_seat("reads-pane-net", view.program);
        assert!(carried(&mut view, 1).is_none());
        assert!(refused(&mut view), "a pane of the program that holds it");
        owed(&mut view, 2, &[]);
        assert!(refused(&mut view));
        assert!(seat.try_recv().is_err_and(|held| held == Empty));

        view.instance = crate::runtime::notifier::INSTANCE;
        assert!(carried(&mut view, 3).is_none());
        assert!(!refused(&mut view), "refused for having no reader alone");
        view.program = "acl-programs";
        assert!(carried(&mut view, 4).is_none());
        assert!(refused(&mut view));
    }

    fn sealed(mark: methods::ReadMark, place: u8) -> methods::SealedMark {
        methods::SealedMark {
            mark,
            place: [place; 32],
            sealed: vec![place],
        }
    }

    fn room(read_to: u64) -> methods::ReadPlace {
        methods::ReadPlace {
            conversation: "chat/room/r1".into(),
            read_to,
            ..methods::ReadPlace::default()
        }
    }

    async fn told(
        center: &notify::CenterHandle,
        marks: Vec<methods::SealedMark>,
        answer: Result<(), wire::Error>,
    ) -> (Vec<notifications_contract::Op>, Result<bool, wire::Error>) {
        let written = RefCell::new(Vec::new());
        let land = |op: Vec<u8>| {
            written.borrow_mut().push(abi::decode(&op).unwrap());
            async move { answer }
        };
        let told = tell_record(center, (CHAIN, 7), marks, land).await;
        (written.into_inner(), told)
    }

    #[tokio::test]
    async fn only_what_the_person_read_here_and_the_record_lacks_is_written_into_it() {
        let center = notify::CenterHandle::of(CHAIN);
        center.lock().follow_reads(CHAIN, 7);
        center.lock().shown(CHAIN, &room(5));
        let read = sealed(methods::ReadMark::Conversation(room(5)), 1);
        let never = sealed(methods::ReadMark::Everything { through: 90 }, 2);
        let behind = sealed(methods::ReadMark::Conversation(room(4)), 1);

        let stale = wire::Error::new("stale", "take the newer one in first");
        let (_, refused) = told(&center, vec![read.clone()], Err(stale.clone())).await;
        assert_eq!(refused, Err(stale));

        let marks = vec![read.clone(), never.clone(), behind];
        let (written, answered) = told(&center, marks, Ok(())).await;
        assert_eq!(answered, Ok(true), "a refused read is still owed");
        let row = notifications_contract::SealedRead {
            place: read.place,
            sealed: read.sealed.clone(),
        };
        let op = notifications_contract::Op::Read {
            after: 0,
            reads: vec![row],
        };
        assert_eq!(written, [op]);

        let (written, answered) = told(&center, vec![read, never], Ok(())).await;
        assert_eq!((written, answered), (Vec::new(), Ok(false)));
    }
}
