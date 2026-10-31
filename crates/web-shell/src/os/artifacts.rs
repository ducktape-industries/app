//! Artifact pages in a browser: each an iframe of the artifact origin's loader (`www/artifact`), over its pane
//! (`ArtifactFrames`) or full screen on a touch screen (`Artifacts`); this page answers its every read from the node.

use ducktape_host::contract::{ArtifactFrame, ArtifactFrames, Artifacts};
use std::cell::RefCell;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

pub struct WebArtifacts;

impl ArtifactFrames for WebArtifacts {
    fn open(&self, address: &str) -> Box<dyn ArtifactFrame> {
        let document = crate::node::page()
            .document()
            .expect("a page has a document");
        let body = document.body().expect("a page has a body");
        let frame = Frame::open(address, &body);
        frame.set(&[("position", "fixed"), ("display", "none")]);
        Box::new(frame)
    }
}

impl Artifacts for WebArtifacts {
    fn show(&self, address: &str) {
        let sheet = Sheet::open(address);
        SHEET.with(|shown| *shown.borrow_mut() = sheet);
    }
}

thread_local! {
    static SHEET: RefCell<Option<Sheet>> = const { RefCell::new(None) };
}

fn origin() -> Option<String> {
    let location = crate::node::page().location();
    let host = location.hostname().ok()?;
    let labels: Vec<&str> = host.split('.').collect();
    let site = labels[labels.len().saturating_sub(2)..].join(".");
    Some(format!("{}//artifact.{site}", location.protocol().ok()?))
}

struct Frame {
    frame: web_sys::HtmlIFrameElement,
    port: std::rc::Rc<RefCell<Option<web_sys::MessagePort>>>,
    _loaded: Closure<dyn FnMut()>,
    _answers: Closure<dyn FnMut(web_sys::MessageEvent)>,
}

impl Frame {
    fn open(address: &str, parent: &web_sys::Element) -> Self {
        let document = crate::node::page()
            .document()
            .expect("a page has a document");
        let frame: web_sys::HtmlIFrameElement = document
            .create_element("iframe")
            .expect("an iframe")
            .unchecked_into();
        let origin = origin().unwrap_or_default();
        frame.set_src(&format!("{origin}/"));
        let answers = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(answer);
        let port = std::rc::Rc::new(RefCell::new(None));
        let (held, framed, asked) = (port.clone(), frame.clone(), address.to_owned());
        let listener = answers.as_ref().clone();
        let loaded = Closure::<dyn FnMut()>::new(move || {
            let (Ok(channel), Some(loader)) =
                (web_sys::MessageChannel::new(), framed.content_window())
            else {
                return;
            };
            channel
                .port1()
                .set_onmessage(Some(listener.unchecked_ref()));
            let message = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&message, &"address".into(), &JsValue::from_str(&asked));
            let transfer = js_sys::Array::of1(&channel.port2());
            let _ = loader.post_message_with_transfer(&message, &origin, &transfer);
            if let Some(old) = held.borrow_mut().replace(channel.port1()) {
                old.close();
            }
        });
        frame.set_onload(Some(loaded.as_ref().unchecked_ref()));
        let shown = Self {
            frame,
            port,
            _loaded: loaded,
            _answers: answers,
        };
        shown.set(&[("border", "0"), ("background", "transparent")]);
        let _ = parent.append_child(&shown.frame);
        shown
    }

    fn set(&self, properties: &[(&str, &str)]) {
        let style = self.frame.style();
        for (name, value) in properties {
            let _ = style.set_property(name, value);
        }
    }
}

impl ArtifactFrame for Frame {
    fn place(&self, bounds: Option<[f32; 4]>) {
        let Some([x, y, width, height]) = bounds else {
            return self.set(&[("display", "none")]);
        };
        let (x, y, width, height) = (
            format!("{x}px"),
            format!("{y}px"),
            format!("{width}px"),
            format!("{height}px"),
        );
        self.set(&[
            ("display", "block"),
            ("left", &x),
            ("top", &y),
            ("width", &width),
            ("height", &height),
        ]);
    }

    fn reload(&self) {
        if let Some(port) = self.port.borrow().as_ref() {
            let message = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&message, &"reload".into(), &JsValue::TRUE);
            let _ = port.post_message(&message);
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some(port) = self.port.borrow_mut().take() {
            port.close();
        }
        self.frame.remove();
    }
}

fn answer(asked: web_sys::MessageEvent) {
    let address = js_sys::Reflect::get(&asked.data(), &"address".into())
        .ok()
        .and_then(|address| address.as_string());
    let reply = asked.ports().get(0).dyn_into::<web_sys::MessagePort>().ok();
    let (Some(address), Some(reply)) = (address, reply) else {
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let read = ducktape_host::runtime::artifact::read(address).await;
        let body = js_sys::Uint8Array::from(read.body.as_slice());
        let answer = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&answer, &"status".into(), &read.status.into());
        let _ = js_sys::Reflect::set(&answer, &"mime".into(), &read.mime.into());
        let _ = js_sys::Reflect::set(&answer, &"body".into(), &body.buffer());
        let _ = reply.post_message_with_transferable(&answer, &js_sys::Array::of1(&body.buffer()));
        reply.close();
    });
}

struct Sheet {
    sheet: web_sys::Element,
    _frame: Frame,
    _closes: Closure<dyn FnMut()>,
}

impl Sheet {
    fn open(address: &str) -> Option<Self> {
        let document = crate::node::page().document()?;
        let sheet: web_sys::HtmlElement = document.create_element("div").ok()?.unchecked_into();
        let bar: web_sys::HtmlElement = document.create_element("div").ok()?.unchecked_into();
        let close: web_sys::HtmlElement = document.create_element("button").ok()?.unchecked_into();
        close.set_text_content(Some("Close"));
        let dark = crate::node::page()
            .match_media("(prefers-color-scheme: dark)")
            .ok()
            .flatten()
            .is_some_and(|query| query.matches());
        let (ground, ink) = match dark {
            true => ("#000", "#fff"),
            false => ("#fff", "#000"),
        };
        for (element, properties) in [
            (
                &sheet,
                vec![
                    ("position", "fixed"),
                    ("inset", "0"),
                    ("display", "flex"),
                    ("flex-direction", "column"),
                    ("background", ground),
                    ("padding-top", "env(safe-area-inset-top)"),
                ],
            ),
            (
                &bar,
                vec![("display", "flex"), ("justify-content", "flex-end")],
            ),
            (
                &close,
                vec![
                    ("min-height", "44px"),
                    ("padding", "0 16px"),
                    ("border", "0"),
                    ("background", "transparent"),
                    ("color", ink),
                    ("font", "17px system-ui, sans-serif"),
                ],
            ),
        ] {
            for (name, value) in properties {
                let _ = element.style().set_property(name, value);
            }
        }
        let _ = bar.append_child(&close);
        let _ = sheet.append_child(&bar);
        let frame = Frame::open(address, &sheet);
        frame.set(&[("flex", "1"), ("width", "100%")]);
        let closes = Closure::<dyn FnMut()>::new(|| {
            let Some(shown) = SHEET.with(|shown| shown.borrow_mut().take()) else {
                return;
            };
            shown.sheet.remove();
            wasm_bindgen_futures::spawn_local(async move { drop(shown) });
        });
        close.set_onclick(Some(closes.as_ref().unchecked_ref()));
        document.body()?.append_child(&sheet).ok()?;
        Some(Self {
            sheet: sheet.into(),
            _frame: frame,
            _closes: closes,
        })
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.sheet.remove();
    }
}
