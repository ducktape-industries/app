//! `voice.*` (open, seal, accept, send, mute, output, farewell) in a browser: a view's call on the
//! page's own WebRTC (`ducktape_voice_call`'s web call) and the app's one voice I/O. The call
//! lives in `voice.open`'s task, the view holding what it is asked; dropping it hangs up.
use std::collections::HashMap;

use ducktape_av::choice::Named;
use ducktape_av::{Status, voice};
use ducktape_locale::{Phrase, Tongue};
use ducktape_voice_call::{Call, Heard, Refused, Stream};
use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};

use super::node::{spawn_host_subscription, spawn_reply};
use super::voice_items::{CallPath, HearsThePerson, Worded, microphone_item, speaker_item};
use super::*;
use crate::runtime::devices::{Asker, Device, not_allowed, taken_back};

enum Command {
    Seal(
        Vec<u8>,
        String,
        oneshot::Sender<Result<methods::VoiceSealed, String>>,
    ),
    Accept(Vec<u8>, oneshot::Sender<Result<(), Refused>>),
    Send(String, oneshot::Sender<Result<(), Refused>>),
    Mute(bool),
    Farewell(String),
}

enum Event {
    Heard(Heard),
    Asked(Command),
    Allowed(bool),
    TakenBack,
    Played(Stream),
    Microphone(Status),
    Speaker(methods::VoiceItem),
}

type News = mpsc::UnboundedSender<Event>;

struct Sound {
    io: voice::Held,
    news: News,
    connected: bool,
    allowed: bool,
    muted: bool,
    capture: Option<voice::Capture>,
    is_live: bool,
    hears: HearsThePerson,
    _voice: Option<voice::Voice>,
    t: Tongue,
}

impl Sound {
    fn speaks(&mut self, call: &Call) {
        let wanted = self.connected && self.allowed && !self.muted;
        if wanted == self.capture.is_some() {
            return;
        }
        self.capture = wanted.then(|| {
            let news = self.news.clone();
            self.io.capture(move |heard| {
                if let voice::Captured::Status(status, _) = heard {
                    let _ = news.unbounded_send(Event::Microphone(status));
                }
            })
        });
        self.is_live = false;
        self.tells();
        self.sends(call);
    }

    fn microphone_is(&mut self, status: &Status) {
        self.is_live = *status == Status::Live;
        self.tells();
    }

    fn tells(&self) {
        self.hears.is(self.capture.is_some() && self.is_live);
    }

    fn sends(&self, call: &Call) {
        let track = self.capture.as_ref().and_then(|_| self.io.track());
        call.speak(track.as_ref());
    }

    fn plays(&mut self, stream: &Stream) -> Option<methods::VoiceItem> {
        let (news, t) = (self.news.clone(), self.t);
        let voice = self.io.voice_of(stream, move |played| {
            if let Some(item) = speaker_item(played, t) {
                let _ = news.unbounded_send(Event::Speaker(item));
            }
        });
        let (voice, trouble) = match voice {
            Ok(voice) => (Some(voice), None),
            Err(why) => (None, speaker_item(voice::Played::Undecoded(why), t)),
        };
        self._voice = voice;
        trouble
    }
}

struct Held {
    asks: mpsc::UnboundedSender<Command>,
    hears_the_person: HearsThePerson,
}

#[derive(Default)]
pub(in crate::runtime) struct Calls(HashMap<u64, Held>);

impl Calls {
    pub(in crate::runtime) fn on(&mut self) -> bool {
        self.0.retain(|_, held| !held.asks.is_closed());
        !self.0.is_empty()
    }

    pub(in crate::runtime) fn hear_the_person(&mut self) -> bool {
        self.on() && self.0.values().any(|held| held.hears_the_person.now())
    }

    fn live(&mut self, call: u64) -> Option<&mpsc::UnboundedSender<Command>> {
        self.0.retain(|_, held| !held.asks.is_closed());
        self.0.get(&call).map(|held| &held.asks)
    }
}

