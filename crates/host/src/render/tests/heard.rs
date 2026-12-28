//! What a reader hears of a view's nodes: the tree the platform is handed, not what the view wrote.

use super::*;
use gpui_kit::{FocusHandle, Role, VisualTestContext};
use serde_json::Value;

pub(super) struct Told {
    nodes: serde_json::Map<String, Value>,
    focus: Option<String>,
}

pub(super) fn told_to_a_reader(native: &mut VisualTestContext) -> Told {
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    let json = native.update(|window, _| window.debug_a11y_tree_json());
    let mut tree: Value = serde_json::from_str(&json.expect("a tree")).unwrap();
    let focus = ["active_descendant_focus", "gpui_focus"]
        .into_iter()
        .find_map(|key| tree[key].as_str());
    Told {
        focus: focus.map(str::to_owned),
        nodes: tree["nodes"].as_object_mut().map(std::mem::take).unwrap(),
    }
}

impl Told {
    pub(super) fn focused(&self) -> Option<&Value> {
        self.focus.as_ref().map(|id| &self.nodes[id]["aria"])
    }

    pub(super) fn named(&self, label: &str) -> &Value {
        let mut nodes = self.nodes.values().map(|node| &node["aria"]);
        nodes.find(|aria| aria["label"] == label).unwrap()
    }

    /// Each node's role and words, in the order they are read, those with no words left out.
    pub(super) fn read_aloud(&self) -> Vec<String> {
        let is_a_child = |id: &String| {
            let mut children = self
                .nodes
                .values()
                .filter_map(|node| node["children"].as_array());
            children.any(|children| children.iter().any(|child| child == id))
        };
        let root = self.nodes.keys().find(|id| !is_a_child(id)).unwrap();
        let mut lines = Vec::new();
        self.read_from(root, &mut lines);
        lines
    }

    fn read_from(&self, id: &str, lines: &mut Vec<String>) {
        let node = &self.nodes[id];
        let aria = &node["aria"];
        let words = aria["label"].as_str().or_else(|| aria["value"].as_str());
        let role = aria["role"].as_str().unwrap();
        lines.extend(words.map(|words| format!("{role} {words}")));
        for child in node["children"].as_array().into_iter().flatten() {
            self.read_from(child.as_str().unwrap(), lines);
        }
    }

    fn runs_of(&self, id: &str) -> String {
        let children = self.nodes[id]["children"].as_array();
        (children.into_iter().flatten())
            .map(|child| &self.nodes[child.as_str().unwrap()]["aria"])
            .filter(|aria| aria["role"] == "TextRun")
            .filter_map(|aria| aria["value"].as_str())
            .collect()
    }
}

