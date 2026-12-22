//! The call in a browser, on the page's own `RTCPeerConnection`: the microphone's track the caller
//! hands it sent as the call's audio, the peer's stream handed to the caller, one text data channel.
//! [`Call::offer`] makes the offer once its candidates are gathered; [`Call::hang_up`] ends it.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use tokio::sync::mpsc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{RtcDataChannelState, RtcIceConnectionState, RtcIceGatheringState};

use crate::{Heard, Refused};

/// A caller's handle on a call, from [`start`]: `offer` makes the page's offer, `answer` hands in
/// the peer's SDP, `send` puts text on the data channel, `speak` sends another microphone's track.
#[derive(Clone)]
pub struct Call(Rc<Inner>);

struct Inner {
    peer: web_sys::RtcPeerConnection,
    channel: web_sys::RtcDataChannel,
    sender: web_sys::RtcRtpSender,
    played: Played,
    answered: Cell<bool>,
    open: Cell<bool>,
    lost: Cell<bool>,
    ended: Cell<bool>,
    farewell: RefCell<Option<String>>,
    tell: mpsc::UnboundedSender<Heard>,
    handlers: RefCell<Vec<Handler>>,
}

type Handler = Closure<dyn FnMut(JsValue)>;

/// The peer's audio, a `MediaStream` of the page.
pub type Stream = JsValue;
/// Where the peer's audio goes.
pub type Played = Box<dyn Fn(Stream)>;

pub fn start(
    channel: String,
    played: Played,
) -> Result<(Call, mpsc::UnboundedReceiver<Heard>), String> {
    let peer = web_sys::RtcPeerConnection::new().map_err(said)?;
    let data = peer.create_data_channel(&channel);
    let init = web_sys::RtcRtpTransceiverInit::new();
    init.set_direction(web_sys::RtcRtpTransceiverDirection::Sendrecv);
    let audio = peer.add_transceiver_with_str_and_init("audio", &init);
    let (tell, told) = mpsc::unbounded_channel();
    let call = Call(Rc::new(Inner {
        peer,
        channel: data,
        sender: audio.sender(),
        played,
        answered: Cell::new(false),
        open: Cell::new(false),
        lost: Cell::new(false),
        ended: Cell::new(false),
        farewell: RefCell::default(),
        tell,
        handlers: RefCell::default(),
    }));
    call.listen();
    Ok((call, told))
}

impl Call {
    pub async fn offer(&self) -> Result<String, String> {
        let peer = &self.0.peer;
        let made = JsFuture::from(peer.create_offer()).await.map_err(said)?;
        let offer: web_sys::RtcSessionDescriptionInit = made.unchecked_into();
        JsFuture::from(peer.set_local_description(&offer))
            .await
            .map_err(said)?;
        self.gathered().await;
        peer.local_description()
            .map(|offer| offer.sdp())
            .ok_or_else(|| "the page made no offer".to_owned())
    }

    async fn gathered(&self) {
        let peer = self.0.peer.clone();
        if peer.ice_gathering_state() == RtcIceGatheringState::Complete {
            return;
        }
        let (done, finished) = tokio::sync::oneshot::channel::<()>();
        let done = Cell::new(Some(done));
        let watched = peer.clone();
        let changed = Handler::new(move |_: JsValue| {
            if watched.ice_gathering_state() != RtcIceGatheringState::Complete {
                return;
            }
            if let Some(done) = done.take() {
                let _ = done.send(());
            }
        });
        peer.set_onicegatheringstatechange(Some(changed.as_ref().unchecked_ref()));
        let _ = finished.await;
        peer.set_onicegatheringstatechange(None);
    }

    pub async fn answer(&self, sdp: String) -> Result<(), Refused> {
        if self.0.answered.replace(true) {
            return Err(Refused::Malformed("the call has its answer already".into()));
        }
        let answer = web_sys::RtcSessionDescriptionInit::new(web_sys::RtcSdpType::Answer);
        answer.set_sdp(&sdp);
        let taken = JsFuture::from(self.0.peer.set_remote_description(&answer)).await;
        taken
            .map(drop)
            .map_err(|error| Refused::Malformed(format!("the answer was refused: {}", said(error))))
    }

