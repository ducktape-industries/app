//! Artifact pages in a browser: an iframe of the loader (`www/artifact`) at the artifact origin that the node of the
//! artifact's own network pairs with it (`/v1/artifact`), over its pane (`ArtifactFrames`) or full screen on a touch screen (`Artifacts`); the page
//! answers its every read from the node, and a page the node does not pair shows why in the frame.

use ducktape_host::contract::{ArtifactFrame, ArtifactFrames, Artifacts, FramedAt};
use ducktape_host::locale::{Both, Phrase, Tongue, phrase};
use noded_client::wire::Artifact;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;

const NOT_PAIRED: Both<&'static str> = Both::new(
    "This node pairs no artifact origin with this page.",
    "이 노드는 이 페이지와 아티팩트를 짝짓지 않습니다.",
);
const NOT_ANNOUNCED: Both<&'static str> = Both::new(
    "This node announces no artifact origin.",
    "이 노드는 아티팩트 origin을 알리지 않습니다.",
);

pub struct WebArtifacts;

impl ArtifactFrames for WebArtifacts {
    fn open(&self, address: &str) -> Box<dyn ArtifactFrame> {
        let document = crate::node::page()
            .document()
            .expect("a page has a document");
        let body = document.body().expect("a page has a body");
        let frame = Frame::open(address, &body);
        frame.set(&[("position", "fixed")]);
        frame.place(None);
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

fn paired(page: &str, announced: Option<Artifact>) -> Result<String, Phrase> {
    let Some(artifact) = announced else {
        return Err(NOT_ANNOUNCED.into());
    };
    match artifact.pages.iter().any(|listed| listed == page) {
        true => Ok(artifact.origin),
        false => Err(NOT_PAIRED.into()),
    }
}

async fn pairing(node: Option<String>) -> Result<String, Phrase> {
    let node = node.ok_or_else(|| Phrase::from(NOT_ANNOUNCED))?;
    let announced = noded_client::Client::new(node)
        .artifact()
        .await
        .map_err(|error| {
            let said = |said: &str| format!("{said} ({error})");
            phrase(
                said(NOT_ANNOUNCED.of(Tongue::English)),
                said(NOT_ANNOUNCED.of(Tongue::Korean)),
            )
        })?;
    paired(&crate::node::origin(), announced)
}

fn said_in_place(why: &Phrase) -> String {
    let escaped = why
        .of(super::tongue())
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><meta charset=\"utf-8\"><body style=\"margin:0;padding:16px;font:14px system-ui,sans-serif;color:#666\">{escaped}</body>"
    )
}

struct Frame {
    frame: web_sys::HtmlIFrameElement,
    port: Rc<RefCell<Option<web_sys::MessagePort>>>,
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
        let origin: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let answers = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(answer);
        let port = Rc::new(RefCell::new(None));
        let (held, framed, asked, target) = (
            port.clone(),
            frame.clone(),
            address.to_owned(),
            origin.clone(),
        );
        let listener = answers.as_ref().clone();
        let loaded = Closure::<dyn FnMut()>::new(move || {
            let Some(origin) = target.borrow().clone() else {
                return;
            };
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
        let pointed = frame.clone();
        let node = crate::node::of_link(address, &ducktape_host::backend::networks());
        wasm_bindgen_futures::spawn_local(async move {
            match pairing(node).await {
                Ok(paired) => {
                    pointed.set_src(&format!("{paired}/"));
                    *origin.borrow_mut() = Some(paired);
                }
                Err(why) => {
                    let _ = pointed.set_attribute("sandbox", "");
                    let _ = pointed.set_attribute("srcdoc", &said_in_place(&why));
                }
            }
        });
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
    /// Out of sight it is still laid out, since a browser forgets how far a frame that is not was scrolled.
    fn place(&self, at: Option<FramedAt>) {
        let Some(at) = at else {
            return self.set(&[("visibility", "hidden")]);
        };
        let [x, y, width, height] = at.bounds;
        let cut = cut_to(at);
        let (x, y, width, height) = (
            format!("{x}px"),
            format!("{y}px"),
            format!("{width}px"),
            format!("{height}px"),
        );
        self.set(&[
            ("visibility", "visible"),
            ("left", &x),
            ("top", &y),
            ("width", &width),
            ("height", &height),
            ("clip-path", &cut),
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

/// What is cut off of a page seen in part, side by side as CSS writes them: the top, the right, the bottom, the left.
fn cut_to(FramedAt { bounds, within }: FramedAt) -> String {
    let [x, y, width, height] = bounds;
    let [seen_x, seen_y, seen_width, seen_height] = within;
    let (top, left) = (seen_y - y, seen_x - x);
    let right = width - left - seen_width;
    let bottom = height - top - seen_height;
    format!("inset({top}px {right}px {bottom}px {left}px)")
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
        close.set_text_content(Some(&super::tongue().says("Close", "닫기")));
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

#[cfg(test)]
mod tests {
    use super::{ArtifactFrame, Frame, FramedAt, NOT_ANNOUNCED, NOT_PAIRED, cut_to, paired};
    use noded_client::wire::Artifact;
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen_futures::JsFuture;
    use wasm_bindgen_test::wasm_bindgen_test;

    fn announced(pages: &[&str]) -> Option<Artifact> {
        Some(Artifact {
            origin: "https://artifact.pond.example".into(),
            pages: pages.iter().map(|page| (*page).to_owned()).collect(),
        })
    }

    async fn holding(html: &str) -> Frame {
        let document = crate::node::page().document().expect("a document");
        let frame = document.create_element("iframe").expect("an iframe");
        let frame: web_sys::HtmlIFrameElement = frame.unchecked_into();
        frame.set_attribute("srcdoc", html).expect("its page");
        let loads = js_sys::Promise::new(&mut |loaded, _| frame.set_onload(Some(&loaded)));
        let body = document.body().expect("a body");
        body.append_child(&frame).expect("framed");
        JsFuture::from(loads).await.expect("loaded");
        Frame {
            frame,
            port: Default::default(),
            _loaded: Closure::new(|| {}),
            _answers: Closure::new(|_| {}),
        }
    }

    #[wasm_bindgen_test]
    async fn a_page_back_in_sight_is_where_it_was_scrolled_to() {
        let bounds = [0., 0., 300., 200.];
        let at = FramedAt {
            bounds,
            within: bounds,
        };
        let page = holding("<div style=\"height:2000px\"></div>").await;
        page.place(Some(at));
        let window = page.frame.content_window().expect("its window");
        window.scroll_to_with_x_and_y(0., 400.);
        page.place(None);
        let is_laid_out = page.frame.offset_height() > 0;
        page.place(Some(at));
        assert_eq!(window.page_y_offset(), Ok(400.));
        assert!(is_laid_out);
    }

    #[wasm_bindgen_test]
    fn a_page_seen_in_part_is_cut_to_that_part() {
        let bounds = [100., 50., 400., 300.];
        let whole = FramedAt {
            bounds,
            within: bounds,
        };
        assert_eq!(cut_to(whole), "inset(0px 0px 0px 0px)");
        let within = [110., 80., 300., 200.];
        let part = FramedAt { bounds, within };
        assert_eq!(cut_to(part), "inset(30px 90px 70px 10px)");
    }

    #[wasm_bindgen_test]
    fn a_page_opens_artifacts_only_at_the_origin_its_node_pairs_with_it() {
        let listed = announced(&["https://pond.example", "https://www.pond.example"]);
        assert_eq!(
            paired("https://pond.example", listed.clone()),
            Ok("https://artifact.pond.example".into())
        );
        assert_eq!(
            paired("https://elsewhere.example", listed),
            Err(NOT_PAIRED.into())
        );
        assert_eq!(
            paired("https://pond.example", announced(&[])),
            Err(NOT_PAIRED.into())
        );
        assert_eq!(
            paired("https://pond.example", None),
            Err(NOT_ANNOUNCED.into())
        );
    }
}