fn opened(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> VisualTestContext {
    let (_, mut native) = super::typed::seated(root, cx);
    native.update(|window, _| window.simulate_a11y());
    native
}

fn with(mut node: wire::Node, role: Role, label: Option<&str>) -> wire::Node {
    let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node else {
        unreachable!()
    };
    let interactivity = interactivity.get_or_insert_default();
    interactivity.role = Some(role);
    interactivity.aria.label = label.map(Into::into);
    node
}

#[gpui_kit::test]
fn a_reader_hears_what_is_typed_in_the_field_that_has_the_keys(cx: &mut gpui_kit::TestAppContext) {
    let mut field = input("Name", false, false);
    let wire::Node::Field { options, .. } = &mut field else {
        unreachable!()
    };
    options.required = true;
    let (tree, mut native) = super::typed::seated(container("form", [field]), cx);
    native.update(|window, _| window.simulate_a11y());
    assert!(told_to_a_reader(&mut native).focused().is_none());
    let state = super::typed::focused(&tree, &mut native);
    for (keys, value, caret) in [
        ("end", "hunter2", 7),
        ("x", "hunter2x", 8),
        ("left", "hunter2x", 7),
        ("shift-left", "hunter2x", 6),
        ("backspace", "hunterx", 6),
    ] {
        native.simulate_keystrokes(keys);
        let told = told_to_a_reader(&mut native);
        let field = told.focused().expect("the field has the reader's focus");
        assert_eq!(field["role"], "TextInput", "{keys}");
        assert_eq!(field["label"], "Name");
        assert_eq!(field["value"], value, "{keys}");
        assert_eq!(field["required"], true, "its runs leave the rest it says");
        assert_eq!(field["text_selection"][1], caret, "{keys}");
        assert_eq!(told.runs_of(told.focus.as_ref().unwrap()), value);
    }
    assert_eq!(super::typed::value(&state, &mut native), "hunterx");
}

#[gpui_kit::test]
fn a_secret_field_has_the_readers_focus_and_says_no_text(cx: &mut gpui_kit::TestAppContext) {
    let root = container("form", [input("Password", true, false)]);
    let (tree, mut native) = super::typed::seated(root, cx);
    native.update(|window, _| window.simulate_a11y());
    super::typed::focused(&tree, &mut native);
    let told = told_to_a_reader(&mut native);
    let field = told.focused().expect("the field has the reader's focus");
    assert_eq!(field["role"], "PasswordInput");
    assert!(field["value"].is_null() && field["text_selection"].is_null());
    assert_eq!(told.runs_of(told.focus.as_ref().unwrap()), "");
}

#[gpui_kit::test]
fn what_one_thing_shows_is_read_with_it_and_not_again(cx: &mut gpui_kit::TestAppContext) {
    let mut send = button("send", "Send");
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut send {
        let spinner = container("spinner", [text("dots", "...")]);
        let spinner = with(spinner, Role::ProgressIndicator, Some("Busy"));
        *children = vec![spinner, text("send-label", "Send")];
    }
    let status = with(
        container("status", [text("said", "Saved")]),
        Role::Status,
        None,
    );
    let digits = container("count", [text("tens", "4"), text("ones", "2")]);
    let counted = with(digits, Role::Label, Some("42"));
    let heading = with(
        container("title", [text("title-text", "Members")]),
        Role::Heading,
        None,
    );
    let mut native = opened(container("page", [heading, send, status, counted]), cx);
    let told = told_to_a_reader(&mut native);
    let mut lines = told.read_aloud();
    lines.retain(|line| !line.starts_with("Window"));
    assert_eq!(
        lines,
        ["Heading Members", "Button Send", "Status Saved", "Label 42"]
    );
}

#[gpui_kit::test]
fn what_a_button_answers_a_press_with_is_heard(cx: &mut gpui_kit::TestAppContext) {
    let mut copy = button("copy", "Copy link");
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut copy {
        let answer = container("answer", [text("answer-text", "Link copied")]);
        *children = vec![with(answer, Role::Status, None), text("words", "Copy")];
    }
    let mut native = opened(container("page", [copy]), cx);
    let mut lines = told_to_a_reader(&mut native).read_aloud();
    lines.retain(|line| !line.starts_with("Window"));
    assert_eq!(lines, ["Button Copy link", "Status Link copied"]);
}

#[gpui_kit::test]
fn a_message_that_draws_no_words_is_named_and_valued_by_those_given_it_either_way(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut reading = with(container("reading", []), Role::Status, None);
    reading.interactivity_mut().unwrap().aria.value = Some("Reading the agents".into());
    let refused = with(container("refused", []), Role::Alert, Some("Not sent"));
    let mut native = opened(container("page", [reading, refused]), cx);
    let told = told_to_a_reader(&mut native);
    for words in ["Reading the agents", "Not sent"] {
        assert_eq!(told.named(words)["value"], words);
    }
}

#[gpui_kit::test]
fn a_message_said_whole_by_its_article_is_not_read_again(cx: &mut gpui_kit::TestAppContext) {
    let words = [
        text("who", "Ada"),
        text("when", "12:04"),
        text("said", "The build is green"),
    ];
    let message = with(
        container("message", words),
        Role::Article,
        Some("Ada, 12:04, The build is green"),
    );
    let mut native = opened(container("page", [message]), cx);
    let mut lines = told_to_a_reader(&mut native).read_aloud();
    lines.retain(|line| !line.starts_with("Window"));
    assert_eq!(lines, ["Article Ada, 12:04, The build is green"]);
}

#[gpui_kit::test]
fn what_only_the_pointer_shows_is_neither_heard_nor_stopped_at(cx: &mut gpui_kit::TestAppContext) {
    let under_the_pointer = div().invisible().style().clone();
    let acts = [button("reply", "Reply"), button("more", "More")];
    let strip = container_with_style("strip", under_the_pointer, acts);
    let before = button("before", "Before");
    let after = button("after", "After");
    let mut native = opened(container("page", [before, strip, after]), cx);
    let mut lines = told_to_a_reader(&mut native).read_aloud();
    lines.retain(|line| !line.starts_with("Window"));
    assert_eq!(lines, ["Button Before", "Button After"]);
    for said in ["Before", "After", "Before"] {
        native.update(|window, cx| window.focus_next(cx));
        let told = told_to_a_reader(&mut native);
        assert_eq!(told.focused().unwrap()["label"], said);
    }
}

#[gpui_kit::test]
fn a_name_made_of_what_is_drawn_has_no_word_drawn_unseen(cx: &mut gpui_kit::TestAppContext) {
    let unseen = || div().invisible().style().clone();
    let counted = |id: &str, words: &str, count: &str, style: gpui_kit::StyleRefinement| {
        let count = wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(style),
            interactivity: None,
            children: vec![text("count", count)],
        });
        container(id, [text("words", words), count])
    };
    let page = |count: &str, style: gpui_kit::StyleRefinement| {
        let title = with(
            counted("title", "Change", "0", unseen()),
            Role::Heading,
            None,
        );
        let mut tab = with(counted("files", "Files", count, style), Role::Tab, None);
        tab.interactivity_mut().unwrap().on_click = Some(1);
        let tabs = with(container("tabs", [tab]), Role::TabList, Some("Parts"));
        container("page", [title, tabs])
    };
    let (tree, mut native) = super::typed::seated(page("0", unseen()), cx);
    native.update(|window, _| window.simulate_a11y());
    let is_read_and_inspected_as = |name: &str, native: &mut VisualTestContext| {
        let mut lines = told_to_a_reader(native).read_aloud();
        lines.retain(|line| !line.starts_with("Window"));
        let tab = format!("Tab {name}");
        assert_eq!(lines, ["Heading Change", "TabList Parts", tab.as_str()]);
        let nodes = native.update(|_, cx| tree.read(cx).inspect(cx));
        let tab = nodes.iter().find(|node| node.path == "page/tabs/files");
        assert_eq!(tab.unwrap().label.as_deref(), Some(name));
    };
    is_read_and_inspected_as("Files", &mut native);
    let read = page("1", Default::default());
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(read, &[], cx)));
    is_read_and_inspected_as("Files 1", &mut native);
}

