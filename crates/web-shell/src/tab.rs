//! The tab's icon: the page's own (`www/index.html`), under a disc at its foot with how many notices are unread on
//! every network the page is on, as the notification centre counts them. The count is drawn into the icon as SVG, so
//! nothing is painted on a canvas and the browser draws it at whatever size its tab has.

use ducktape_host::runtime::notify;
use gpui_kit::App;
use wasm_bindgen::JsCast as _;
use web_sys::HtmlLinkElement;

const ICON: &str = include_str!("../../../assets/tab.svg");

const SIDE: f64 = 256.;
const RADIUS: f64 = 76.;
const RING: f64 = 16.;
const MOST: usize = 99;

pub(crate) fn follow(cx: &mut App) {
    let Some(link) = link() else {
        return;
    };
    let plain = link.href();
    let mut heard = notify::center().lock().heard();
    cx.spawn(async move |_| {
        let mut drawn = 0;
        loop {
            let unread = notify::center().lock().unread_everywhere();
            if unread != drawn {
                link.set_href(&href(&plain, unread));
                drawn = unread;
            }
            if heard.changed().await.is_err() {
                return;
            }
        }
    })
    .detach();
}

fn link() -> Option<HtmlLinkElement> {
    let document = crate::node::page().document()?;
    let link = document.query_selector("link[rel=icon]").ok()??;
    link.dyn_into().ok()
}

fn href(plain: &str, unread: usize) -> String {
    if unread == 0 {
        return plain.to_owned();
    }
    let drawn = js_sys::encode_uri_component(&counted(unread));
    format!("data:image/svg+xml,{}", String::from(drawn))
}

fn counted(unread: usize) -> String {
    let said = match unread {
        1..=MOST => unread.to_string(),
        _ => format!("{MOST}+"),
    };
    let (size, wide) = match said.len() {
        1 => (116., 2. * RADIUS),
        2 => (106., 2. * RADIUS + 34.),
        _ => (86., 2. * RADIUS + 60.),
    };
    let tall = 2. * RADIUS;
    let left = SIDE - wide;
    let top = SIDE - tall;
    let disc = format!(r#"x="{left}" y="{top}" width="{wide}" height="{tall}" rx="{RADIUS}""#);
    let around = format!(
        r#"x="{}" y="{}" width="{}" height="{}" rx="{}""#,
        left - RING,
        top - RING,
        wide + 2. * RING,
        tall + 2. * RING,
        RADIUS + RING,
    );
    let middle = left + wide / 2.;
    let line = top + RADIUS + size * 0.355;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIDE} {SIDE}"><mask id="around"><path fill="#fff" d="M0 0H{SIDE}V{SIDE}H0Z"/><rect {around}/></mask><g mask="url(#around)">{ICON}</g><rect {disc} fill="#e5484d"/><text x="{middle}" y="{line}" fill="#fff" font-family="system-ui, sans-serif" font-size="{size}" font-weight="700" text-anchor="middle">{said}</text></svg>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    fn drawn(unread: usize) -> (web_sys::Document, String) {
        let parser = web_sys::DomParser::new().expect("a parser");
        let kind = web_sys::SupportedType::ImageSvgXml;
        let svg = parser
            .parse_from_string(&counted(unread), kind)
            .expect("the icon is SVG");
        let said = svg.query_selector("text").expect("a selector");
        let said = said.and_then(|text| text.text_content());
        (svg, said.unwrap_or_default())
    }

    #[wasm_bindgen_test]
    fn the_icon_is_the_pages_own_under_the_count() {
        for (unread, says) in [
            (1, "1"),
            (12, "12"),
            (99, "99"),
            (100, "99+"),
            (4000, "99+"),
        ] {
            let (svg, said) = drawn(unread);
            assert_eq!(said, says);
            assert!(
                svg.query_selector("parsererror")
                    .expect("a selector")
                    .is_none()
            );
            assert!(
                svg.query_selector("g > svg > path")
                    .expect("a selector")
                    .is_some()
            );
        }
    }

    #[wasm_bindgen_test]
    fn with_nothing_unread_the_icon_is_the_pages_own() {
        assert_eq!(href("/app/tab.svg", 0), "/app/tab.svg");
        assert!(href("/app/tab.svg", 3).starts_with("data:image/svg+xml,"));
    }

    #[wasm_bindgen_test]
    async fn the_browser_draws_the_counted_icon() {
        let image = web_sys::HtmlImageElement::new().expect("an image");
        image.set_src(&href("", 3));
        wasm_bindgen_futures::JsFuture::from(image.decode())
            .await
            .expect("the browser reads the icon");
    }
}
