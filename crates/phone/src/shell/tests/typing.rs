//! Typing in a program's field on the phone.
use super::*;

const TYPED: &str = "phone-typing-test";

fn composer() -> view_wire::Node {
    let style = div().w_full().h(px(48.)).flex_none().style().clone();
    view_wire::Node::Field {
        options: Box::new(view_wire::InputOptions {
            label: "Message".into(),
            ..Default::default()
        }),
        id: view_wire::ElementIdWire::Name("composer".into()),
        multiline: false,
        value: String::new(),
        cursor: view_wire::TextRange::caret(0),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: "Message".into(),
        secure: false,
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        style: ducktape_host::render::test_style(style),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

fn tree_renders() -> u64 {
    ducktape_host::perf::snapshot(false)["views"][TYPED]["renders"]
        .as_u64()
        .expect("the view counts its renders")
}

#[gpui_kit::test]
fn a_letter_typed_in_a_programs_field_redraws_the_field_and_not_its_tree(cx: &mut TestAppContext) {
    let _on = ducktape_host::perf::on_for_test();
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone_of(false, cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    ducktape_host::runtime::seat_ticking_for_test(
        &shared.net.network,
        TYPED,
        320,
        &[
            view_wire::Frame {
                root: Some(view_page_of("room", 0, false, vec![composer()])),
                ..Default::default()
            },
            view_wire::Frame {
                unchanged: true,
                ..Default::default()
            },
        ],
    );
    root.update(cx, |root, cx| root.open(TYPED, cx));
    run_out(cx);
    run_out(cx);
    let field = view_tree(&root, cx)
        .read_with(cx, |tree, _| tree.first_input_for_test())
        .expect("the composer");
    let over = point(px(40.), px(look::HEADER + 24.));
    cx.simulate_click(over, gpui_kit::Modifiers::none());
    run_out(cx);
    let focused = cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window));
    assert!(focused, "a tap on the composer gave it the keys");

    cx.simulate_input("a");
    run_out(cx);
    let at_the_keyboard = tree_renders();
    for letter in ["b", "c", "d"] {
        cx.simulate_input(letter);
        run_out(cx);
    }
    let typed = field.read_with(cx, |field, _| field.value().to_string());
    ducktape_host::contract::testing::touch_first_for_test(false);
    assert_eq!(typed, "abcd");
    assert_eq!(
        tree_renders(),
        at_the_keyboard,
        "a letter rendered the whole screen again"
    );
}
