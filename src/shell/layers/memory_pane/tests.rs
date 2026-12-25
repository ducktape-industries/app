//! Memory owner rows rendered from an explicit reading.

use super::{Group, Ink, Owned, page};
use crate::shell::panes_tests::draw;
use gpui_kit::{Context, IntoElement, Render, TestAppContext, Window};

struct Page(Vec<Owned>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        page(
            None,
            &self.0,
            None,
            |_| {},
            360.,
            &Ink::of(design::Look::default(), false),
            ducktape_host::locale::Tongue::English,
        )
    }
}

#[gpui_kit::test]
fn prepared_code_is_rendered_from_the_supplied_reading(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, native) = cx.add_window_view(|_, _| {
        Page(vec![Owned {
            group: Group::PreparedCode,
            name: "prepared program".to_owned(),
            bytes: 2 * 1024 * 1024,
            resident: None,
            clean: false,
        }])
    });
    native.update(|_, cx| ducktape_host::ax::natives::serve(cx));
    let nodes = native.update(draw);
    let nodes = nodes.as_array().unwrap();
    for (id, name) in [
        ("memory/prepared", "PREPARED WASM · NATIVE HEAP · 2.0 MiB"),
        ("memory/prepared/0/name", "prepared program"),
        ("memory/prepared/0/value", "2.0 MiB"),
    ] {
        let node = nodes
            .iter()
            .find(|node| node["id"].as_str().is_some_and(|seen| seen.ends_with(id)))
            .unwrap_or_else(|| panic!("missing {id} in {nodes:?}"));
        assert_eq!(node["name"], name);
    }
}
