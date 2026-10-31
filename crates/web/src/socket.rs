//! WebSockets a page opens to an address its owner serves: the page's
//! socket stands in for one, and its traffic goes to the owner instead of the network.
//!
//! **Identity.** The renderer numbers a document's sockets from 1 and tags
//! every message with the document's token. The browser's [`Bridge`] gives
//! each (token, number) a number of its own, page-wide and never reused, and
//! that is the number the owner sees. A command for a socket whose document
//! has gone finds nothing there. The shim also drops a command that names a
//! token other than its own, which covers a command already on its way when
//! the document went.
//!
//! **Routing.** A browser's served prefixes are fixed when it is made: every
//! renderer of it, in whatever process, reads them from the `extra_info` it
//! is made with, before any of its documents runs, and the shim asks that
//! list each time a socket is made. A page whose list changes gets a new
//! browser made with the new list ([`crate::page`]), so no document ever
//! begins with a list the page no longer declares.
use crate::{Heard, SocketHeard};
use cef::*;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::os::raw::c_int;

pub(crate) const MESSAGE: &str = "ducktape.socket";
const LIST: &str = "serves";
const OUT: &str = "__ducktapeSocketOut";

const OPENED: c_int = 0;
const TEXT: c_int = 1;
const CLOSED: c_int = 2;
const GONE: c_int = 3;
const CONTEXT: c_int = 4;
/// Asked of the renderer alone, never sent: is this address served?
const ROUTE: c_int = 5;

const SHIM: &str = r#"(() => {
  const out = globalThis.__ducktapeSocketOut;
  delete globalThis.__ducktapeSocketOut;
  const token = TOKEN;
  const Native = globalThis.WebSocket;
  const open = new Map();
  let next = 0;
  class Bridged extends EventTarget {
    constructor(url) {
      super();
      this.url = url;
      this.readyState = 0;
      this.protocol = "";
      this.extensions = "";
      this.binaryType = "blob";
      this.bufferedAmount = 0;
      this.onopen = null;
      this.onmessage = null;
      this.onclose = null;
      this.onerror = null;
      this._id = ++next;
      open.set(this._id, this);
      out(0, this._id, url);
    }
    send(data) {
      if (this.readyState !== 1) throw new DOMException("the socket is not open", "InvalidStateError");
      out(1, this._id, String(data));
    }
    close() {
      if (this.readyState >= 2) return;
      out(2, this._id, "");
      this._closed();
    }
    _fire(event) {
      const handler = this["on" + event.type];
      if (handler) handler.call(this, event);
      this.dispatchEvent(event);
    }
    _accepted() {
      if (this.readyState !== 0) return;
      this.readyState = 1;
      this._fire(new Event("open"));
    }
    _message(text) {
      if (this.readyState === 1) this._fire(new MessageEvent("message", { data: text }));
    }
    _closed() {
      if (this.readyState === 3) return;
      open.delete(this._id);
      this.readyState = 3;
      this._fire(new CloseEvent("close", { code: 1000, wasClean: true }));
    }
  }
  function WebSocket(url, protocols) {
    const address = String(url);
    if (out(5, 0, address) === true) return new Bridged(address);
    return protocols === undefined ? new Native(url) : new Native(url, protocols);
  }
  WebSocket.prototype = Native.prototype;
  for (const [name, value] of [["CONNECTING", 0], ["OPEN", 1], ["CLOSING", 2], ["CLOSED", 3]]) {
    Object.defineProperty(WebSocket, name, { value });
    Object.defineProperty(Bridged.prototype, name, { value });
  }
  globalThis.WebSocket = WebSocket;
  const mine = (from, id) => (from === token ? open.get(id) : undefined);
  Object.defineProperty(globalThis, "__ducktapeSockets", {
    value: Object.freeze({
      accept: (from, id) => mine(from, id)?._accepted(),
      message: (from, id, text) => mine(from, id)?._message(text),
      close: (from, id) => mine(from, id)?._closed(),
    }),
  });
})();"#;

