//! `host.read_places`, `host.notice_counts` and `host.shown`: where the person has read each
//! conversation to and how many of their notices linked into each are unread, per program; a
//! `host.shown` that moves a conversation's read place takes its alert down on every device.
use super::*;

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
    let moved_here = super::super::notify::center().lock().shown(&chain, place);
    if moved_here {
        super::super::notify::conversation_read(view, &place.conversation);
        view.intents.push(Intent::Notified);
        slot::watch(&mut moved(), &chain).send_modify(|count| *count += 1);
    }
    Some(moved_here)
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    let program = match methods::WatchReadPlaces::decode_request(payload) {
        Ok(program) => program,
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
            if told && !items.send(Ok(methods::encode(&places))).await {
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
        Ok(program) => program,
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
            if told && !items.send(Ok(methods::encode(&counts))).await {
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
