//! The elements in a browser: what a reader's press, focus and scroll on them ask, and what it finds.
use accesskit::{
    Action, ActionData, CustomAction, Live, Node, NodeId, Point, Rect, Role, Tree, TreeId,
};
use wasm_bindgen_test::*;
use web_sys::{EventInit, HtmlTextAreaElement, MouseEventInit, PointerEventInit};

use super::*;

wasm_bindgen_test_configure!(run_in_browser);

const ROOT: NodeId = NodeId(1);

type Asked = Rc<RefCell<Vec<ActionRequest>>>;

struct Desk {
    adapter: Adapter,
    on: On,
    asked: Asked,
    types: Rc<Cell<usize>>,
    typed_words: Rc<RefCell<&'static str>>,
}

/// What the page holds without a reader.
struct On {
    canvas: Element,
    overlay: HtmlElement,
    field: Rc<Field>,
}

/// The hidden field as gpui-web keeps it: an element that is typed in and one that waits.
struct Field {
    elements: [HtmlTextAreaElement; 2],
    turn: Cell<usize>,
}

impl Field {
    fn typed_in(&self) -> &HtmlTextAreaElement {
        &self.elements[self.turn.get()]
    }
}

impl TypingField for Field {
    fn element(&self) -> &HtmlElement {
        self.typed_in()
    }

    fn become_another_element(&self) {
        self.turn.set(1 - self.turn.get());
    }

    fn focus(&self) {
        self.element().focus().unwrap();
        self.elements[1 - self.turn.get()].set_value("");
    }
}

impl Drop for On {
    fn drop(&mut self) {
        self.canvas.remove();
        self.overlay.remove();
        for element in &self.field.elements {
            element.remove();
        }
    }
}

impl Desk {
    fn new() -> Self {
        Self::of(true)
    }

    fn of(is_a_touch_screen: bool) -> Self {
        let document = web_sys::window().unwrap().document().unwrap();
        let body = document.body().unwrap();
        let canvas = document.create_element("canvas").unwrap();
        body.append_child(&canvas).unwrap();
        let elements = [(); 2].map(|()| {
            let field = document.create_element("textarea").unwrap();
            body.append_child(&field).unwrap();
            field.dyn_into().unwrap()
        });
        let turn = Cell::default();
        let field = Rc::new(Field { elements, turn });
        let (asked, types) = (Asked::default(), Rc::new(Cell::new(0)));
        let (asks, typed) = (asked.clone(), types.clone());
        let typed_words = Rc::new(RefCell::new(""));
        let (words, written_in) = (typed_words.clone(), field.clone());
        let overlay = overlay(&canvas).unwrap();
        let adapter = Adapter::new(
            &overlay,
            &canvas,
            field.clone(),
            move |request| asks.borrow_mut().push(request),
            is_a_touch_screen
                .then(|| -> Box<dyn Fn()> { Box::new(move || typed.set(typed.get() + 1)) }),
            move || written_in.typed_in().set_value(&words.borrow()),
        );
        Self {
            adapter: adapter.unwrap(),
            on: On {
                canvas,
                overlay,
                field,
            },
            asked,
            types,
            typed_words,
        }
    }