/// The browser's side of a page's sockets: the page-wide number of each
/// open one, and which document's socket it is.
#[derive(Default)]
pub(crate) struct Bridge {
    next: u32,
    open: BTreeMap<u32, (String, u32)>,
}

impl Bridge {
    /// What the owner hears of `heard` from socket `own` of document
    /// `token`: none for a socket that is not open here.
    pub(crate) fn heard(&mut self, token: String, own: u32, heard: Heard) -> Option<SocketHeard> {
        let socket = match heard {
            Heard::Opened(_) => {
                self.next = self.next.checked_add(1)?;
                self.open.insert(self.next, (token, own));
                self.next
            }
            _ => {
                let key = (token, own);
                *self.open.iter().find(|(_, open)| **open == key)?.0
            }
        };
        if heard == Heard::Closed {
            self.open.remove(&socket);
        }
        Some(SocketHeard { socket, heard })
    }

    /// Document `token` went: each of its open sockets closed.
    pub(crate) fn gone(&mut self, token: &str) -> Vec<SocketHeard> {
        let gone: Vec<u32> = (self.open.iter())
            .filter(|(_, (of, _))| of == token)
            .map(|(socket, _)| *socket)
            .collect();
        for socket in &gone {
            self.open.remove(socket);
        }
        (gone.into_iter())
            .map(|socket| SocketHeard {
                socket,
                heard: Heard::Closed,
            })
            .collect()
    }

    /// A new main document began: every socket of the documents before it
    /// closed, whether or not their going was heard.
    pub(crate) fn began(&mut self) -> Vec<SocketHeard> {
        (std::mem::take(&mut self.open).into_keys())
            .map(|socket| SocketHeard {
                socket,
                heard: Heard::Closed,
            })
            .collect()
    }

    /// The document and its own number a command for `socket` goes to.
    pub(crate) fn to(&self, socket: u32) -> Option<(String, u32)> {
        self.open.get(&socket).cloned()
    }

    /// As [`Bridge::to`], and the socket is closed here.
    pub(crate) fn close(&mut self, socket: u32) -> Option<(String, u32)> {
        self.open.remove(&socket)
    }
}

pub(crate) fn extra_info(serves: &[String]) -> Option<DictionaryValue> {
    let info = dictionary_value_create()?;
    let mut list = list(serves)?;
    info.set_list(Some(&LIST.into()), Some(&mut list));
    Some(info)
}

fn list(serves: &[String]) -> Option<ListValue> {
    let list = list_value_create()?;
    for (index, prefix) in serves.iter().enumerate() {
        list.set_string(index, Some(&prefix.as_str().into()));
    }
    Some(list)
}

fn strings(list: &ListValue) -> Vec<String> {
    (0..list.size())
        .map(|index| CefString::from(&list.string(index)).to_string())
        .collect()
}