#[gpui_kit::test]
fn a_scroller_called_by_its_first_words_passes_those_drawn_unseen(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut scrolls = div().w_full().h(px(100.));
    scrolls.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let unseen = div().invisible().style().clone();
    let room = container_with_style("room", unseen, [text("kept", "0")]);
    let words = [room, text("words", "The plan")];
    let scroller = container_with_style("scroller", scrolls.style().clone(), words);
    let mut native = opened(container("page", [scroller]), cx);
    let mut lines = told_to_a_reader(&mut native).read_aloud();
    lines.retain(|line| !line.starts_with("Window"));
    assert_eq!(lines, ["Group The plan", "Label The plan"]);
}

#[gpui_kit::test]
fn a_list_its_view_did_not_name_is_not_named_by_all_it_holds(cx: &mut gpui_kit::TestAppContext) {
    let row = |key: &str, words: &str| {
        let row = container(key, [text(&format!("{key}-text"), words)]);
        with(row, Role::ListItem, None)
    };
    let rows = [row("ada", "Ada"), row("bea", "Bea")];
    let list = with(container("list", rows), Role::List, None);
    let mut native = opened(container("page", [list]), cx);
    let told = told_to_a_reader(&mut native);
    let list = (told.nodes.values()).find(|node| node["aria"]["role"] == "List");
    assert!(list.unwrap()["aria"]["label"].is_null());
}

