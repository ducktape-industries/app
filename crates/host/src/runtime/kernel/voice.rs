//! `voice.*` (open, seal, accept, send, mute, output, farewell): a view's call
//! (`ducktape_voice_call`, on a thread of its own) on the app's one voice I/O: the microphone, or a
//! lent room (`voice_room.rs`), as Opus into it, its audio on the speaker. Dropping it hangs up.
use std::collections::HashMap;
use std::sync::mpsc as sync_mpsc;

use ducktape_av::choice::Named;
use ducktape_av::codec::{AudioEncoder, FRAME};
use ducktape_av::{Status, voice};
use ducktape_locale::Tongue;
use ducktape_voice_call::{Call, Heard, Played, Refused};
use tokio::sync::mpsc;

use super::node::{spawn_host_subscription, spawn_reply};
use super::voice_items::{CallPath, HearsThePerson, Worded, microphone_item, speaker_item};
use super::*;
use crate::runtime::devices::{Asker, Device, not_allowed, taken_back};

pub(super) const VOICE_BITRATE: u32 = 24_000;

/// What the thread that speaks a call is told.
pub(super) enum Mic {
    Connected,
    Allowed(bool),
    Muted(bool),
    Ended,
    Frame(Box<[f32; FRAME]>),
    Microphone(Status),
}

struct Held {
    call: Call,
    mic: sync_mpsc::Sender<Mic>,
    offer: String,
    pending: Option<delivery::Pending>,
    hears_the_person: Option<HearsThePerson>,
}

struct Ending(sync_mpsc::Sender<Mic>);

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.0.send(Mic::Ended);
    }
}

#[derive(Default)]
pub(in crate::runtime) struct Calls(HashMap<u64, Held>);

impl Calls {
    pub(in crate::runtime) fn on(&mut self) -> bool {
        self.0.retain(|_, held| !held.call.ended());
        !self.0.is_empty()
    }

    pub(in crate::runtime) fn hear_the_person(&mut self) -> bool {
        let hears = |held: &Held| {
            held.hears_the_person
                .as_ref()
                .is_some_and(HearsThePerson::now)
        };
        self.on() && self.0.values().any(hears)
    }

    fn live(&mut self, call: u64) -> Option<&mut Held> {
        self.0.retain(|_, held| !held.call.ended());
        self.0.get_mut(&call)
    }
}

pub(super) type Speaks = Box<
    dyn FnOnce(Call, sync_mpsc::Receiver<Mic>, mpsc::UnboundedSender<methods::VoiceItem>) + Send,
>;

pub(super) struct Hears {
    pub(super) io: voice::Held,
    pub(super) speaks: Speaks,
    pub(super) asks: Option<Asker>,
    pub(super) lent: Option<super::voice_room::Lent>,
    pub(super) room: Option<super::voice_room::Hearing>,
    pub(super) hears_the_person: Option<HearsThePerson>,
}

pub(super) fn open(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceOpen>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let pick = Named::default().opened(&ask.input, &ask.output);
    let t = view.tongue();
    let asker = Asker::new(&view.connection.chain, view.program, view.instance);
    let hears_the_person = HearsThePerson::of(view);
    let hears = |mic: &sync_mpsc::Sender<Mic>| {
        let io = voice::hold(pick);
        let (speaks_into, captures) = (io.clone(), mic.clone());
        let hears = hears_the_person.clone();
        let speaks: Speaks = Box::new(move |call, changes, trouble| {
            microphone(
                &speaks_into,
                &captures,
                &call,
                &changes,
                &trouble,
                &hears,
                t,
            )
        });
        Ok(Hears {
            io,
            speaks,
            asks: Some(asker),
            lent: None,
            room: None,
            hears_the_person: Some(hears_the_person),
        })
    };
    begin(view, id, ask.call, ask.channel, hears);
}

