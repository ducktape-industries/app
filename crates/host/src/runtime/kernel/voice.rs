//! `voice.*` (open, answer, seal, accept, send, mute, output, farewell): a view's call
//! (`ducktape_voice_call`, on a thread of its own) on the app's one voice I/O: the microphone, or a
//! lent room (`voice_room.rs`), as Opus into it, its audio on the speaker. Dropping it hangs up.
use std::collections::HashMap;
use std::sync::mpsc::{self as sync_mpsc, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ducktape_av::codec::AudioEncoder;
use ducktape_av::{Status, voice};
use ducktape_voice_call::{Call, Heard, Played, Refused};
use tokio::sync::mpsc;

use super::node::{spawn_host_subscription, spawn_reply};
use super::voice_items::CallPath;
use super::*;

pub(super) const VOICE_BITRATE: u32 = 24_000;
const MIC_WAIT: Duration = Duration::from_millis(100);

pub(super) enum Mic {
    Connected,
    Muted(bool),
    Ended,
}

struct Held {
    call: Call,
    mic: sync_mpsc::Sender<Mic>,
    offer: String,
    pending: Option<delivery::Pending>,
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
    fn live(&mut self, call: u64) -> Option<&mut Held> {
        self.0.retain(|_, held| !held.call.ended());
        self.0.get_mut(&call)
    }
}

pub(super) type Speaks = Box<
    dyn FnOnce(
            Call,
            Arc<OnceLock<voice::Voice>>,
            sync_mpsc::Receiver<Mic>,
            mpsc::UnboundedSender<methods::VoiceItem>,
        ) + Send,
>;

pub(super) struct Hears {
    pub(super) speaks: Speaks,
    pub(super) lent: Option<super::voice_room::Lent>,
    pub(super) room: Option<super::voice_room::Hearing>,
}

pub(super) fn open(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceOpen>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let devices = (ask.input, ask.output);
    let speaks: Speaks = Box::new(move |call, speaker, changes, trouble| {
        microphone(devices, call, speaker, changes, trouble)
    });
    let hears = || {
        Ok(Hears {
            speaks,
            lent: None,
            room: None,
        })
    };
    begin(view, id, ask.call, ask.channel, hears);
}

pub(super) fn begin(
    view: &mut View,
    id: u64,
    number: u64,
    channel: String,
    hears: impl FnOnce() -> Result<Hears, String>,
) {
    if view.voice_calls.live(number).is_some() {
        let open = format!("this view has call {number} open already");
        return view.refuse(id, refusal::MALFORMED_REQUEST, open);
    }
    let Hears {
        speaks,
        mut lent,
        room,
    } = match hears() {
        Ok(hears) => hears,
        Err(why) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    let speaker: Arc<OnceLock<voice::Voice>> = Arc::default();
    let playing = speaker.clone();
    let played: Played = Box::new(move |seq, packet| {
        if let Some(lent) = &mut lent {
            lent.play(&packet);
        }
        if let Some(voice) = playing.get() {
            voice.push(seq, packet);
        }
    });
    let (offer, call, mut told) = match ducktape_voice_call::start(channel, played) {
        Ok(started) => started,
        Err(error) => return failed(view, id, room, error),
    };
    let (mic, changes) = sync_mpsc::channel();
    let (queued, mut queue) = mpsc::unbounded_channel();
    let trouble = queued.clone();
    let speaking = call.clone();
    let spawned = std::thread::Builder::new()
        .name("voice-mic".into())
        .spawn(move || speaks(speaking, speaker, changes, trouble));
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
        },
    );
    let mut path = CallPath::of(&view.listing.wire);
    let (mut ends, watch) = room.map(super::voice_room::Hearing::split).unzip();
    let heard = queued.clone();
    spawn_host_subscription(view, id, move |mut items| async move {
        let _ending = ending;
        let watching = async move {
            if let Some(watch) = watch {
                watch.run(heard).await;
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
            if !items.send(Ok(methods::encode(&offered))).await {
                return;
            }
            while let Some(item) = queue.recv().await {
                if let (methods::VoiceItem::Closed { reason }, Some(ends)) = (&item, &mut ends) {
                    ends.closed(reason);
                }
                let closed = matches!(item, methods::VoiceItem::Closed { .. });
                let bytes = Ok(methods::encode(&item));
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
        }
    });
}

fn failed(view: &mut View, id: u64, room: Option<super::voice_room::Hearing>, error: String) {
    if let Some(mut room) = room {
        room.closed(&error);
    }
    view.refuse(id, refusal::HOST_FAULT, error);
}

pub(super) fn answer(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceAnswer>(payload) {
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
    spawn_reply(view, id, async move { replied(call.answer(ask.sdp).await) });
}

pub(super) fn seal(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceSeal>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(held) = view.voice_calls.live(ask.call) else {
        return no_call(view, id, ask.call);
    };
    let sealed = super::voice_seal::sealed(&ask.node, &ask.program, &held.offer);
    let answer = sealed.map(|(offer, pending)| {
        let to = pending.recipient().to_vec();
        held.pending = Some(pending);
        methods::encode(&methods::VoiceSealed { offer, to })
    });
    view.reply(id, answer.map_err(malformed));
}

pub(super) fn accept(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceAccept>(payload) {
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
    let ask = match methods::decode::<methods::VoiceSend>(payload) {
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
    let ask = match methods::decode::<methods::VoiceMute>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|held| held.mic.send(Mic::Muted(ask.muted)).is_ok());
    match handed {
        true => view.reply(id, Ok(Vec::new())),
        false => no_call(view, id, ask.call),
    }
}

pub(super) fn output(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceOutput>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if view.voice_calls.live(ask.call).is_none() {
        return no_call(view, id, ask.call);
    }
    let (routed, moved) = tokio::sync::oneshot::channel();
    voice::route_output(ask.output, move |result| {
        let _ = routed.send(result);
    });
    spawn_reply(view, id, async move {
        match moved.await {
            Ok(Ok(())) => Ok(Vec::new()),
            Ok(Err(status)) => Err(host_fault(speaker_trouble(status))),
            Err(_) => Err(host_fault(
                "the call's audio stopped before its speaker moved",
            )),
        }
    });
}

fn speaker_trouble(status: Status) -> String {
    match status {
        Status::NoDevice => "That speaker isn't there now.".to_owned(),
        Status::Gone(why) | Status::Failed(why) => why,
        _ => "The speaker didn't open.".to_owned(),
    }
}

pub(super) fn farewell(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceFarewell>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|held| held.call.farewell(ask.event));
    match handed {
        true => view.reply(id, Ok(Vec::new())),
        false => no_call(view, id, ask.call),
    }
}

fn replied(result: Result<(), Refused>) -> Answer {
    match result {
        Ok(()) => Ok(Vec::new()),
        Err(Refused::Malformed(why)) => Err(malformed(why)),
        Err(Refused::Fault(why)) => Err(host_fault(why)),
    }
}

fn no_call(view: &mut View, id: u64, call: u64) {
    let closed = format!("this view has no call {call} open");
    view.refuse(id, refusal::MALFORMED_REQUEST, closed);
}

fn microphone(
    (input, output): (Option<String>, Option<String>),
    call: Call,
    speaker: Arc<OnceLock<voice::Voice>>,
    changes: sync_mpsc::Receiver<Mic>,
    trouble: mpsc::UnboundedSender<methods::VoiceItem>,
) {
    voice::select_devices(input, output);
    let io = voice::hold();
    if let Ok(voice) = io.voice() {
        let _ = speaker.set(voice);
    }
    let mut encoder = AudioEncoder::new(VOICE_BITRATE).ok();
    let (mut connected, mut muted, mut told) = (false, false, false);
    let mut capture: Option<voice::Capture> = None;
    loop {
        let change = match capture {
            None => changes.recv().map(Some).map_err(|_| ()),
            Some(_) => match changes.try_recv() {
                Ok(change) => Ok(Some(change)),
                Err(TryRecvError::Empty) => Ok(None),
                Err(TryRecvError::Disconnected) => Err(()),
            },
        };
        match change {
            Err(()) | Ok(Some(Mic::Ended)) => return,
            Ok(Some(Mic::Connected)) => connected = true,
            Ok(Some(Mic::Muted(now))) => muted = now,
            Ok(None) => {}
        }
        let wanted = connected && !muted;
        match (wanted, capture.is_some()) {
            (true, false) => capture = Some(io.capture()),
            (false, true) => capture = None,
            _ => {}
        }
        let Some(held) = &capture else {
            continue;
        };
        match held.recv_timeout(MIC_WAIT) {
            Some(frame) => {
                let packet = encoder
                    .as_mut()
                    .and_then(|encoder| encoder.encode(&frame).ok());
                let spoken = packet.is_none_or(|packet| call.speak(packet));
                if !spoken {
                    return;
                }
            }
            None => {
                if call.ended() {
                    return;
                }
                let problem = microphone_trouble(io.status().0);
                if let (Some(problem), false) = (problem, told) {
                    told = true;
                    let _ = trouble.send(methods::VoiceItem::Microphone { problem });
                }
            }
        }
    }
}

fn microphone_trouble(status: Status) -> Option<String> {
    let said = |why: &str| -> String {
        why.chars()
            .filter(crate::runtime::plain)
            .take(200)
            .collect()
    };
    Some(match status {
        Status::Starting | Status::Live => return None,
        Status::Denied => "The system refused the microphone.".into(),
        Status::Busy => "Another app is using the microphone.".into(),
        Status::NoDevice => "No microphone found.".into(),
        Status::Gone(why) => said(&why),
        Status::Failed(why) => said(&why),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        };
        view.voice_calls.0.insert(1, held);
        let muting = methods::VoiceMute {
            call: 1,
            muted: true,
        };
        mute(&mut view, 7, &methods::encode(&muting));
        assert!(matches!(changes.try_recv(), Ok(Mic::Muted(true))));
        let unknown = methods::VoiceMute {
            call: 2,
            muted: true,
        };
        mute(&mut view, 8, &methods::encode(&unknown));
        assert!(changes.try_recv().is_err());
    }

    #[test]
    fn a_sealed_offer_keeps_the_calls_one_time_key_until_its_answer_takes_it() {
        let mut view = crate::runtime::kernel::tests::view();
        let (offer, call, _told) =
            ducktape_voice_call::start("oai-events".into(), Box::new(|_, _| {})).unwrap();
        let (mic, _changes) = sync_mpsc::channel();
        let held = Held {
            call,
            mic,
            offer,
            pending: None,
        };
        view.voice_calls.0.insert(1, held);
        let node = ed25519_dalek::SigningKey::from_bytes(&[7; 32])
            .verifying_key()
            .to_bytes()
            .to_vec();
        let sealing = methods::VoiceSeal {
            call: 1,
            node,
            program: "speech".into(),
        };
        seal(&mut view, 7, &methods::encode(&sealing));
        assert!(
            view.voice_calls
                .live(1)
                .is_some_and(|held| held.pending.is_some())
        );
        let answering = methods::VoiceAccept {
            call: 1,
            sealed: b"not sealed".to_vec(),
        };
        accept(&mut view, 8, &methods::encode(&answering));
        assert!(
            view.voice_calls
                .live(1)
                .is_some_and(|held| held.pending.is_none())
        );
    }

    #[test]
    fn the_microphone_hears_the_call_end_when_its_subscription_goes() {
        let (mic, changes) = sync_mpsc::channel();
        drop(Ending(mic));
        assert!(matches!(changes.try_recv(), Ok(Mic::Ended)));
    }

    #[test]
    fn a_microphone_the_system_refused_is_told_and_a_live_one_is_not() {
        assert_eq!(microphone_trouble(Status::Live), None);
        assert_eq!(
            microphone_trouble(Status::Denied).as_deref(),
            Some("The system refused the microphone.")
        );
    }
}
