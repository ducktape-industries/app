//! `host.read_places` and `host.shown`: where the person has read each conversation to, as the centre
//! keeps it from each `host.shown` a view that draws a conversation tells, answered per program.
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
    let center = view.center().clone();
    let moved_here = {
        let mut center = center.lock();
        if super::super::notify::stale(view, &center) {
            return None;
        }
        center.shown(place)
    };
    if moved_here {
        view.intents.push(Intent::Notified);
        slot::watch(&mut moved(), &view.connection.chain).send_modify(|count| *count += 1);
    }
    Some(moved_here)
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    let program = match methods::WatchReadPlaces::decode_request(payload) {
        Ok(program) => program,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let center = view.center().clone();
    if super::super::notify::stale(view, &center.lock()) {
        return view.refuse(id, refusal::STALE_CONNECTION, super::super::notify::STALE);
    }
    let mut heard = slot::watch(&mut moved(), &view.connection.chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut sent = None;
        loop {
            let _seen = *heard.borrow_and_update();
            let (places, moves) = center.lock().places(&program, sent);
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