pub(super) fn begin(
    view: &mut View,
    id: u64,
    number: u64,
    channel: String,
    hears: impl FnOnce(&sync_mpsc::Sender<Mic>) -> Result<Hears, String>,
) {
    if view.voice_calls.live(number).is_some() {
        let open = format!("this view has call {number} open already");
        return view.refuse(id, refusal::MALFORMED_REQUEST, open);
    }
    let (mic, changes) = sync_mpsc::channel();
    let Hears {
        io,
        speaks,
        asks,
        mut lent,
        room,
        hears_the_person,
    } = match hears(&mic) {
        Ok(hears) => hears,
        Err(why) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    let (queued, mut queue) = mpsc::unbounded_channel();
    let speaker = queued.clone();
    let t = view.tongue();
    let voice = io.voice(move |played| {
        if let Some(item) = speaker_item(played, t) {
            let _ = speaker.send(item);
        }
    });
    let voice = match voice {
        Ok(voice) => voice,
        Err(error) => return failed(view, id, room, error),
    };
    let played: Played = Box::new(move |seq, packet| {
        if let Some(lent) = &mut lent {
            lent.play(&packet);
        }
        voice.push(seq, packet);
    });
    let (offer, call, mut told) = match ducktape_voice_call::start(channel, played) {
        Ok(started) => started,
        Err(error) => return failed(view, id, room, error),
    };
    let trouble = queued.clone();
    let speaking = call.clone();
    let spawned = std::thread::Builder::new()
        .name("voice-mic".into())
        .spawn(move || speaks(speaking, changes, trouble));
    if let Err(error) = spawned {
        return failed(view, id, room, error.to_string());
    }
    let ending = Ending(mic.clone());
    view.voice_calls.0.insert(
        number,
        Held {
            call,
            mic: mic.clone(),
            offer: offer.clone(),
            pending: None,
            hears_the_person,
        },
    );
    let mut path = CallPath::of(&view.listing.wire);
    let mut worded = Worded::of(&view.listing.wire);
    let (mut ends, watch) = room.map(super::voice_room::Hearing::split).unzip();
    let heard = queued.clone();
    let (allowing, refused) = (mic.clone(), queued.clone());
    spawn_host_subscription(view, id, move |mut items| async move {
        let _ending = ending;
        let watching = async move {
            if let Some(watch) = watch {
                watch.run(heard).await;
            }
            std::future::pending::<()>().await
        };
        let permitting = async move {
            if let Some(asker) = asks {
                microphone_allowed(asker, allowing, refused, t).await;
            }
            std::future::pending::<()>().await
        };
        let forwarding = async move {
            while let Some(heard) = told.recv().await {
                if heard == Heard::Connected {
                    let _ = mic.send(Mic::Connected);
                }
                let Some(item) = path.told(heard) else {
                    continue;
                };
                if queued.send(item).is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await
        };
        let delivering = async move {
            let offered = methods::VoiceItem::Offer { sdp: offer };
            if !items.send(Ok(wire::encode(&offered))).await {
                return;
            }
            while let Some(item) = queue.recv().await {
                if let (methods::VoiceItem::Closed { reason }, Some(ends)) = (&item, &mut ends) {
                    ends.closed(reason);
                }
                let closed = matches!(item, methods::VoiceItem::Closed { .. });
                let Some(item) = worded.told(item) else {
                    continue;
                };
                let bytes = Ok(wire::encode(&item));
                if closed {
                    return items.end(bytes);
                }
                if !items.send(bytes).await {
                    return;
                }
            }
        };
        tokio::select! {
            () = delivering => {}
            () = forwarding => {}
            () = watching => {}
            () = permitting => {}
        }
    });
}

fn failed(view: &mut View, id: u64, room: Option<super::voice_room::Hearing>, error: String) {
    if let Some(mut room) = room {
        room.closed(&error);
    }
    view.refuse(id, refusal::HOST_FAULT, error);
}

pub(super) fn seal(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceSeal>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let program = view.program_named(&ask.program);
    let Some(held) = view.voice_calls.live(ask.call) else {
        return no_call(view, id, ask.call);
    };
    let sealed = super::voice_seal::sealed(&ask.node, &program, &held.offer);
    let answer = sealed.map(|(offer, pending)| {
        let to = pending.recipient().to_vec();
        held.pending = Some(pending);
        wire::encode(&methods::VoiceSealed { offer, to })
    });
    view.reply(id, answer.map_err(malformed));
}

pub(super) fn accept(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceAccept>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(held) = view.voice_calls.live(ask.call) else {
        return no_call(view, id, ask.call);
    };
    let call = held.call.clone();
    let opened = match held.pending.take() {
        Some(pending) => super::voice_seal::opened(pending, &ask.sealed),
        None => Err(format!("call {}'s offer was not sealed", ask.call)),
    };
    match opened {
        Ok(sdp) => spawn_reply(view, id, async move { replied(call.answer(sdp).await) }),
        Err(why) => view.refuse(id, refusal::MALFORMED_REQUEST, why),
    }
}

pub(super) fn send(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceSend>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(call) = view
        .voice_calls
        .live(ask.call)
        .map(|held| held.call.clone())
    else {
        return no_call(view, id, ask.call);
    };
    spawn_reply(view, id, async move { replied(call.send(ask.event).await) });
}

pub(super) fn mute(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceMute>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|held| held.mic.send(Mic::Muted(ask.muted)).is_ok());
    match handed {
        true => view.done(id),
        false => no_call(view, id, ask.call),
    }
}

pub(super) fn output(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceOutput>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if view.voice_calls.live(ask.call).is_none() {
        return no_call(view, id, ask.call);
    }
    super::voice_items::move_speaker(view, id, ask.output);
}

pub(super) fn farewell(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceFarewell>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|held| held.call.farewell(ask.event));
    match handed {
        true => view.done(id),
        false => no_call(view, id, ask.call),
    }
}