pub(super) fn open(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceOpen>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if view.voice_calls.live(ask.call).is_some() {
        let open = format!("this view has call {} open already", ask.call);
        return view.refuse(id, refusal::MALFORMED_REQUEST, open);
    }
    let (asks, asked) = mpsc::unbounded();
    let hears = HearsThePerson::of(view);
    let held = Held {
        asks,
        hears_the_person: hears.clone(),
    };
    view.voice_calls.0.insert(ask.call, held);
    let mut path = CallPath::of(&view.listing.wire);
    let mut worded = Worded::of(&view.listing.wire);
    let pick = Named::default().opened(&ask.input, &ask.output);
    let t = view.tongue();
    let asker = Asker::new(&view.connection.chain, view.program, view.instance);
    spawn_host_subscription(view, id, move |mut items| async move {
        let (news, device_news) = mpsc::unbounded();
        let mut sound = Sound {
            io: voice::hold(pick),
            news: news.clone(),
            connected: false,
            allowed: false,
            muted: false,
            capture: None,
            is_live: false,
            hears,
            _voice: None,
            t,
        };
        let played = Box::new(move |stream: Stream| {
            let _ = news.unbounded_send(Event::Played(stream));
        });
        let started = ducktape_voice_call::start(ask.channel, played);
        let (call, told) = match started {
            Ok(started) => started,
            Err(reason) => {
                let closed = methods::VoiceItem::Closed { reason };
                return items.end(Ok(wire::encode(&closed)));
            }
        };
        let offer = match call.offer().await {
            Ok(sdp) => sdp,
            Err(reason) => {
                call.hang_up();
                let closed = methods::VoiceItem::Closed { reason };
                return items.end(Ok(wire::encode(&closed)));
            }
        };
        let offered = methods::VoiceItem::Offer { sdp: offer.clone() };
        let mut pending = None;
        if !items.send(Ok(wire::encode(&offered))).await {
            return call.hang_up();
        }
        let heard = std::pin::pin!(futures::stream::unfold(told, |mut told| async move {
            told.recv().await.map(|heard| (Event::Heard(heard), told))
        }));
        let asked = futures::stream::select(asked.map(Event::Asked), device_news);
        let called = futures::stream::select(heard, asked);
        let permitted = std::pin::pin!(permitted(asker));
        let mut events = futures::stream::select(called, permitted);
        while let Some(event) = events.next().await {
            let told = match event {
                Event::Asked(Command::Seal(node, program, reply)) => {
                    let sealed = super::voice_seal::sealed(&node, &program, &offer);
                    let _ = reply.send(sealed.map(|(sealed, held)| {
                        let to = held.recipient().to_vec();
                        pending = Some(held);
                        methods::VoiceSealed { offer: sealed, to }
                    }));
                    continue;
                }
                Event::Asked(Command::Accept(sealed, reply)) => {
                    let opened = match pending.take() {
                        Some(held) => super::voice_seal::opened(held, &sealed),
                        None => Err("this call's offer was not sealed".to_owned()),
                    };
                    let _ = match opened {
                        Ok(sdp) => reply.send(call.answer(sdp).await),
                        Err(why) => reply.send(Err(Refused::Malformed(why))),
                    };
                    continue;
                }
                Event::Asked(Command::Send(text, reply)) => {
                    let _ = reply.send(call.send(&text));
                    continue;
                }
                Event::Asked(Command::Mute(muted)) => {
                    sound.muted = muted;
                    sound.speaks(&call);
                    continue;
                }
                Event::Asked(Command::Farewell(event)) => {
                    call.farewell(event);
                    continue;
                }
                Event::Allowed(yes) => {
                    sound.allowed = yes;
                    sound.speaks(&call);
                    (!yes).then(|| silenced(not_allowed(Device::Microphone), t))
                }
                Event::TakenBack => {
                    sound.allowed = false;
                    sound.speaks(&call);
                    Some(silenced(taken_back(Device::Microphone), t))
                }
                Event::Heard(Heard::Closed(reason)) => {
                    let closed = methods::VoiceItem::Closed { reason };
                    return items.end(Ok(wire::encode(&closed)));
                }
                Event::Heard(heard) => {
                    sound.connected |= heard == Heard::Connected;
                    sound.speaks(&call);
                    path.told(heard)
                }
                Event::Played(stream) => sound.plays(&stream),
                Event::Microphone(status) => {
                    sound.microphone_is(&status);
                    sound.sends(&call);
                    microphone_item(status, t)
                }
                Event::Speaker(item) => Some(item),
            };
            let Some(item) = told.and_then(|item| worded.told(item)) else {
                continue;
            };
            if !items.send(Ok(wire::encode(&item))).await {
                break;
            }
        }
        call.hang_up();
    });
}

fn permitted(asker: Asker) -> impl futures::Stream<Item = Event> {
    use futures::stream::once;
    let asked = once(async move {
        let allowed = asker.ask(&[Device::Microphone].into()).await;
        (asker, allowed)
    });
    asked.flat_map(|(asker, allowed)| {
        let taken = once(async move {
            match allowed {
                true => asker.taken_back(Device::Microphone).await,
                false => std::future::pending().await,
            }
            Event::TakenBack
        });
        once(std::future::ready(Event::Allowed(allowed))).chain(taken)
    })
}

fn silenced(why: Phrase, t: Tongue) -> methods::VoiceItem {
    let problem = why.said(t).to_string();
    methods::VoiceItem::Microphone { problem }
}

pub(super) fn seal(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceSeal>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let (reply, answered) = oneshot::channel();
    let call = ask.call;
    let command = Command::Seal(ask.node, view.program_named(&ask.program), reply);
    let handed = view
        .voice_calls
        .live(call)
        .is_some_and(|asks| asks.unbounded_send(command).is_ok());
    if !handed {
        return no_call(view, id, call);
    }
    spawn_reply(view, id, async move {
        match answered.await {
            Ok(Ok(sealed)) => Ok(wire::encode(&sealed)),
            Ok(Err(why)) => Err(malformed(why)),
            Err(_) => Err(host_fault("the call has ended")),
        }
    });
}

pub(super) fn accept(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceAccept>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    asked(view, id, ask.call, |reply| {
        Command::Accept(ask.sealed, reply)
    });
}

pub(super) fn send(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceSend>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    asked(view, id, ask.call, |reply| Command::Send(ask.event, reply));
}

pub(super) fn mute(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceMute>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|asks| asks.unbounded_send(Command::Mute(ask.muted)).is_ok());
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
    match view.voice_calls.live(ask.call) {
        Some(_) => super::voice_items::move_speaker(view, id, ask.output),
        None => no_call(view, id, ask.call),
    }
}

pub(super) fn farewell(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::VoiceFarewell>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|asks| asks.unbounded_send(Command::Farewell(ask.event)).is_ok());
    match handed {
        true => view.done(id),
        false => no_call(view, id, ask.call),
    }
}

fn asked(
    view: &mut View,
    id: u64,
    call: u64,
    command: impl FnOnce(oneshot::Sender<Result<(), Refused>>) -> Command,
) {
    let (reply, answered) = oneshot::channel();
    let handed = view
        .voice_calls
        .live(call)
        .is_some_and(|asks| asks.unbounded_send(command(reply)).is_ok());
    if !handed {
        return no_call(view, id, call);
    }
    spawn_reply(view, id, async move {
        let ended = Refused::Fault("the call has ended".into());
        replied(answered.await.unwrap_or(Err(ended)))
    });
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