thread_local! {
    /// Each browser's served prefixes, from the `extra_info` it was made with.
    static SERVED: RefCell<HashMap<c_int, Vec<String>>> = RefCell::default();
    /// Each browser whose main document has the shim: that document's token.
    static INSTALLED: RefCell<HashMap<c_int, String>> = RefCell::default();
    static DOCUMENTS: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn remember(browser: Option<&mut Browser>, extra_info: Option<&mut DictionaryValue>) {
    let Some(browser) = browser else {
        return;
    };
    let serves = (extra_info.and_then(|info| info.list(Some(&LIST.into()))))
        .map(|list| strings(&list))
        .unwrap_or_default();
    // CEF makes the renderer's browser again as a document replaces another,
    // with the same `extra_info`: the list is the browser's for its life.
    SERVED.with_borrow_mut(|served| {
        served.entry(browser.identifier()).or_insert(serves);
    });
}

/// The browser's renderer object went: its main document's shim with it.
/// Its list stays (a browser's number is never another's), for the object
/// made in its place.
pub(crate) fn forget(browser: Option<&mut Browser>) {
    if let Some(browser) = browser {
        INSTALLED.with_borrow_mut(|installed| installed.remove(&browser.identifier()));
    }
}

fn served(browser: c_int) -> Vec<String> {
    SERVED.with_borrow(|served| served.get(&browser).cloned().unwrap_or_default())
}

/// A new context: a main document tells the browser it began (so what the
/// document before it left open is closed), and gets the shim when its
/// browser serves anything.
pub(crate) fn created(browser: &Browser, frame: &Frame, context: &V8Context) {
    if frame.is_main() != 1 {
        return;
    }
    send(frame, CONTEXT, 0, "", "");
    if !served(browser.identifier()).is_empty() {
        install(browser, frame, context);
    }
}

fn install(browser: &Browser, frame: &Frame, context: &V8Context) {
    let Some(global) = context.global() else {
        return;
    };
    let token = DOCUMENTS.with(|documents| {
        documents.set(documents.get() + 1);
        format!("{}.{}", std::process::id(), documents.get())
    });
    let mut handler = Out::new(frame.clone(), browser.identifier(), token.clone());
    let Some(mut out) = v8_value_create_function(Some(&OUT.into()), Some(&mut handler)) else {
        return;
    };
    global.set_value_bykey(
        Some(&OUT.into()),
        Some(&mut out),
        V8Propertyattribute::default(),
    );
    let quoted = serde_json::to_string(&token).unwrap_or_default();
    let script = SHIM.replace("TOKEN", &quoted);
    let address = CefString::from(&frame.url()).to_string();
    let (mut value, mut thrown) = (None, None);
    context.eval(
        Some(&script.as_str().into()),
        Some(&address.as_str().into()),
        0,
        Some(&mut value),
        Some(&mut thrown),
    );
    INSTALLED.with_borrow_mut(|installed| installed.insert(browser.identifier(), token));
}

pub(crate) fn released(browser: &Browser, frame: &Frame) {
    if frame.is_main() != 1 {
        return;
    }
    let token = INSTALLED.with_borrow_mut(|installed| installed.remove(&browser.identifier()));
    if let Some(token) = token {
        send(frame, GONE, 0, "", &token);
    }
}

fn send(frame: &Frame, kind: c_int, socket: c_int, text: &str, token: &str) {
    let Some(mut message) = process_message_create(Some(&MESSAGE.into())) else {
        return;
    };
    if let Some(arguments) = message.argument_list() {
        arguments.set_int(0, kind);
        arguments.set_int(1, socket);
        arguments.set_string(2, Some(&text.into()));
        arguments.set_string(3, Some(&token.into()));
    }
    frame.send_process_message(ProcessId::BROWSER, Some(&mut message));
}

wrap_v8_handler! {
    struct Out {
        frame: Frame,
        browser: c_int,
        token: String,
    }

    impl V8Handler {
        fn execute(
            &self,
            _name: Option<&CefString>,
            _object: Option<&mut V8Value>,
            arguments: Option<&[Option<V8Value>]>,
            retval: Option<&mut Option<V8Value>>,
            _exception: Option<&mut CefString>,
        ) -> c_int {
            let Some([Some(kind), Some(socket), Some(text)]) = arguments else {
                return 0;
            };
            let text = CefString::from(&text.string_value()).to_string();
            if kind.int_value() == ROUTE {
                let served = served(self.browser)
                    .iter()
                    .any(|prefix| text.starts_with(prefix.as_str()));
                if let Some(retval) = retval {
                    *retval = v8_value_create_bool(c_int::from(served));
                }
                return 1;
            }
            send(&self.frame, kind.int_value(), socket.int_value(), &text, &self.token);
            1
        }
    }
}

pub(crate) enum Received {
    One {
        token: String,
        socket: u32,
        heard: Heard,
    },
    /// The document with this token went.
    Gone(String),
    /// A main document began.
    Context,
}

pub(crate) fn received(message: &ProcessMessage) -> Option<Received> {
    let arguments = message.argument_list()?;
    let text = CefString::from(&arguments.string(2)).to_string();
    let token = CefString::from(&arguments.string(3)).to_string();
    let heard = match arguments.int(0) {
        OPENED => Heard::Opened(text),
        TEXT => Heard::Text(text),
        CLOSED => Heard::Closed,
        GONE => return Some(Received::Gone(token)),
        CONTEXT => return Some(Received::Context),
        _ => return None,
    };
    let socket = u32::try_from(arguments.int(1)).ok()?;
    Some(Received::One {
        token,
        socket,
        heard,
    })
}

pub(crate) fn call(function: &str, token: &str, socket: u32, text: Option<&str>) -> String {
    let token = serde_json::to_string(token).unwrap_or_default();
    let text = text
        .map(|text| format!(", {}", serde_json::to_string(text).unwrap_or_default()))
        .unwrap_or_default();
    format!("globalThis.__ducktapeSockets?.{function}({token}, {socket}{text});")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(bridge: &mut Bridge, token: &str, own: u32) -> u32 {
        let heard = Heard::Opened("wss://served.invalid/".into());
        bridge.heard(token.into(), own, heard).unwrap().socket
    }

    #[test]
    fn a_documents_socket_numbers_are_never_the_next_documents() {
        let mut bridge = Bridge::default();
        let first = opened(&mut bridge, "1.1", 1);
        let closed = bridge.gone("1.1");
        let second = opened(&mut bridge, "1.2", 1);
        assert_ne!(first, second, "both documents' first socket is their own 1");
        assert_eq!(
            closed,
            vec![SocketHeard {
                socket: first,
                heard: Heard::Closed
            }]
        );
        assert_eq!(
            bridge.to(first),
            None,
            "a command for the gone document goes nowhere"
        );
        assert_eq!(bridge.to(second), Some(("1.2".into(), 1)));
    }

    #[test]
    fn a_new_document_closes_what_the_old_left_open() {
        let mut bridge = Bridge::default();
        let old = opened(&mut bridge, "1.1", 1);
        assert_eq!(
            bridge.began(),
            vec![SocketHeard {
                socket: old,
                heard: Heard::Closed
            }]
        );
        assert_eq!(bridge.to(old), None);
        assert_ne!(opened(&mut bridge, "1.2", 1), old);
    }

    #[test]
    fn a_gone_document_closes_only_its_own_sockets() {
        let mut bridge = Bridge::default();
        let old = opened(&mut bridge, "1.1", 1);
        let new = opened(&mut bridge, "2.1", 1);
        let closed = bridge.gone("1.1");
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].socket, old);
        assert_eq!(bridge.to(new), Some(("2.1".into(), 1)));
    }

    #[test]
    fn text_from_a_socket_not_open_here_is_not_heard() {
        let mut bridge = Bridge::default();
        let socket = opened(&mut bridge, "1.1", 1);
        let text = Heard::Text("hello".into());
        assert_eq!(
            bridge.heard("1.1".into(), 1, text.clone()),
            Some(SocketHeard {
                socket,
                heard: text.clone()
            })
        );
        assert_eq!(bridge.heard("1.2".into(), 1, text.clone()), None);
        assert_eq!(bridge.close(socket), Some(("1.1".into(), 1)));
        assert_eq!(bridge.heard("1.1".into(), 1, text), None);
    }

    #[test]
    fn a_command_names_the_document_it_is_for() {
        assert_eq!(
            call("message", "7.3", 2, Some("hi \"x\"")),
            r#"globalThis.__ducktapeSockets?.message("7.3", 2, "hi \"x\"");"#
        );
        assert_eq!(
            call("accept", "7.3", 2, None),
            r#"globalThis.__ducktapeSockets?.accept("7.3", 2);"#
        );
    }
}