fn replied(result: Result<(), Refused>) -> Answer {
    match result {
        Ok(()) => done(),
        Err(Refused::Malformed(why)) => Err(malformed(why)),
        Err(Refused::Fault(why)) => Err(host_fault(why)),
    }
}

fn no_call(view: &mut View, id: u64, call: u64) {
    let closed = format!("this view has no call {call} open");
    view.refuse(id, refusal::MALFORMED_REQUEST, closed);
}

async fn microphone_allowed(
    asker: Asker,
    mic: sync_mpsc::Sender<Mic>,
    trouble: mpsc::UnboundedSender<methods::VoiceItem>,
    t: Tongue,
) {
    let allowed = asker.ask(&[Device::Microphone].into()).await;
    if allowed {
        let _ = mic.send(Mic::Allowed(true));
        asker.taken_back(Device::Microphone).await;
        let _ = mic.send(Mic::Allowed(false));
    }
    let why = match allowed {
        true => taken_back(Device::Microphone),
        false => not_allowed(Device::Microphone),
    };
    let problem = why.said(t).to_string();
    let _ = trouble.send(methods::VoiceItem::Microphone { problem });
}

fn microphone(
    io: &voice::Held,
    captures: &sync_mpsc::Sender<Mic>,
    call: &Call,
    changes: &sync_mpsc::Receiver<Mic>,
    trouble: &mpsc::UnboundedSender<methods::VoiceItem>,
    hears: &HearsThePerson,
    t: Tongue,
) {
    let mut encoder = AudioEncoder::new(VOICE_BITRATE).ok();
    let (mut connected, mut allowed, mut muted) = (false, false, false);
    let mut is_live = false;
    let mut capture: Option<voice::Capture> = None;
    while let Ok(change) = changes.recv() {
        match change {
            Mic::Ended => break,
            Mic::Connected => connected = true,
            Mic::Allowed(now) => allowed = now,
            Mic::Muted(now) => muted = now,
            Mic::Microphone(status) => {
                is_live = status == Status::Live;
                if let Some(item) = microphone_item(status, t) {
                    let _ = trouble.send(item);
                }
            }
            Mic::Frame(frame) => {
                let heard = capture.is_some();
                let packet = encoder
                    .as_mut()
                    .filter(|_| heard)
                    .and_then(|encoder| encoder.encode(&frame).ok());
                let over = packet.is_some_and(|packet| !call.speak(packet));
                if over {
                    break;
                }
            }
        }
        let wanted = connected && allowed && !muted;
        match (wanted, capture.is_some()) {
            (true, false) => capture = Some(captured(io, captures.clone())),
            (false, true) => (capture, is_live) = (None, false),
            _ => {}
        }
        hears.is(capture.is_some() && is_live);
    }
    drop(capture);
    hears.is(false);
}

fn captured(io: &voice::Held, mic: sync_mpsc::Sender<Mic>) -> voice::Capture {
    io.capture(move |heard| {
        let _ = mic.send(match heard {
            voice::Captured::Frame(frame, _) => Mic::Frame(Box::new(*frame)),
            voice::Captured::Status(status, _) => Mic::Microphone(status),
        });
    })
}

#[cfg(test)]
#[must_use]
pub(in crate::runtime) fn call_for_test(view: &mut View) -> mpsc::UnboundedReceiver<Heard> {
    call_that_hears_for_test(view).0
}