#[gpui_kit::test]
fn a_place_is_told_from_zero_and_how_many_there_are_on_the_list(cx: &mut gpui_kit::TestAppContext) {
    let mut title = with(
        container("title", [text("words", "Files")]),
        Role::Heading,
        Some("Files"),
    );
    title.interactivity_mut().unwrap().aria.level = Some(2);
    let rows = ["Notes", "Plans", "Reports"].into_iter().zip(1..);
    let rows = rows.map(|(name, place)| {
        let mut row = with(container(name, []), Role::ListBoxOption, Some(name));
        let aria = &mut row.interactivity_mut().unwrap().aria;
        aria.position_in_set = Some(place);
        aria.size_of_set = Some(3);
        row
    });
    let list = with(container("list", rows), Role::ListBox, Some("Files"));
    let mut native = opened(container("root", [title, list]), cx);
    let told = told_to_a_reader(&mut native);
    let of_role = |role: &str| {
        let nodes = told.nodes.values().map(|node| &node["aria"]);
        nodes
            .filter(|aria| aria["role"] == role)
            .collect::<Vec<_>>()
    };
    assert_eq!(of_role("Heading")[0]["level"], 1);
    assert_eq!(of_role("ListBox")[0]["size_of_set"], 3);
    let place = |name: &str| {
        let rows = of_role("ListBoxOption");
        let row = rows.into_iter().find(|aria| aria["label"] == name);
        row.unwrap()["position_in_set"].clone()
    };
    assert_eq!(["Notes", "Plans", "Reports"].map(place), [0, 1, 2]);
}

#[gpui_kit::test]
fn a_list_still_being_read_says_each_rows_place_and_no_total(cx: &mut gpui_kit::TestAppContext) {
    let mut rows = super::uniform_list::uniform_node("rows", 3, 0..3);
    let wire::Node::UniformList { children, .. } = &mut rows else {
        unreachable!()
    };
    for (row, place) in children.iter_mut().zip(1..) {
        *row = with(row.clone(), Role::ListBoxOption, Some("A commit"));
        row.interactivity_mut().unwrap().aria.position_in_set = Some(place);
    }
    let list = with(container("list", [rows]), Role::ListBox, Some("Commits"));
    let mut native = opened(container("root", [list]), cx);
    let told = told_to_a_reader(&mut native);
    let said = |role: &str, what: &str| {
        let nodes = told.nodes.values().map(|node| &node["aria"]);
        let nodes = nodes.filter(|aria| aria["role"] == role);
        let mut said: Vec<_> = nodes.map(|aria| aria[what].as_u64()).collect();
        said.sort();
        said
    };
    let places = [Some(0), Some(1), Some(2)];
    assert_eq!(said("ListBoxOption", "position_in_set"), places);
    assert_eq!(said("ListBoxOption", "size_of_set"), [None; 3]);
    assert_eq!(said("ListBox", "size_of_set"), [None]);
}

#[gpui_kit::test]
fn a_paragraph_with_no_link_in_it_is_heard(cx: &mut gpui_kit::TestAppContext) {
    let mut paragraph = rich();
    let wire::Node::RichText {
        text,
        clickable_ranges,
        on_click,
        ..
    } = &mut paragraph
    else {
        unreachable!()
    };
    *text = "The network keeps what it is given.".into();
    (*clickable_ranges, *on_click) = (Vec::new(), None);
    let mut native = opened(container("page", [paragraph]), cx);
    let lines = told_to_a_reader(&mut native).read_aloud();
    assert!(
        lines.contains(&"Label The network keeps what it is given.".to_owned()),
        "{lines:?}"
    );
}

struct Beside {
    field: FocusHandle,
    elsewhere: FocusHandle,
}

impl Render for Beside {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let stop = |id: &'static str, focus: &FocusHandle| {
            (div().id(id).role(Role::TextInput).aria_label(id)).track_focus(focus)
        };
        let row = |id: &'static str| div().id(id).role(Role::ListBoxOption).aria_label(id);
        let list = div().id("rows").role(Role::ListBox);
        div()
            .child(stop("field", &self.field))
            .child(stop("elsewhere", &self.elsewhere))
            .child(
                list.child(row("ada"))
                    .child(row("bea").aria_active_descendant_of(&self.field)),
            )
    }
}

#[gpui_kit::test]
fn a_row_beside_the_field_that_walks_it_has_the_readers_focus(cx: &mut gpui_kit::TestAppContext) {
    let window = cx.add_window(|_, cx| Beside {
        field: cx.focus_handle(),
        elsewhere: cx.focus_handle(),
    });
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(|window, _| window.simulate_a11y());
    for (at_the_field, heard) in [(true, "bea"), (false, "elsewhere")] {
        window
            .update(&mut native, |beside, window, cx| {
                let to = match at_the_field {
                    true => &beside.field,
                    false => &beside.elsewhere,
                };
                to.focus(window, cx);
            })
            .unwrap();
        let told = told_to_a_reader(&mut native);
        assert_eq!(told.focused().unwrap()["label"], heard);
    }
}
