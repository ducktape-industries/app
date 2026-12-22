//! `voice.*` (open, answer, seal, accept, send, mute, farewell) in a browser: a view's call on the
//! page's own WebRTC (`ducktape_voice_call`'s web call), its microphone and speaker the page's. The
//! call lives in `voice.open`'s task, the view holding what it is asked; dropping it hangs up.
use std::collections::HashMap;

use ducktape_voice_call::{Heard, Refused};
use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};

use super::node::{spawn_host_subscription, spawn_reply};
use super::voice_items::CallPath;
use super::*;

enum Command {
    Answer(String, oneshot::Sender<Result<(), Refused>>),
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
}

#[derive(Default)]
pub(in crate::runtime) struct Calls(HashMap<u64, mpsc::UnboundedSender<Command>>);

impl Calls {
    fn live(&mut self, call: u64) -> Option<&mpsc::UnboundedSender<Command>> {
        self.0.retain(|_, asks| !asks.is_closed());
        self.0.get(&call)
    }
}

pub(super) fn open(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceOpen>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if view.voice_calls.live(ask.call).is_some() {
        let open = format!("this view has call {} open already", ask.call);
        return view.refuse(id, refusal::MALFORMED_REQUEST, open);
    }
    let (asks, asked) = mpsc::unbounded();
    view.voice_calls.0.insert(ask.call, asks);
    let mut path = CallPath::of(&view.listing.wire);
    spawn_host_subscription(view, id, move |mut items| async move {
        let started = ducktape_voice_call::start(ask.channel, ask.input, ask.output);
        let (call, told) = match started {
            Ok(started) => started,
            Err(reason) => {
                let closed = methods::VoiceItem::Closed { reason };
                return items.end(Ok(methods::encode(&closed)));
            }
        };
        let offer = match call.offer().await {
            Ok(sdp) => sdp,
            Err(reason) => {
                call.hang_up();
                let closed = methods::VoiceItem::Closed { reason };
                return items.end(Ok(methods::encode(&closed)));
            }
        };
        let offered = methods::VoiceItem::Offer { sdp: offer.clone() };
        let mut pending = None;
        if !items.send(Ok(methods::encode(&offered))).await {
            return call.hang_up();
        }
        let heard = std::pin::pin!(futures::stream::unfold(told, |mut told| async move {
            told.recv().await.map(|heard| (Event::Heard(heard), told))
        }));
        let mut events = futures::stream::select(heard, asked.map(Event::Asked));
        while let Some(event) = events.next().await {
            let item = match event {
                Event::Asked(Command::Answer(sdp, reply)) => {
                    let _ = reply.send(call.answer(sdp).await);
                    continue;
                }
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
                    call.mute(muted);
                    continue;
                }
                Event::Asked(Command::Farewell(event)) => {
                    call.farewell(event);
                    continue;
                }
                Event::Heard(Heard::Closed(reason)) => {
                    let closed = methods::VoiceItem::Closed { reason };
                    return items.end(Ok(methods::encode(&closed)));
                }
                Event::Heard(heard) => match path.told(heard) {
                    Some(item) => item,
                    None => continue,
                },
            };
            if !items.send(Ok(methods::encode(&item))).await {
                break;
            }
        }
        call.hang_up();
    });
}

pub(super) fn answer(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceAnswer>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    asked(view, id, ask.call, |reply| Command::Answer(ask.sdp, reply));
}

pub(super) fn seal(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceSeal>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let (reply, answered) = oneshot::channel();
    let call = ask.call;
    let command = Command::Seal(ask.node, ask.program, reply);
    let handed = view
        .voice_calls
        .live(call)
        .is_some_and(|asks| asks.unbounded_send(command).is_ok());
    if !handed {
        return no_call(view, id, call);
    }
    spawn_reply(view, id, async move {
        match answered.await {
            Ok(Ok(sealed)) => Ok(methods::encode(&sealed)),
            Ok(Err(why)) => Err(malformed(why)),
            Err(_) => Err(host_fault("the call has ended")),
        }
    });
}

pub(super) fn accept(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceAccept>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    asked(view, id, ask.call, |reply| {
        Command::Accept(ask.sealed, reply)
    });
}

pub(super) fn send(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceSend>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    asked(view, id, ask.call, |reply| Command::Send(ask.event, reply));
}

pub(super) fn mute(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::VoiceMute>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let handed = view
        .voice_calls
        .live(ask.call)
        .is_some_and(|asks| asks.unbounded_send(Command::Mute(ask.muted)).is_ok());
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
    match view.voice_calls.live(ask.call) {
        Some(_) => view.refuse(
            id,
            refusal::HOST_FAULT,
            "a browser plays a call on the speaker it plays every sound on".to_owned(),
        ),
        None => no_call(view, id, ask.call),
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
        .is_some_and(|asks| asks.unbounded_send(Command::Farewell(ask.event)).is_ok());
    match handed {
        true => view.reply(id, Ok(Vec::new())),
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
        Ok(()) => Ok(Vec::new()),
        Err(Refused::Malformed(why)) => Err(malformed(why)),
        Err(Refused::Fault(why)) => Err(host_fault(why)),
    }
}

fn no_call(view: &mut View, id: u64, call: u64) {
    let closed = format!("this view has no call {call} open");
    view.refuse(id, refusal::MALFORMED_REQUEST, closed);
}