#[cfg(test)]
#[must_use]
pub(in crate::runtime) fn call_that_hears_for_test(
    view: &mut View,
) -> (mpsc::UnboundedReceiver<Heard>, HearsThePerson) {
    let (offer, call, told) =
        ducktape_voice_call::start("oai-events".into(), Box::new(|_, _| {})).unwrap();
    let hears = HearsThePerson::of(view);
    let held = Held {
        call,
        mic: sync_mpsc::channel().0,
        offer,
        pending: None,
        hears_the_person: Some(hears.clone()),
    };
    view.voice_calls.0.insert(1, held);
    (told, hears)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_is_in_a_voice_call_while_it_holds_one() {
        let mut view = crate::runtime::kernel::tests::view();
        assert!(!view.in_a_voice_call());
        let _told = call_for_test(&mut view);
        assert!(view.in_a_voice_call());
        view.voice_calls.0.clear();
        assert!(!view.in_a_voice_call());
    }

    #[test]
    fn a_mute_reaches_the_microphone_at_once_whatever_the_view_has_not_taken_yet() {
        let mut view = crate::runtime::kernel::tests::view();
        let (_offer, call, _told) =
            ducktape_voice_call::start("oai-events".into(), Box::new(|_, _| {})).unwrap();
        let (mic, changes) = sync_mpsc::channel();
        let held = Held {
            call,
            mic,
            offer: String::new(),
            pending: None,
            hears_the_person: None,
        };
        view.voice_calls.0.insert(1, held);
        let muting = methods::VoiceMute {
            call: 1,
            muted: true,
        };
        mute(&mut view, 7, &wire::encode(&muting));
        assert!(matches!(changes.try_recv(), Ok(Mic::Muted(true))));
        let unknown = methods::VoiceMute {
            call: 2,
            muted: true,
        };
        mute(&mut view, 8, &wire::encode(&unknown));
        assert!(changes.try_recv().is_err());
    }

    #[test]
    fn an_offer_is_sealed_for_the_program_its_id_names_with_a_key_its_answer_alone_takes() {
        let mut view = crate::runtime::kernel::tests::view_written_as("acme/speech");
        let (offer, call, _told) =
            ducktape_voice_call::start("oai-events".into(), Box::new(|_, _| {})).unwrap();
        let (mic, _changes) = sync_mpsc::channel();
        let held = Held {
            call,
            mic,
            offer,
            pending: None,
            hears_the_person: None,
        };
        view.voice_calls.0.insert(1, held);
        let node = ed25519_dalek::SigningKey::from_bytes(&[7; 32])
            .verifying_key()
            .to_bytes()
            .to_vec();
        let sealing = methods::VoiceSeal {
            call: 1,
            node,
            program: "acme/speech".into(),
        };
        seal(&mut view, 7, &wire::encode(&sealing));
        let Some(wire::Event::Response {
            result: Ok(said), ..
        }) = view.pending.pop()
        else {
            panic!("the offer is not sealed");
        };
        let said: methods::VoiceSealed = wire::decode(&said).unwrap();
        let plain = delivery::open_as_node(&[7; 32], &said.offer).unwrap();
        let (program, _): (String, Vec<u8>) = abi::decode(&plain).unwrap();
        assert_eq!(program, view.program);
        assert!(
            view.voice_calls
                .live(1)
                .is_some_and(|held| held.pending.is_some())
        );
        let answering = methods::VoiceAccept {
            call: 1,
            sealed: b"not sealed".to_vec(),
        };
        accept(&mut view, 8, &wire::encode(&answering));
        assert!(
            view.voice_calls
                .live(1)
                .is_some_and(|held| held.pending.is_none())
        );
    }

    #[test]
    fn a_call_hears_the_microphone_only_while_the_person_allows_it() {
        use futures::FutureExt as _;
        let asker = Asker::new("net#1", "speech", 1);
        let (mic, changes) = sync_mpsc::channel();
        let (trouble, mut troubles) = mpsc::unbounded_channel();
        let mut permitting = Box::pin(microphone_allowed(
            asker.clone(),
            mic,
            trouble,
            Tongue::ENGLISH,
        ));
        assert_eq!(permitting.as_mut().now_or_never(), None);
        assert!(changes.try_recv().is_err(), "no word before the person's");
        let (id, _) = crate::runtime::consent::front().expect("the person is asked");
        crate::runtime::consent::answer(id, true);
        assert_eq!(permitting.as_mut().now_or_never(), None);
        assert!(matches!(changes.try_recv(), Ok(Mic::Allowed(true))));
        crate::runtime::devices::grants().remove(asker.view());
        assert_eq!(permitting.now_or_never(), Some(()));
        assert!(matches!(changes.try_recv(), Ok(Mic::Allowed(false))));
        let problem = taken_back(Device::Microphone).english().to_string();
        assert_eq!(
            troubles.try_recv(),
            Ok(methods::VoiceItem::Microphone { problem })
        );
    }

    #[test]
    fn the_microphone_hears_the_call_end_when_its_subscription_goes() {
        let (mic, changes) = sync_mpsc::channel();
        drop(Ending(mic));
        assert!(matches!(changes.try_recv(), Ok(Mic::Ended)));
    }
}
