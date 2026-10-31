//! A WebSocket to a host the caller names, over the page's own `WebSocket`: each message heard as it
//! came, and the close with its code and reason.

use futures::channel::{mpsc, oneshot};
use futures::{Stream, StreamExt as _};
use std::cell::RefCell;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

/// One thing the far end said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A binary message.
    Binary(Vec<u8>),
    /// A text message.
    Text(String),
    /// The close, with its code and reason; nothing is heard after it.
    Closed { code: u16, reason: String },
}

/// An open socket, the stream of what it hears; dropped, it closes.
pub struct Socket {
    socket: web_sys::WebSocket,
    heard: mpsc::UnboundedReceiver<Heard>,
    _handlers: [Closure<dyn FnMut(JsValue)>; 3],
}

/// What sends on a [`Socket`].
#[derive(Clone)]
pub struct Sender(web_sys::WebSocket);

impl Sender {
    pub fn send(&self, body: &[u8]) -> Result<(), String> {
        self.0.send_with_u8_array(body).map_err(said)
    }
}

impl Socket {
    pub async fn open(url: &str, protocols: &[String]) -> Result<Socket, String> {
        let socket = match protocols.is_empty() {
            true => web_sys::WebSocket::new(url),
            false => {
                let offered = js_sys::Array::new();
                for protocol in protocols {
                    offered.push(&JsValue::from_str(protocol));
                }
                web_sys::WebSocket::new_with_str_sequence(url, &offered)
            }
        }
        .map_err(said)?;
        socket.set_binary_type(web_sys::BinaryType::Arraybuffer);
        let (tell, heard) = mpsc::unbounded();
        let (open, opened) = oneshot::channel::<Result<(), String>>();
        let open = Rc::new(RefCell::new(Some(open)));
        let on_message = Closure::<dyn FnMut(JsValue)>::new({
            let tell = tell.clone();
            move |event: JsValue| {
                let data = event.unchecked_into::<web_sys::MessageEvent>().data();
                let item = match data.dyn_ref::<js_sys::ArrayBuffer>() {
                    Some(buffer) => Heard::Binary(js_sys::Uint8Array::new(buffer).to_vec()),
                    None => Heard::Text(data.as_string().unwrap_or_default()),
                };
                let _ = tell.unbounded_send(item);
            }
        });
        let on_open = Closure::<dyn FnMut(JsValue)>::new({
            let open = open.clone();
            move |_: JsValue| {
                if let Some(open) = open.borrow_mut().take() {
                    let _ = open.send(Ok(()));
                }
            }
        });
        let on_close = Closure::<dyn FnMut(JsValue)>::new({
            let open = open.clone();
            move |event: JsValue| {
                let close = event.unchecked_into::<web_sys::CloseEvent>();
                if let Some(open) = open.borrow_mut().take() {
                    let refused = format!("the socket did not open ({})", close.code());
                    let _ = open.send(Err(refused));
                    return;
                }
                let closed = Heard::Closed {
                    code: close.code(),
                    reason: close.reason(),
                };
                let _ = tell.unbounded_send(closed);
                tell.close_channel();
            }
        });
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        let socket = Socket {
            socket,
            heard,
            _handlers: [on_message, on_open, on_close],
        };
        match opened.await {
            Ok(Ok(())) => Ok(socket),
            Ok(Err(refused)) => Err(refused),
            Err(_) => Err("the socket did not open".into()),
        }
    }

    pub fn protocol(&self) -> Option<String> {
        Some(self.socket.protocol()).filter(|chosen| !chosen.is_empty())
    }

    pub fn sender(&self) -> Sender {
        Sender(self.socket.clone())
    }
}

impl Stream for Socket {
    type Item = Heard;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Heard>> {
        self.heard.poll_next_unpin(cx)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.socket.set_onmessage(None);
        self.socket.set_onopen(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}

fn said(error: JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => error.as_string().unwrap_or_else(|| format!("{error:?}")),
    }
}