    fn tell(&self, nodes: Vec<(u64, Node)>, focus: u64) {
        let mut window = Node::new(Role::Window);
        let held: Vec<NodeId> = nodes
            .iter()
            .flat_map(|(_, node)| node.children().iter().copied())
            .collect();
        let ids = nodes.iter().map(|(id, _)| NodeId(*id));
        window.set_children(ids.filter(|id| !held.contains(id)).collect::<Vec<_>>());
        let nodes = nodes.into_iter().map(|(id, node)| (NodeId(id), node));
        let update = TreeUpdate {
            nodes: std::iter::once((ROOT, window)).chain(nodes).collect(),
            tree: Some(Tree::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: NodeId(focus),
        };
        self.adapter.update(update).unwrap();
    }

    fn element(&self, id: &str) -> HtmlElement {
        let element = self.adapter.held.document.get_element_by_id(id);
        element
            .unwrap_or_else(|| panic!("no {id}"))
            .dyn_into()
            .unwrap()
    }

    fn focused(&self) -> String {
        let element = self.adapter.held.document.active_element();
        element.expect("something has it").id()
    }

    fn asked(&self) -> Vec<(Action, u64)> {
        let asked = self.asked.take();
        (asked.into_iter())
            .map(|asked| (asked.action, asked.target_node.0))
            .collect()
    }
}

fn named(role: Role, label: &str) -> Node {
    let mut node = Node::new(role);
    node.set_label(label);
    node.add_action(Action::Focus);
    node
}

fn button(label: &str) -> Node {
    let mut button = named(Role::Button, label);
    button.add_action(Action::Click);
    button
}

fn text(words: &str) -> Node {
    let mut text = Node::new(Role::Label);
    text.set_value(words);
    text
}

async fn next_frame() {
    let frame = js_sys::Promise::new(&mut |done, _| {
        let window = web_sys::window().unwrap();
        window.request_animation_frame(&done).unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(frame).await.unwrap();
}

fn press(element: &HtmlElement, by: &str, pressure: f32) {
    point(element, by, pressure);
    click(element);
}

fn point(element: &HtmlElement, by: &str, pressure: f32) {
    for (kind, pressure) in [("pointerdown", pressure), ("pointerup", 0.)] {
        let says = PointerEventInit::new();
        says.set_bubbles(true);
        says.set_pointer_type(by);
        says.set_pressure(pressure);
        let event = PointerEvent::new_with_event_init_dict(kind, &says).unwrap();
        element.dispatch_event(&event).unwrap();
    }
}

fn click(element: &HtmlElement) {
    let says = MouseEventInit::new();
    says.set_bubbles(true);
    says.set_detail(1);
    let click = MouseEvent::new_with_mouse_event_init_dict("click", &says).unwrap();
    element.dispatch_event(&click).unwrap();
}

#[wasm_bindgen_test]
fn a_press_is_the_readers_or_the_canvass_and_never_both() {
    let desk = Desk::new();
    let mut row = named(Role::Group, "Kim: Hello");
    row.push_custom_action(CustomAction {
        id: 7,
        description: "Message actions".into(),
    });
    let nodes = vec![(2, button("Send")), (3, text("Hello")), (4, row)];
    desk.tell(nodes, 1);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let hears = heard.clone();
    let canvas = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        hears.borrow_mut().push(event.type_());
    });
    for kind in ["pointerdown", "pointerup"] {
        let canvas = canvas.as_ref().unchecked_ref();
        let overlay = &desk.on.overlay;
        overlay
            .add_event_listener_with_callback(kind, canvas)
            .unwrap();
    }
    let send = desk.element("ax-2");
    press(&send, "mouse", 0.5);
    assert_eq!(desk.asked(), []);
    assert_eq!(heard.take(), ["pointerdown", "pointerup"]);

    press(&send, "touch", 0.5);
    assert_eq!(desk.asked(), [], "a sighted person's finger");
    assert_eq!(heard.take(), ["pointerdown", "pointerup"]);

    press(&send, "mouse", 0.);
    assert_eq!(desk.asked(), [(Action::Click, 2)], "Chromium's");
    assert_eq!(heard.take(), Vec::<String>::new());

    send.click();
    assert_eq!(
        desk.asked(),
        [(Action::Click, 2)],
        "with no pointer's events"
    );
    desk.element("ax-3").click();
    assert_eq!(desk.asked(), [], "words are not pressed");

    press(&desk.element("ax-4-do7"), "touch", 0.5);
    assert_eq!(heard.take(), Vec::<String>::new());
    let asked = desk.asked.take();
    let action = |asked: &ActionRequest| (asked.action, asked.target_node, asked.data.clone());
    let data = Some(ActionData::CustomAction(7));
    assert_eq!(
        asked.iter().map(action).collect::<Vec<_>>(),
        [(Action::CustomAction, NodeId(4), data)],
        "a finger that comes down there is an iPhone's reader's"
    );
}

#[wasm_bindgen_test]
fn a_fingers_click_presses_nothing_that_came_where_it_was_lifted() {
    let desk = Desk::new();
    desk.tell(vec![(2, button("Back"))], 1);
    point(&desk.element("ax-2"), "touch", 0.5);
    desk.tell(vec![(3, button("Networks"))], 1);
    let networks = desk.element("ax-3");
    click(&networks);
    assert_eq!(desk.asked(), [], "the canvas heard it on Back");

    point(&networks, "touch", 0.5);
    let bubbles = EventInit::new();
    bubbles.set_bubbles(true);
    let end = Event::new_with_event_init_dict("touchend", &bubbles).unwrap();
    networks.dispatch_event(&end).unwrap();
    click(&networks);
    assert_eq!(
        desk.asked(),
        [(Action::Click, 3)],
        "a finger whose end was heard brings no click: this one is a reader's"
    );
}

#[wasm_bindgen_test]
fn the_focus_of_the_page_is_gpuis() {
    let desk = Desk::new();
    let mut name = named(Role::TextInput, "Name");
    name.set_placeholder("Kim");
    let nodes = || vec![(2, button("Send")), (3, name.clone())];
    desk.tell(nodes(), 1);
    assert_eq!(
        desk.adapter.held.document.active_element().as_ref(),
        Some(desk.on.overlay.as_ref())
    );
    let says = |attribute| desk.on.field.element().get_attribute(attribute);
    assert_eq!(says("aria-hidden").as_deref(), Some("true"));
    desk.tell(nodes(), 2);
    assert_eq!(desk.focused(), "ax-2");
    assert_eq!(desk.asked(), [], "it is where gpui has it");

    desk.tell(nodes(), 3);
    assert_eq!(desk.focused(), FIELD);
    assert_eq!(says("aria-label").as_deref(), Some("Name"));
    assert_eq!(says("aria-placeholder").as_deref(), Some("Kim"));
    assert_eq!(says("aria-hidden"), None);
    assert_eq!(
        desk.element("ax-3").get_attribute("aria-owns").as_deref(),
        Some(FIELD)
    );

    desk.element("ax-2").focus().unwrap();
    assert_eq!(desk.asked(), [(Action::Focus, 2)], "a reader moved it");
    desk.tell(nodes(), 2);
    assert_eq!(says("aria-label"), None);
    desk.element("ax-3-face").click();
    assert_eq!(desk.focused(), FIELD);
    assert_eq!(desk.asked(), [(Action::Focus, 3)]);
    assert_eq!(desk.types.get(), 1, "and its keyboard opens in the press");
    desk.tell(nodes(), 2);
    assert_eq!(desk.focused(), FIELD, "the keys come to it later");
    assert_eq!(says("aria-label").as_deref(), Some("Name"));
    desk.element("ax-2").focus().unwrap();
    desk.adapter.focus().unwrap();
    assert_eq!(
        desk.focused(),
        "ax-2",
        "they never came, and the reader went on"
    );
}

#[wasm_bindgen_test]
fn the_focus_goes_to_another_element_for_each_field_typed_in() {
    let desk = Desk::new();
    let field = |label, words| {
        let mut field = named(Role::TextInput, label);
        field.set_value(words);
        field
    };
    let tell = |name, city, focus| {
        desk.typed_words
            .replace(if focus == 2 { name } else { city });
        desk.tell(
            vec![(2, field("Name", name)), (3, field("City", city))],
            focus,
        );
        let has: HtmlTextAreaElement = desk.element(FIELD).dyn_into().unwrap();
        assert_eq!(desk.focused(), FIELD);
        assert_eq!(&has, desk.on.field.typed_in());
        let label = has.get_attribute("aria-label").unwrap();
        ((label, has.value()), has)
    };
    let says = |label: &str, words: &str| (label.to_owned(), words.to_owned());
    let (said, name) = tell("Kim", "", 2);
    assert_eq!(said, says("Name", "Kim"));
    let (said, typed_on) = tell("Kim Lee", "Seoul", 2);
    assert_eq!(said, says("Name", "Kim Lee"));
    assert_eq!(name, typed_on, "or an input method would be broken off");

    let (said, city) = tell("Kim Lee", "Seoul", 3);
    assert_eq!(said, says("City", "Seoul"));
    assert_ne!(name, city, "a browser tells of a focus that moves alone");
    assert_eq!(
        (name.id(), name.get_attribute("aria-label")),
        Default::default()
    );
    assert_eq!(name.value(), "");
    let (said, emptied) = tell("Kim Lee", "", 3);
    assert_eq!(said, says("City", ""), "sent, and the field is empty");
    assert_eq!(city, emptied);

    assert_eq!(desk.asked(), [], "gpui moved it");

    desk.element("ax-2-face").click();
    let pressed: HtmlTextAreaElement = desk.element(FIELD).dyn_into().unwrap();
    assert_ne!(pressed, city);
    assert_eq!(
        desk.focused(),
        FIELD,
        "a phone opens a keyboard in the press"
    );
    let (said, name) = tell("Kim Lee", "", 2);
    assert_eq!(said, says("Name", "Kim Lee"));
    assert_eq!(name, pressed, "gpui came after it");
}

#[wasm_bindgen_test]
fn a_field_come_to_never_holds_the_words_of_the_one_before() {
    for is_a_touch_screen in [false, true] {
        let desk = Desk::of(is_a_touch_screen);
        let gpui_types_in = |field: u64| {
            desk.typed_words
                .replace(if field == 2 { "Kim" } else { "Seoul" });
            field
        };
        let tell = |sent, focus| {
            let mut name = named(Role::TextInput, "Name");
            name.set_value("Kim");
            let mut city = named(Role::TextInput, "City");
            city.set_value("Seoul");
            desk.tell(vec![(2, name), (3, city), (4, text(sent))], focus);
        };
        let told = || {
            let has: HtmlTextAreaElement = desk.element(FIELD).dyn_into().unwrap();
            assert_eq!(desk.focused(), FIELD);
            (has.get_attribute("aria-label").unwrap(), has.value())
        };
        let says = |label: &str, words: &str| (label.to_owned(), words.to_owned());
        tell("", gpui_types_in(2));
        assert_eq!(told(), says("Name", "Kim"));
        tell("", gpui_types_in(3));
        assert_eq!(told(), says("City", "Seoul"), "Tab went to it");

        let until_gpui_comes = match is_a_touch_screen {
            true => says("Name", ""),
            false => says("City", "Seoul"),
        };
        desk.element("ax-2-face").click();
        assert_eq!(told(), until_gpui_comes);
        tell("Sent", 3);
        assert_eq!(told(), until_gpui_comes, "something else is drawn first");
        tell("Sent", gpui_types_in(2));
        assert_eq!(told(), says("Name", "Kim"));
    }
}

#[wasm_bindgen_test]
fn the_hidden_field_says_what_it_is_as_the_keys_come() {
    let desk = Desk::new();
    desk.tell(vec![(3, named(Role::TextInput, "Name"))], 1);
    let says = |attribute| desk.on.field.element().get_attribute(attribute);
    assert_eq!(says("aria-hidden").as_deref(), Some("true"));
    desk.on.field.focus();
    assert_eq!(says("aria-hidden"), None, "or Chromium hides it no more");
}

#[wasm_bindgen_test]
fn the_focus_gpui_moved_asks_nothing() {
    let desk = Desk::new();
    let mut send = button("Send");
    send.push_child(NodeId(3));
    let mut words = text("Send");
    words.set_label("Send");
    desk.tell(vec![(2, send), (3, words)], 3);
    assert_eq!(desk.focused(), "ax-2", "the control the words are in");
    assert_eq!(desk.asked(), []);
}

#[wasm_bindgen_test]
fn what_takes_text_and_has_no_node_keeps_the_keys() {
    let desk = Desk::new();
    desk.adapter.set_typing(true).unwrap();
    desk.tell(vec![(2, button("Send"))], 1);
    assert_eq!(desk.focused(), FIELD);
    desk.adapter.set_typing(false).unwrap();
    assert_ne!(desk.focused(), FIELD);
}

#[wasm_bindgen_test]
async fn a_status_is_there_before_its_words() {
    let desk = Desk::new();
    let status = |words| {
        let mut status = named(Role::Status, words);
        status.set_live(Live::Polite);
        status
    };
    desk.tell(Vec::new(), 1);
    desk.tell(vec![(2, status("Connected"))], 1);
    assert_eq!(
        desk.element("ax-2").text_content().as_deref(),
        Some("Connected")
    );
    desk.tell(vec![(2, status("Connected")), (3, status("Sent"))], 1);
    assert_eq!(desk.element("ax-3").text_content().as_deref(), Some(""));
    next_frame().await;
    assert_eq!(desk.element("ax-3").text_content().as_deref(), Some("Sent"));
}

#[wasm_bindgen_test]
async fn the_keys_come_to_what_is_put_there_a_frame_later() {
    let desk = Desk::new();
    desk.tell(vec![(2, button("Send"))], 2);
    let mut refused = Node::new(Role::Status);
    refused.push_child(NodeId(4));
    let again = button("Try again");
    desk.tell(vec![(2, button("Send")), (3, refused), (4, again)], 4);
    assert_eq!(desk.focused(), "ax-2", "the other is not there yet");
    next_frame().await;
    assert_eq!(desk.focused(), "ax-4");
}

#[wasm_bindgen_test]
fn a_dialog_that_closes_leaves_a_reader_where_it_was_opened() {
    let desk = Desk::new();
    let mut message = named(Role::Group, "Kim: Hello");
    message.push_custom_action(CustomAction {
        id: 7,
        description: "Message actions".into(),
    });
    let mut dialog = named(Role::Dialog, "Message actions");
    dialog.set_modal();
    let room = || vec![(4, message.clone())];
    desk.tell(room(), 1);
    press(&desk.element("ax-4-do7"), "touch", 0.5);
    desk.tell(vec![(4, message.clone()), (9, dialog)], 9);
    assert_eq!(desk.focused(), "ax-9");
    desk.asked();
    desk.tell(room(), 1);
    assert_eq!(desk.focused(), "ax-4-do7", "gpui's focus is nowhere");
    assert_eq!(desk.asked(), [], "and stays there");
}

#[wasm_bindgen_test]
fn words_said_again_behind_a_dialog_come_as_a_new_element() {
    let desk = Desk::new();
    let mut dialog = named(Role::Dialog, "Settings");
    dialog.set_modal();
    desk.tell(vec![(9, dialog.clone())], 1);
    let said = |id| {
        desk.tell(
            vec![(id, named(Role::Status, "Copied")), (9, dialog.clone())],
            1,
        );
        let said = desk.element(SPEAKER).first_element_child();
        said.expect("the page said nothing")
    };
    let (first, again) = (said(2), said(3));
    assert_eq!(again.text_content().as_deref(), Some("Copied"));
    assert_ne!(first, again, "a browser leaves out the same words");
    assert_eq!(
        desk.element("ax-9").get_attribute("aria-owns").as_deref(),
        Some(SPEAKER)
    );
}

#[wasm_bindgen_test]
fn what_the_page_speaks_moves_nothing_off_what_is_drawn() {
    let desk = Desk::new();
    let mut copy = button("Copy");
    copy.set_bounds(Rect {
        x0: 10.,
        y0: 20.,
        x1: 50.,
        y1: 40.,
    });
    desk.tell(vec![(2, copy.clone())], 1);
    let top = || {
        let canvas = desk.on.canvas.get_bounding_client_rect().top();
        desk.element("ax-2").get_bounding_client_rect().top() - canvas
    };
    let drawn = top();
    copy.set_children([NodeId(3)]);
    desk.tell(vec![(2, copy), (3, named(Role::Status, "Copied"))], 1);
    assert_eq!(
        desk.element(SPEAKER).text_content().as_deref(),
        Some("Copied")
    );
    assert_eq!(top(), drawn);
}

fn rows(by: f64) -> Vec<(u64, Node)> {
    let at = |node: &mut Node, y0, y1| {
        node.set_bounds(Rect {
            x0: 0.,
            y0,
            x1: 100.,
            y1,
        })
    };
    let mut list = Node::new(Role::GenericContainer);
    list.set_clips_children();
    list.set_children((10..20).map(NodeId).collect::<Vec<_>>());
    at(&mut list, 0., 100.);
    let row = |id: u64| {
        let mut row = text(&format!("row {id}"));
        let top = (id - 10) as f64 * 40. - by;
        at(&mut row, top, top + 40.);
        (id, row)
    };
    std::iter::once((2, list))
        .chain((10..20).map(row))
        .collect()
}

#[wasm_bindgen_test]
async fn a_scroll_on_the_page_is_asked_and_goes_no_further_than_gpui_does() {
    let desk = Desk::new();
    desk.tell(rows(0.), 1);
    let list = desk.element("ax-2");
    desk.element("ax-13").scroll_into_view();
    let to = list.scroll_top();
    assert!(to >= 60, "it brought the row into sight: {to}");
    next_frame().await;
    next_frame().await;
    let asked = desk.asked.take();
    let scale = web_sys::window().unwrap().device_pixel_ratio();
    let y = -f64::from(to) * scale;
    let point = ActionData::ScrollToPoint(Point { x: 0., y });
    assert_eq!(asked[0].data, Some(point));

    desk.tell(rows(f64::from(to)), 1);
    assert_eq!(list.scroll_top(), to);
    next_frame().await;
    assert_eq!(desk.asked(), [], "it is where gpui has it");

    list.set_scroll_top(to + 100);
    for _ in 0..4 {
        next_frame().await;
    }
    assert_eq!(desk.asked()[0], (Action::ScrollToPoint, 10));
    assert_eq!(list.scroll_top(), to, "gpui had no room");
}

#[wasm_bindgen_test]
fn what_stays_is_not_moved() {
    let desk = Desk::new();
    let all = |ids: &[u64]| {
        ids.iter()
            .map(|id| (*id, button("Row")))
            .collect::<Vec<_>>()
    };
    desk.tell(all(&[2, 3, 4]), 3);
    let kept = desk.element("ax-3");
    for ids in [&[3, 4][..], &[5, 3, 4], &[5, 6, 3], &[3]] {
        desk.tell(all(ids), 3);
        let root = desk.element("ax-1").children();
        let held = (0..root.length())
            .filter_map(|at| root.item(at))
            .map(|row| row.id());
        let wanted: Vec<_> = ids.iter().map(|id| format!("ax-{id}")).collect();
        assert_eq!(held.collect::<Vec<_>>(), wanted);
        assert!(kept.is_same_node(Some(&desk.element("ax-3"))));
        assert_eq!(desk.focused(), "ax-3");
    }
}

#[wasm_bindgen_test]
fn words_and_what_stands_in_their_place() {
    let desk = Desk::new();
    let with = |children: &[u64], words| {
        let mut row = Node::new(Role::ListItem);
        row.set_label(words);
        row.set_children(children.iter().map(|id| NodeId(*id)).collect::<Vec<_>>());
        row
    };
    let row = || desk.element("ax-2").text_content().unwrap();
    desk.tell(vec![(2, with(&[], "none"))], 1);
    assert_eq!(row(), "none");
    desk.tell(vec![(2, with(&[3], "one")), (3, text("one"))], 1);
    assert_eq!(row(), "one");
    desk.tell(vec![(2, with(&[], "none"))], 1);
    assert_eq!(row(), "none");
}

#[wasm_bindgen_test]
fn nothing_is_left_when_it_goes() {
    let desk = Desk::new();
    desk.tell(vec![(2, named(Role::TextInput, "Name"))], 2);
    let Desk { adapter, on, .. } = desk;
    let shown = on.overlay.get_bounding_client_rect();
    assert!(shown.width() > 0. && on.overlay.child_element_count() == 2);
    drop(adapter);
    let shown = on.overlay.get_bounding_client_rect();
    assert!(shown.width() == 0. && on.overlay.child_element_count() == 0);
    let said = ["id", "role", "aria-label"].map(|said| on.field.element().has_attribute(said));
    assert_eq!(said, [false; 3]);
}