    pub fn send(&self, event: &str) -> Result<(), Refused> {
        if self.0.channel.ready_state() != RtcDataChannelState::Open {
            return Err(Refused::Malformed("the call is not connected yet".into()));
        }
        self.0
            .channel
            .send_with_str(event)
            .map_err(|error| Refused::Fault(said(error)))
    }

    /// Sends `track`, a microphone's `MediaStreamTrack`, or nothing: it stays its owner's, never
    /// stopped or disabled here.
    pub fn speak(&self, track: Option<&JsValue>) {
        let track = track.and_then(|track| track.dyn_ref::<web_sys::MediaStreamTrack>());
        let _ = self.0.sender.replace_track(track);
    }

    pub fn ended(&self) -> bool {
        self.0.ended.get()
    }

    pub fn farewell(&self, event: String) {
        self.0.farewell.replace(Some(event));
    }

    pub fn hang_up(&self) {
        if !self.0.ended.replace(true) {
            self.0.release();
        }
    }

    fn listen(&self) {
        let inner = &self.0;
        inner
            .peer
            .set_ontrack(Some(&self.on(|call, event| call.play(event))));
        inner
            .peer
            .set_oniceconnectionstatechange(Some(&self.on(|call, _| call.watch())));
        inner.channel.set_onopen(Some(&self.on(|call, _| {
            call.0.open.set(true);
            call.say(Heard::Connected);
        })));
        inner.channel.set_onmessage(Some(&self.on(|call, event| {
            let data = event.unchecked_into::<web_sys::MessageEvent>().data();
            if let Some(text) = data.as_string() {
                call.say(Heard::Event(text));
            }
        })));
        inner.channel.set_onclose(Some(
            &self.on(|call, _| call.close("the data channel closed")),
        ));
    }

    fn on(&self, mut heard: impl FnMut(&Call, JsValue) + 'static) -> js_sys::Function {
        let inner: Weak<Inner> = Rc::downgrade(&self.0);
        let handler = Handler::new(move |event: JsValue| {
            if let Some(inner) = inner.upgrade() {
                heard(&Call(inner), event);
            }
        });
        let function = handler.as_ref().unchecked_ref::<js_sys::Function>().clone();
        self.0.handlers.borrow_mut().push(handler);
        function
    }

    fn play(&self, event: JsValue) {
        let event = event.unchecked_into::<web_sys::RtcTrackEvent>();
        let stream = match event.streams().get(0).dyn_into::<web_sys::MediaStream>() {
            Ok(stream) => stream,
            Err(_) => {
                let Ok(stream) = web_sys::MediaStream::new() else {
                    return;
                };
                stream.add_track(&event.track());
                stream
            }
        };
        (self.0.played)(stream.into());
    }

    fn watch(&self) {
        let inner = &self.0;
        match inner.peer.ice_connection_state() {
            RtcIceConnectionState::Failed => self.close("the connection was lost"),
            RtcIceConnectionState::Disconnected
                if inner.open.get() && !inner.lost.replace(true) =>
            {
                self.say(Heard::Reconnecting)
            }
            RtcIceConnectionState::Connected | RtcIceConnectionState::Completed
                if inner.lost.replace(false) =>
            {
                self.say(Heard::Connected)
            }
            _ => {}
        }
    }

    fn close(&self, reason: &str) {
        if !self.0.ended.replace(true) {
            self.say(Heard::Closed(reason.to_owned()));
            self.0.release();
        }
    }

    fn say(&self, heard: Heard) {
        let _ = self.0.tell.send(heard);
    }
}

impl Inner {
    fn release(&self) {
        self.peer.set_ontrack(None);
        self.peer.set_oniceconnectionstatechange(None);
        self.channel.set_onopen(None);
        self.channel.set_onmessage(None);
        self.channel.set_onclose(None);
        let farewell = self.farewell.borrow_mut().take();
        let open = self.channel.ready_state() == RtcDataChannelState::Open;
        match (farewell, open) {
            (Some(event), true) => {
                let _ = self.channel.send_with_str(&event);
                let peer = self.peer.clone();
                let closed = Closure::once_into_js(move || peer.close());
                self.channel.set_onclose(Some(closed.unchecked_ref()));
                self.channel.close();
            }
            _ => {
                self.channel.close();
                self.peer.close();
            }
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if !self.ended.replace(true) {
            self.release();
        }
    }
}

fn said(error: JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => error.message().into(),
        None => error.as_string().unwrap_or_else(|| format!("{error:?}")),
    }
}
