//! What a reader is told of each kind of node, and what each update changes of it.
use accesskit::{Live, Toggled, Tree};

use super::*;

const ROOT: u64 = 1;

/// Trees written as a reader hears them: `text(2, "Hello")` in `node(1, Role::Group).with([..])`.
#[derive(Clone)]
struct Told {
    id: u64,
    node: Node,
    holds: Vec<Told>,
}

fn node(id: u64, role: Role) -> Told {
    let node = Node::new(role);
    let holds = Vec::new();
    Told { id, node, holds }
}

fn text(id: u64, words: &str) -> Told {
    node(id, Role::Label).set(|node| node.set_value(words))
}

fn button(id: u64, label: &str) -> Told {
    let pressed = |node: &mut Node| {
        node.set_label(label);
        node.add_action(Action::Click);
        node.add_action(Action::Focus);
    };
    node(id, Role::Button).set(pressed)
}

impl Told {
    fn set(mut self, set: impl FnOnce(&mut Node)) -> Self {
        set(&mut self.node);
        self
    }

    fn named(self, label: &str) -> Self {
        self.set(|node| node.set_label(label))
    }

    fn offers(self, id: i32, action: &str) -> Self {
        let description = action.into();
        self.set(|node| node.push_custom_action(CustomAction { id, description }))
    }

    fn at(self, [x0, y0, x1, y1]: [f64; 4]) -> Self {
        self.set(|node| node.set_bounds(Rect { x0, y0, x1, y1 }))
    }

    fn with(mut self, holds: impl IntoIterator<Item = Told>) -> Self {
        self.holds = holds.into_iter().collect();
        self
    }

    fn laid(self) -> Node {
        let mut nodes = Vec::new();
        self.lay(&mut nodes);
        nodes.pop().expect("itself").1
    }

    fn lay(mut self, into: &mut Vec<(NodeId, Node)>) {
        let children: Vec<NodeId> = self.holds.iter().map(|held| NodeId(held.id)).collect();
        self.node.set_children(children);
        for held in self.holds {
            held.lay(into);
        }
        into.push((NodeId(self.id), self.node));
    }
}

/// The page a browser would hold, kept by the edits alone.
#[derive(Default)]
struct Held {
    page: Page,
    elements: HashMap<Key, Element>,
    next_frame: Vec<Edit>,
    said: Vec<String>,
}

#[derive(Default)]
struct Element {
    attributes: Attributes,
    words: String,
    holds: Vec<Key>,
    place: Option<Place>,
    slide: Option<[f64; 2]>,
}

impl Held {
    fn of(tree: Told) -> Self {
        let mut held = Self::default();
        held.told(tree, ROOT);
        held
    }

    fn told(&mut self, tree: Told, focus: u64) -> Changes {
        let mut nodes = Vec::new();
        tree.lay(&mut nodes);
        let whole = Tree::new(NodeId(ROOT));
        self.update(nodes, Some(whole), focus)
    }

    fn update(&mut self, nodes: Vec<(NodeId, Node)>, tree: Option<Tree>, focus: u64) -> Changes {
        let update = TreeUpdate {
            nodes,
            tree,
            tree_id: TreeId::ROOT,
            focus: NodeId(focus),
        };
        self.frame();
        let changes = self.page.update(update, 1.);
        self.write(changes.now.clone());
        self.next_frame = changes.next_frame.clone();
        self.said.extend(changes.announce.clone());
        changes
    }

    fn frame(&mut self) {
        let then = std::mem::take(&mut self.next_frame);
        self.write(then);
    }

    fn write(&mut self, edits: Vec<Edit>) {
        for edit in edits {
            if let Edit::Make(key) = edit {
                let made = self.elements.insert(key, Element::default());
                assert!(made.is_none(), "{key:?} is made once");
                continue;
            }
            if let Edit::Drop(key) = edit {
                assert!(self.elements.remove(&key).is_some(), "{key:?} is there");
                continue;
            }
            let (Edit::Attribute(key, ..)
            | Edit::Words(key, _)
            | Edit::Place(key, _)
            | Edit::Hold(key, _)
            | Edit::Slide(key, _)) = &edit
            else {
                continue;
            };
            if let Edit::Hold(_, held) = &edit {
                let missing = held.iter().find(|key| !self.elements.contains_key(key));
                assert_eq!(missing, None, "it is made before it is held");
            }
            let element = self.elements.get_mut(key).expect("it is there");
            match edit {
                Edit::Attribute(_, name, Some(value)) => {
                    element.attributes.insert(name, value);
                }
                Edit::Attribute(_, name, None) => {
                    element.attributes.remove(name);
                }
                Edit::Words(_, words) => element.words = words,
                Edit::Place(_, place) => element.place = Some(place),
                Edit::Hold(_, held) => element.holds = held,
                Edit::Slide(_, slide) => element.slide = Some(slide),
                Edit::Make(_) | Edit::Drop(_) => {}
            }
        }
    }

    fn read(&mut self) -> String {
        self.frame();
        let mut said = String::new();
        let root = self.page.root().expect("a root");
        self.read_in(root, 0, &mut said);
        said
    }

    fn read_in(&self, key: Key, deep: usize, said: &mut String) {
        let element = &self.elements[&key];
        let states = [
            "aria-label",
            "aria-description",
            "aria-checked",
            "aria-selected",
            "aria-pressed",
            "aria-expanded",
            "aria-level",
            "aria-posinset",
            "aria-setsize",
            "aria-valuenow",
            "aria-owns",
            "aria-controls",
            "aria-hidden",
            "inert",
        ];
        let mut line: Vec<String> = Vec::new();
        line.extend(element.attributes.get("role").cloned());
        for state in states {
            let value = element.attributes.get(state);
            line.extend(value.map(|value| match state {
                "aria-label" => format!("{value:?}"),
                _ => format!("{}={value}", state.trim_start_matches("aria-")),
            }));
        }
        line.extend((!element.words.is_empty()).then(|| element.words.clone()));
        let deep = match line.is_empty() {
            true => deep,
            false => {
                said.push_str(&format!("{}{}\n", "  ".repeat(deep), line.join(" ")));
                deep + 1
            }
        };
        for held in &element.holds {
            self.read_in(*held, deep, said);
        }
    }

    fn place(&self, id: u64) -> Place {
        self.elements[&Key::whole(NodeId(id))]
            .place
            .expect("a place")
    }

    fn slide(&self, id: u64) -> [f64; 2] {
        self.elements[&Key::whole(NodeId(id))]
            .slide
            .expect("a scroller")
    }
}

fn read(tree: Told) -> String {
    Held::of(tree).read()
}

fn window(holds: impl IntoIterator<Item = Told>) -> Told {
    node(ROOT, Role::Window).named("ducktape").with(holds)
}

#[test]
fn words_are_heard_once() {
    let row = |id, words: &str| {
        node(id, Role::ListItem)
            .named(words)
            .with([text(id + 1, words)])
    };
    let tree = window([
        node(10, Role::Group).named("Rooms general design").with([
            text(11, "Rooms"),
            row(20, "general"),
            row(30, "design"),
        ]),
        button(40, "Send").with([text(41, "Send")]),
        node(50, Role::Status)
            .named("Saved")
            .set(|node| node.set_value("Saved"))
            .with([text(51, "Saved")]),
    ]);
    let told = "\
Rooms
listitem
  general
listitem
  design
button \"Send\"
status
  Saved
";
    assert_eq!(read(tree), told);
}

#[test]
fn a_name_its_author_gave_is_kept() {
    let tree = window([
        node(10, Role::Dialog)
            .named("Delete the room?")
            .with([text(11, "Everything in it goes."), button(12, "Delete")]),
        node(20, Role::List)
            .named("Rooms")
            .with([node(21, Role::ListItem)
                .named("general")
                .with([text(22, "general")])]),
        node(30, Role::List).named("Files"),
    ]);
    let told = "\
dialog \"Delete the room?\"
  Everything in it goes.
  button \"Delete\"
list \"Rooms\"
  listitem
    general
list \"Files\"
";
    assert_eq!(read(tree), told);
}

#[test]
fn a_list_named_by_rows_that_are_out_of_sight_loses_the_name() {
    let scroller = node(11, Role::GenericContainer)
        .set(Node::set_clips_children)
        .with([text(12, "two"), text(13, "three")]);
    let list = node(10, Role::List)
        .named("one two three four")
        .with([scroller]);
    assert_eq!(read(window([list])), "list\n  two\n  three\n");
}

#[test]
fn a_link_stands_where_its_words_do() {
    let link = |id, words| node(id, Role::Link).named(words);
    let said = node(10, Role::Group)
        .named("See the plan or ask Kim today.")
        .with([link(11, "the plan"), link(12, "Kim")]);
    let told = "\
See 
link the plan
 or ask 
link Kim
 today.
";
    assert_eq!(read(window([said])), told);
}

#[test]
fn what_is_pressed_inside_a_control_stands_beside_it() {
    let option = node(10, Role::ListBoxOption)
        .named("general")
        .set(|node| {
            node.set_selected(true);
            node.add_action(Action::Click);
        })
        .with([text(11, "general"), button(12, "Leave")]);
    let list = node(9, Role::ListBox).named("Rooms").with([option]);
    let mut held = Held::of(window([list]));
    let told = "\
listbox \"Rooms\"
  option \"general\" selected=true
  button \"Leave\"
";
    assert_eq!(held.read(), told);
    let pressed = |key| {
        held.page
            .asked_by_a_press(key)
            .map(|asked| (asked.action, asked.target_node))
    };
    let face = Key::of(NodeId(10), Part::Face);
    assert_eq!(pressed(face), Some((Action::Click, NodeId(10))));
    let button = Key::whole(NodeId(12));
    assert_eq!(pressed(button), Some((Action::Click, NodeId(12))));
}

#[test]
fn a_press_on_words_is_on_what_they_stand_in() {
    let link = node(10, Role::Link)
        .named("general")
        .set(|node| node.add_action(Action::Click))
        .with([text(11, "general")]);
    let held = Held::of(window([link, text(12, "elsewhere")]));
    let pressed = |id| held.page.asked_by_a_press(Key::whole(NodeId(id)));
    assert_eq!(pressed(11).map(|asked| asked.target_node), Some(NodeId(10)));
    assert_eq!(pressed(12), None);
}

#[test]
fn a_control_says_its_state_and_its_value() {
    let on = node(10, Role::Switch)
        .named("Sounds")
        .set(|node| node.set_toggled(Toggled::True));
    let radio = node(11, Role::RadioButton)
        .named("Dark")
        .set(|node| node.set_selected(true));
    let slider = node(12, Role::Slider).named("Volume").set(|node| {
        node.set_numeric_value(40.);
        node.set_value("40%");
    });
    let picker = node(13, Role::ComboBox)
        .named("Language")
        .set(|node| node.set_value("Korean"));
    let button = button(14, "Theme").set(|node| {
        node.set_value("Dark");
        node.set_expanded(false);
    });
    let told = "\
switch \"Sounds\" checked=true
radio \"Dark\" checked=true
slider \"Volume\" valuenow=40
combobox \"Language\" expanded=false Korean
button \"Theme\" description=Dark expanded=false
";
    let tree = window([on, radio, slider, picker, button]);
    assert_eq!(read(tree), told);
}

fn field(id: u64, label: &str, value: &str) -> Told {
    node(id, Role::TextInput).named(label).set(|node| {
        node.set_value(value);
        node.add_action(Action::Focus);
    })
}

#[test]
fn the_words_typed_in_are_others_with_the_field_or_with_its_text() {
    let form = |name, city| window([field(10, "Name", name), field(20, "City", city)]);
    let mut held = Held::of(form("", ""));
    let mut are_others =
        |name, city, focus| held.told(form(name, city), focus).typed_words_are_others;
    assert!(are_others("", "", 10), "the keys came to a field");
    assert!(!are_others("", "", 10));
    assert!(!are_others("", "Seoul", 10), "of a field not typed in");
    assert!(are_others("Kim", "Seoul", 10));
    assert!(are_others("Kim", "Seoul", 20), "the keys came to another");
    assert!(are_others("Kim", "", 20), "sent, and the field is empty");
    assert!(are_others("Kim", "", ROOT), "the keys left it");
    assert!(!are_others("Lee", "Busan", ROOT));
}

#[test]
fn what_has_the_keys_stands_in_for_the_field_typed_in() {
    let form = || window([field(10, "Name", "Kim"), field(20, "City", "Seoul")]);
    let mut held = Held::of(form());
    assert_eq!(held.page.typed_fields_attributes(), None);
    assert_eq!(
        held.read(),
        "textbox \"Name\" Kim\ntextbox \"City\" Seoul\n"
    );
    held.told(form(), 20);
    assert_eq!(held.read(), "textbox \"Name\" Kim\nowns=ax-keys\n");
    let said = held.page.typed_fields_attributes().expect("a field");
    assert_eq!(
        said,
        [
            ("aria-label", "City".to_owned()),
            ("role", "textbox".to_owned())
        ]
    );
    let asked = held
        .page
        .asked_by_a_focus(Key::of(NodeId(10), Part::Face))
        .unwrap();
    assert_eq!(
        (asked.action, asked.target_node),
        (Action::Focus, NodeId(10))
    );
    assert_eq!(
        held.page.asked_by_a_focus(Key::whole(NodeId(20))),
        None,
        "it has them"
    );
    held.told(form(), ROOT);
    assert_eq!(
        held.read(),
        "textbox \"Name\" Kim\ntextbox \"City\" Seoul\n"
    );
}

#[test]
fn a_search_says_which_row_its_keys_choose() {
    let option = |id, words: &str| node(id, Role::ListBoxOption).named(words);
    let list = node(11, Role::ListBox)
        .named("Found")
        .with([option(12, "general"), option(13, "design")]);
    let search = node(10, Role::EditableComboBox)
        .named("Search")
        .with([list, button(14, "Clear")]);
    let mut held = Held::of(window([search]));
    let update = |held: &mut Held, focus| held.update(Vec::new(), None, focus);
    update(&mut held, 13);
    let told = "\
owns=ax-keys
  listbox \"Found\"
    option \"general\"
    option \"design\"
  button \"Clear\"
";
    assert_eq!(held.read(), told);
    let said: Attributes = held
        .page
        .typed_fields_attributes()
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(said["role"], "combobox");
    assert_eq!(said["aria-controls"], "ax-b");
    assert_eq!(said["aria-activedescendant"], "ax-d");
    assert_eq!(
        held.page.element_with_the_focus(),
        Some(Key::whole(NodeId(13)))
    );
    update(&mut held, 14);
    assert_eq!(
        held.page.typed_fields_attributes(),
        None,
        "a button has them"
    );
}

#[test]
fn a_row_beside_the_field_is_chosen_while_the_field_is_typed_in() {
    let option = |id, words: &str| node(id, Role::ListBoxOption).named(words);
    let list = node(11, Role::ListBox)
        .named("Found")
        .with([option(12, "general"), option(13, "design")]);
    let mut held = Held::of(window([field(10, "Search", ""), list]));
    let update = |held: &mut Held, focus| held.update(Vec::new(), None, focus);
    held.page.set_takes_text(true);
    update(&mut held, 10);
    update(&mut held, 13);
    let said: Attributes = held
        .page
        .typed_fields_attributes()
        .unwrap()
        .into_iter()
        .collect();
    assert_eq!(said["aria-label"], "Search");
    assert_eq!(said["aria-controls"], "ax-b");
    assert_eq!(said["aria-activedescendant"], "ax-d");

    let list = "listbox \"Found\"\n  option \"general\"\n  option \"design\"\n";
    assert_eq!(held.read(), format!("owns=ax-keys\n{list}"));
    let changes = held.page.set_takes_text(false);
    held.write(changes.now);
    assert_eq!(
        held.page.typed_fields_attributes(),
        None,
        "the list itself has the keys"
    );
    assert_eq!(held.read(), format!("textbox \"Search\"\n{list}"));
}

#[test]
fn a_status_in_a_button_is_spoken() {
    let copy = |status: Option<&str>| {
        let status = status.map(|words| node(11, Role::Status).with([text(12, words)]));
        window([button(10, "Copy link").with(status)])
    };
    let mut held = Held::of(copy(None));
    for status in [Some("Copied"), Some("Copied"), None, Some("Copied")] {
        held.told(copy(status), 10);
        assert_eq!(held.read(), "button \"Copy link\"\n");
    }
    assert_eq!(held.said, ["Copied", "", "Copied"]);
    let mut held = Held::of(window([]));
    held.told(copy(Some("Copied")), ROOT);
    assert!(held.said.is_empty(), "it was there before the reader");
}

#[test]
fn what_comes_to_be_said_behind_a_dialog_is_spoken_by_the_page() {
    let status = |id, words: &str| node(id, Role::Status).with([text(id + 1, words)]);
    let log = |last: u64| node(30, Role::Log).with((31..last).map(|id| text(id, "Hello")));
    let dialog = |holds: Option<Told>| {
        (node(20, Role::Dialog)
            .named("Settings")
            .set(Node::set_modal))
        .with(holds)
    };
    let mut held = Held::of(window([status(10, "Connected"), log(33)]));
    held.told(
        window([status(10, "Connected"), log(33), dialog(None)]),
        ROOT,
    );
    assert!(held.said.is_empty(), "it was there before the dialog");
    for copied in [12, 14] {
        let behind = [status(10, "Connected"), status(copied, "Copied"), log(35)];
        held.told(window(behind.into_iter().chain([dialog(None)])), ROOT);
    }
    assert_eq!(held.said, ["Copied", "Copied"], "a new one says it again");
    let within = dialog(Some(status(40, "Saved")));
    let behind = [status(10, "Connected"), status(14, "Copied"), log(35)];
    held.told(window(behind.clone().into_iter().chain([within])), ROOT);
    assert_eq!(held.said.len(), 2, "a browser speaks what is in the dialog");
    held.told(window(behind), ROOT);
    assert_eq!(held.said, ["Copied", "Copied", ""], "and what is uncovered");
}

fn live(held: &Held, id: u64) -> [Option<&str>; 2] {
    let said = &held.elements[&Key::whole(NodeId(id))].attributes;
    ["role", "aria-live"].map(|name| said.get(name).map(String::as_str))
}

fn behind_a_dialog(holds: impl IntoIterator<Item = Told>, is_covered: bool) -> Told {
    let dialog = node(20, Role::Dialog).set(Node::set_modal);
    window(holds.into_iter().chain(is_covered.then_some(dialog)))
}

#[test]
fn the_focus_is_back_on_what_was_pressed_for_a_dialog() {
    let message = || {
        node(10, Role::Group)
            .named("Kim: Hello")
            .offers(7, "Message actions")
    };
    let room = |is_covered| behind_a_dialog([message(), button(11, "Send")], is_covered);
    let elsewhere = || window([button(11, "Send")]);
    let more = Key::of(NodeId(10), Part::Action(7));
    let [dialog, send] = [20, 11].map(|id| Key::whole(NodeId(id)));
    let mut held = Held::of(room(false));
    let focus = |held: &Held| held.page.element_with_the_focus();
    held.page.keep_what_was_pressed(more);
    assert_eq!(focus(&held), None, "nothing opened");
    held.told(room(true), 20);
    assert_eq!(focus(&held), Some(dialog));
    held.page.keep_what_was_pressed(dialog);
    held.told(room(false), ROOT);
    assert_eq!(focus(&held), Some(more));
    held.told(room(true), 20);
    held.told(room(false), ROOT);
    assert_eq!(focus(&held), Some(more), "no press opened the second");
    held.told(room(true), ROOT);
    assert_eq!(
        focus(&held),
        None,
        "it is behind a dialog without the focus"
    );
    held.told(room(false), 11);
    assert_eq!(focus(&held), Some(send), "gpui moved it");
    held.told(room(false), ROOT);
    assert_eq!(focus(&held), None, "and took it away");

    held.told(room(true), 20);
    held.told(room(false), ROOT);
    held.page.keep_what_was_pressed(send);
    assert_eq!(focus(&held), Some(send), "it was pressed since");
    held.page.keep_what_was_pressed(more);
    held.told(elsewhere(), ROOT);
    assert_eq!(focus(&held), None, "it is gone");
    held.told(room(false), ROOT);
    assert_eq!(focus(&held), None, "and comes again on a later screen");
    held.told(room(true), 20);
    held.told(room(false), ROOT);
    assert_eq!(focus(&held), None, "where nothing was pressed yet");
}

#[test]
fn what_a_dialog_covered_is_quiet_until_it_has_new_words() {
    let desk = |refused: &str, is_covered: bool| {
        let status = node(10, Role::Status).with([text(11, "Connected")]);
        let alert = node(12, Role::Alert).with([text(13, refused)]);
        behind_a_dialog([status, alert], is_covered)
    };
    let (alert, words) = (Key::whole(NodeId(12)), Key::whole(NodeId(13)));
    let mut held = Held::of(desk("Offline", false));
    assert_eq!(live(&held, 12), [Some("alert"), None]);
    for is_covered in [true, false] {
        held.told(desk("Offline", is_covered), ROOT);
        for id in [10, 12] {
            assert_eq!(live(&held, id), [Some("status"), Some("off")]);
        }
    }
    let changes = held.told(desk("Refused", false), ROOT);
    assert!(changes.now.contains(&Edit::Hold(alert, Vec::new())));
    assert_eq!(changes.next_frame, [Edit::Hold(alert, vec![words])]);
    assert_eq!(live(&held, 12), [Some("alert"), None]);
    assert_eq!(live(&held, 10), [Some("status"), Some("off")]);
    assert_eq!(held.read(), "status\n  Connected\nalert\n  Refused\n");
    held.told(desk("Offline", true), ROOT);
    assert_eq!(held.said, ["Offline"], "the page says it");
    held.told(desk("Offline", false), ROOT);
    assert_eq!(live(&held, 12), [Some("status"), Some("off")]);
    held.told(desk("Refused", true), ROOT);
    let changes = held.told(desk("Closed", false), ROOT);
    assert_eq!(changes.next_frame, [Edit::Hold(alert, vec![words])]);
    assert_eq!(
        live(&held, 12),
        [Some("alert"), None],
        "it came at the close"
    );
}

#[test]
fn a_log_a_dialog_covered_speaks_what_comes_to_it_alone() {
    let desk = |last: u64, is_covered: bool| {
        let log = node(30, Role::Log).with((31..last).map(|id| text(id, "Hello")));
        behind_a_dialog([log], is_covered)
    };
    let mut held = Held::of(desk(33, true));
    held.told(desk(33, false), ROOT);
    assert_eq!(live(&held, 30), [Some("log"), Some("off")]);
    let changes = held.told(desk(34, false), ROOT);
    let (log, lines) = (Key::whole(NodeId(30)), [31, 32, 33].map(NodeId));
    let holds = |edit: &Edit| matches!(edit, Edit::Hold(key, _) if *key == log);
    assert_eq!(changes.now.iter().find(|edit| holds(edit)), None);
    let lines = lines.map(Key::whole).to_vec();
    assert_eq!(changes.next_frame, [Edit::Hold(log, lines)]);
    assert_eq!(live(&held, 30), [Some("log"), None]);
}

#[test]
fn what_has_the_keys_stays_on_the_page_as_the_words_beside_it_change() {
    let desk = |refused: &str, is_covered: bool| {
        let card = [text(11, refused), button(12, "Try again")];
        behind_a_dialog([node(10, Role::Status).with(card)], is_covered)
    };
    let mut held = Held::of(desk("Refused", true));
    held.told(desk("Refused", false), 12);
    assert_eq!(live(&held, 10), [Some("status"), Some("off")]);
    let changes = held.told(desk("No answer", false), 12);
    let card = Key::whole(NodeId(10));
    let holds = |edit: &Edit| matches!(edit, Edit::Hold(key, _) if *key == card);
    assert_eq!(changes.now.iter().find(|edit| holds(edit)), None);
    assert_eq!(live(&held, 10), [Some("status"), None]);
}

#[test]
fn a_place_is_counted_from_one_on_each_row_alone() {
    let row = |id, words: &str, place| {
        node(id, Role::ListBoxOption).named(words).set(|row| {
            row.set_position_in_set(place);
            row.set_size_of_set(2);
        })
    };
    let title = node(9, Role::Heading)
        .named("Rooms")
        .set(|title| title.set_level(0));
    let rows = [row(11, "general", 0), row(12, "design", 1)];
    let rooms = node(10, Role::ListBox).named("Rooms");
    let rooms = rooms.set(|list| list.set_size_of_set(2)).with(rows);
    let told = "\
heading level=1 Rooms
listbox \"Rooms\"
  option \"general\" posinset=1 setsize=2
  option \"design\" posinset=2 setsize=2
";
    assert_eq!(read(window([title, rooms])), told);
    let first = node(11, Role::ListBoxOption).named("general");
    let first = first.set(|row| row.set_position_in_set(0));
    let rooms = node(10, Role::ListBox).named("Rooms").with([first]);
    let told = "listbox \"Rooms\"\n  option \"general\" posinset=1 setsize=-1\n";
    assert_eq!(read(window([rooms])), told, "a list still being read");
}

#[test]
fn a_row_is_one_of_as_many_as_the_list_around_it_says() {
    let row = |place: usize| {
        let row = node(11 + place as u64, Role::Row).named("Hello");
        row.set(|row| row.set_position_in_set(place))
    };
    let list = |count: usize| {
        let list = node(10, Role::Grid).named("Messages");
        let list = list.set(|list| list.set_size_of_set(count));
        list.with([node(9, Role::GenericContainer).with((0..count).map(row))])
    };
    let mut held = Held::of(window([list(2)]));
    let told = "\
grid \"Messages\"
  row posinset=1 setsize=2 Hello
  row posinset=2 setsize=2 Hello
";
    assert_eq!(held.read(), told);
    let mut nodes = Vec::new();
    list(3).lay(&mut nodes);
    nodes.retain(|(id, _)| ![11, 12].map(NodeId).contains(id));
    held.update(nodes, None, ROOT);
    let told = "\
grid \"Messages\"
  row posinset=1 setsize=3 Hello
  row posinset=2 setsize=3 Hello
  row posinset=3 setsize=3 Hello
";
    assert_eq!(held.read(), told, "only the list and what came are told");
}

#[test]
fn a_row_of_a_list_still_being_read_is_not_counted_in_the_one_around_that() {
    let first = |role| node(21, role).set(|row| row.set_position_in_set(0));
    for (holds, held) in [
        (Role::ListBox, Role::ListBoxOption),
        (Role::List, Role::ListItem),
        (Role::TabList, Role::Tab),
        (Role::RadioGroup, Role::RadioButton),
        (Role::MenuBar, Role::MenuItem),
        (Role::Table, Role::Row),
        (Role::Feed, Role::Article),
    ] {
        let inner = node(20, holds).named("Found").with([first(held)]);
        let message = node(11, Role::Row).named("Hello").with([inner]);
        let message = message.set(|row| {
            row.set_position_in_set(0);
            row.set_size_of_set(5);
        });
        let list = node(10, Role::Grid).named("Messages").with([message]);
        let list = list.set(|list| list.set_size_of_set(3));
        let held = Held::of(window([list]));
        let says = |id| {
            let element = &held.elements[&Key::whole(NodeId(id))];
            element.attributes.get("aria-setsize").cloned()
        };
        let told = [11, 21].map(says);
        assert_eq!(told, ["5", "-1"].map(|of| Some(of.to_owned())), "{holds:?}");
    }
}

#[test]
fn a_list_whose_rows_open_is_a_tree() {
    let room = |id, words: &str| node(id, Role::ListBoxOption).named(words);
    let rooms = |folder: Told| {
        let rows = [room(11, "general"), folder];
        window([node(10, Role::ListBox).named("Rooms").with(rows)])
    };
    let mut held = Held::of(rooms(room(12, "design")));
    let list = "listbox \"Rooms\"\n  option \"general\"\n  option \"design\"\n";
    assert_eq!(held.read(), list);
    let folder = || room(12, "design").set(|folder| folder.set_expanded(false));
    held.told(rooms(folder()), ROOT);
    let tree = "\
tree \"Rooms\"
  treeitem \"general\"
  treeitem \"design\" expanded=false
";
    assert_eq!(held.read(), tree);
    held.told(rooms(room(12, "design")), ROOT);
    assert_eq!(held.read(), list);
}

#[test]
fn a_row_is_called_by_its_name_and_not_by_what_can_be_pressed_in_it() {
    let row = node(10, Role::TreeItem)
        .named("Plans")
        .with([button(11, "Pages under Plans"), text(12, "Plans")]);
    let told = "\
tree
  treeitem \"Plans\"
    button \"Pages under Plans\"
    Plans
";
    assert_eq!(read(window([node(9, Role::Tree).with([row])])), told);
}

#[test]
fn the_text_of_a_field_is_said_as_its_value_alone() {
    let run = node(11, Role::TextRun).set(|run| run.set_value("Kim"));
    let mut held = Held::of(window([field(10, "Name", "Kim").with([run])]));
    assert_eq!(held.read(), "textbox \"Name\" Kim\n");
}

#[test]
fn a_password_is_told_by_its_length() {
    let password = field(10, "Password", "hünter2").set(|node| node.set_role(Role::PasswordInput));
    assert_eq!(read(window([password])), "textbox \"Password\" •••••••\n");
}

#[test]
fn what_lies_behind_a_dialog_is_out_of_reach() {
    let desk = || node(10, Role::Group).with([button(11, "Rooms")]);
    let dialog = node(20, Role::Dialog)
        .named("Delete?")
        .set(Node::set_modal)
        .with([button(21, "Delete")]);
    let over = node(19, Role::GenericContainer).with([text(18, "behind"), dialog]);
    let mut held = Held::of(window([desk(), over]));
    let told = "\
inert=
  button \"Rooms\"
inert= behind
dialog \"Delete?\" owns=ax-spoken
  button \"Delete\"
";
    assert_eq!(held.read(), told);
    let nodes = vec![
        (NodeId(18), text(18, "behind").node),
        (
            NodeId(19),
            node(19, Role::GenericContainer).with([text(18, "")]).laid(),
        ),
    ];
    held.update(nodes, None, ROOT);
    assert_eq!(held.read(), "button \"Rooms\"\nbehind\n");
}

#[test]
fn of_two_dialogs_the_one_on_top_is_read() {
    let dialog = |id, name: &str, holds: Vec<Told>| {
        (node(id, Role::Dialog).named(name).set(Node::set_modal)).with(holds)
    };
    let within = dialog(
        10,
        "Delete?",
        vec![dialog(9, "Really?", vec![text(8, "Yes")])],
    );
    let told = "\
dialog \"Delete?\"
  dialog \"Really?\" owns=ax-spoken
    Yes
";
    assert_eq!(read(window([within])), told);
    let beside = [10, 9].map(|id| dialog(id, "Delete?", vec![text(id + 20, "Yes")]));
    let told = "\
dialog \"Delete?\" inert=
  Yes
dialog \"Delete?\" owns=ax-spoken
  Yes
";
    assert_eq!(read(window(beside)), told);
}

#[test]
fn what_only_a_reader_is_offered_is_a_button_after_it() {
    let offers = |told: Told| told.offers(7, "Message actions");
    let row = |id| offers(node(id, Role::Group).named("Kim: Hello"));
    let drawn = row(10).with([text(11, "Kim"), text(12, "Hello")]);
    let told = "\
group \"Kim: Hello\"
  Kim
  Hello
  button \"Message actions\"
group
  Kim: Hello
  button \"Message actions\"
button \"Send\"
button \"Message actions\"
";
    let mut held = Held::of(window([drawn, row(20), offers(button(30, "Send"))]));
    assert_eq!(held.read(), told);
    let key = Key::of(NodeId(20), Part::Action(7));
    let asked = held.page.asked_by_a_press(key).expect("it is asked");
    let data = Some(ActionData::CustomAction(7));
    assert_eq!(asked, request(NodeId(20), Action::CustomAction, data));

    held.told(window([row(20).offers(8, "Reply")]), ROOT);
    let place = |action| held.elements[&Key::of(NodeId(20), Part::Action(action))].place;
    let lefts = [7, 8].map(|action| place(action).map(|place| place.left));
    assert_eq!(lefts, [Some(0.), Some(1.)], "a finger tells them apart");
}

#[test]
fn nothing_is_called_by_a_button_in_it() {
    let row = node(11, Role::TreeItem).named("#founders");
    let rooms = node(10, Role::Tree).with([row.offers(7, "Move up").offers(8, "Move down")]);
    let title = node(20, Role::Heading)
        .named("Plans")
        .with([text(21, "Plans")])
        .offers(7, "Copy link");
    let run = node(32, Role::TextRun).set(|run| run.set_value("Untitled"));
    let written = node(30, Role::Heading).with([
        field(31, "Title", "Untitled").with([run]),
        button(33, "Comment on Title"),
    ]);
    let link = node(41, Role::Link)
        .named("Kim")
        .set(|link| link.add_action(Action::Click));
    let linked = node(40, Role::Heading).with([text(42, "From"), link]);
    let told = "\
tree
  treeitem \"#founders\"
    #founders
    button \"Move up\"
    button \"Move down\"
heading \"Plans\"
  Plans
  button \"Copy link\"
heading \"Untitled\"
  textbox \"Title\" Untitled
  button \"Comment on Title\"
heading
  From
  link Kim
";
    assert_eq!(read(window([rooms, title, written, linked])), told);
}

#[test]
fn a_press_on_a_field_is_the_fields_and_not_of_what_it_stands_in() {
    let name = node(10, Role::Group)
        .named("Account name")
        .set(|node| node.add_action(Action::Click))
        .with([field(20, "Name", ""), text(30, "Letters alone")]);
    let held = Held::of(window([name]));
    let pressed = |key| {
        let asked = held.page.asked_by_a_press(key);
        asked.map(|asked| (asked.action, asked.target_node))
    };
    let face = Key::of(NodeId(20), Part::Face);
    assert_eq!(pressed(face), Some((Action::Focus, NodeId(20))));
    let words = Key::whole(NodeId(30));
    assert_eq!(pressed(words), Some((Action::Click, NodeId(10))));
}

#[test]
fn a_field_pressed_has_the_keys_until_they_are_elsewhere() {
    let form = || {
        window([
            button(10, "Send"),
            field(20, "Name", ""),
            button(30, "Close"),
        ])
    };
    let mut held = Held::of(form());
    held.told(form(), 10);
    let press = |held: &mut Held, id| {
        let changes = held.page.expect_the_keys_in_a_pressed_field(NodeId(id));
        let is_a_field = changes.is_some();
        held.write(changes.unwrap_or_default().now);
        is_a_field
    };
    assert!(!press(&mut held, 10), "a button has no keyboard");
    assert!(press(&mut held, 20));
    let name = Some(("aria-label", "Name".to_owned()));
    let called = |held: &Held| held.page.typed_fields_attributes()?.into_iter().next();
    assert_eq!(called(&held), name);
    let changes = held.told(form(), 10);
    assert!(held.page.takes_text(), "they are where they were");
    assert_eq!(called(&held), name);
    assert!(!changes.typed_words_are_others, "gpui has none of it yet");
    assert!(held.told(form(), 20).typed_words_are_others);
    held.told(form(), 30);
    assert!(!held.page.takes_text());

    assert!(press(&mut held, 20));
    let changes = held.page.forget_the_pressed_field();
    held.write(changes.now);
    assert!(!held.page.takes_text());
    let told = "button \"Send\"\ntextbox \"Name\"\nbutton \"Close\"\n";
    assert_eq!(held.read(), told);
}

#[test]
fn what_changed_is_all_that_is_written() {
    let rooms = |names: &[&str]| {
        let rows = names.iter().zip(20..).map(|(name, id)| text(id, name));
        node(10, Role::List).named("Rooms").with(rows)
    };
    let mut held = Held::of(window([rooms(&["general", "design"]), text(50, "Hello")]));
    let changes = held.update(vec![(NodeId(21), text(21, "music").node)], None, ROOT);
    let words = Edit::Words(Key::whole(NodeId(21)), "music".to_owned());
    assert_eq!(changes.now, [words]);
    assert_eq!(held.read(), "list \"Rooms\"\n  general\n  music\nHello\n");

    let mut nodes = Vec::new();
    rooms(&["general"]).lay(&mut nodes);
    let changes = held.update(nodes, None, ROOT);
    let (list, row) = (Key::whole(NodeId(10)), Key::whole(NodeId(20)));
    let gone = Edit::Drop(Key::whole(NodeId(21)));
    assert_eq!(changes.now, [Edit::Hold(list, vec![row]), gone]);
}

#[test]
fn what_moves_to_another_parent_is_the_same_element() {
    let within = |first: Vec<Told>, second: Vec<Told>| {
        let group = |id, holds| node(id, Role::GenericContainer).with(holds);
        window([group(10, first), group(20, second)])
    };
    let kept = || {
        node(30, Role::Group)
            .named("kept")
            .with([button(31, "Open")])
    };
    let mut held = Held::of(within(vec![kept()], vec![]));
    for (first, second) in [(vec![], vec![kept()]), (vec![kept()], vec![])] {
        let changes = held.told(within(first, second), ROOT);
        let made = |edit: &Edit| matches!(edit, Edit::Make(_) | Edit::Drop(_));
        assert_eq!(changes.now.iter().find(|edit| made(edit)), None);
        assert_eq!(held.read(), "group \"kept\"\n  button \"Open\"\n");
    }
}

#[test]
fn a_reader_speaks_what_comes_and_not_what_was_there() {
    let status = |id, words: &str| {
        node(id, Role::Status)
            .named(words)
            .set(|node| node.set_live(Live::Polite))
            .with([text(id + 1, words)])
    };
    let mut held = Held::of(window([]));
    let first = held.told(window([status(10, "Connected")]), ROOT);
    assert_eq!(first.next_frame, [], "the root came alone before it");
    let next = held.told(window([status(10, "Connected"), status(20, "Sent")]), ROOT);
    let (sent, words) = (Key::whole(NodeId(20)), Key::whole(NodeId(21)));
    assert_eq!(next.next_frame, [Edit::Hold(sent, vec![words])]);
    assert_eq!(held.read(), "status\n  Connected\nstatus\n  Sent\n");
}

fn rows(first: u64, last: u64, by: f64) -> Told {
    let row = |at: u64| {
        let top = 100. + at as f64 * 40. - by;
        text(100 + at, &format!("row {at}")).at([0., top, 300., top + 40.])
    };
    let scroller = node(11, Role::GenericContainer)
        .set(Node::set_clips_children)
        .at([0., 100., 300., 300.])
        .with((first..last).map(row));
    window([node(10, Role::List).named("Rows").with([scroller])])
}

const LIST: u64 = 11;

#[test]
fn a_scroll_moves_the_scroller_and_nothing_in_it() {
    let mut held = Held::of(rows(0, 6, 0.));
    assert_eq!(held.slide(LIST), [0., 0.]);
    let before = held.place(103);
    let changes = held.told(rows(0, 6, 40.), ROOT);
    let list = Key::whole(NodeId(LIST));
    assert_eq!(changes.now, [Edit::Slide(list, [0., 40.])]);
    held.told(rows(1, 8, 80.), ROOT);
    assert_eq!(held.slide(LIST), [0., 80.]);
    assert_eq!(held.place(103), before);
    assert_eq!(held.place(107).top, 280.);
    held.told(rows(0, 6, 0.), ROOT);
    assert_eq!(held.slide(LIST), [0., 0.]);
}

#[test]
fn a_scroller_that_shows_all_it_holds_does_not_scroll() {
    let held = Held::of(rows(0, 5, 0.));
    let room = Key::of(NodeId(LIST), Part::Room);
    assert!(!held.elements.contains_key(&room));
    assert_eq!(held.slide(LIST), [0., 0.]);
}

#[test]
fn rows_that_come_above_the_first_have_room() {
    let mut held = Held::of(rows(500, 506, 500. * 40.));
    assert_eq!(held.slide(LIST), [0., 0.]);
    held.told(rows(499, 505, 499. * 40.), ROOT);
    let [_, at] = held.slide(LIST);
    assert_eq!(held.place(599).top, at, "the first in sight");
    assert!(at > 200., "and there is room above it: {at}");
    held.told(rows(495, 501, 495. * 40.), ROOT);
    assert_eq!(held.slide(LIST), [0., at - 160.]);
    let room = held.elements[&Key::of(NodeId(LIST), Part::Room)].place;
    assert!(room.unwrap().height > at + 200., "and below");
}

#[test]
fn a_scroll_made_on_the_page_is_asked_of_the_list_and_kept() {
    let mut held = Held::of(rows(0, 6, 0.));
    let list = Key::whole(NodeId(LIST));
    let ask = |held: &mut Held, to| {
        let asked = held.page.asked_by_a_scroll(list, [0., to])?;
        assert_eq!(asked.action, Action::ScrollToPoint);
        match asked.data {
            Some(ActionData::ScrollToPoint(point)) => Some((asked.target_node, point)),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(ask(&mut held, 0.), None, "the page put it there itself");
    let to = Point { x: 0., y: -20. };
    assert_eq!(ask(&mut held, 120.), Some((NodeId(100), to)));
    let changes = held.told(rows(2, 9, 120.), ROOT);
    assert_eq!(held.slide(LIST), [0., 120.]);
    assert_eq!(held.place(103).top, 120.);
    assert!(!changes.now.contains(&Edit::Slide(list, [0., 0.])));

    ask(&mut held, 1120.).expect("a scroll");
    held.told(rows(27, 34, 1120.), ROOT);
    assert_eq!(held.slide(LIST), [0., 1120.], "though no row is the same");
    assert_eq!(held.place(128).top, 1120.);

    ask(&mut held, 1300.).expect("a scroll");
    assert_eq!(
        held.page.where_gpui_scrolled(list),
        Some([0., 1120.]),
        "it had no room"
    );
}

#[test]
fn a_page_drawn_at_two_pixels_for_one_is_told_in_its_own() {
    let mut nodes = Vec::new();
    let inner = text(11, "words").at([120., 60., 320., 100.]);
    let outer = node(10, Role::Group)
        .named("Box")
        .at([100., 40., 500., 400.]);
    window([outer.with([inner])]).lay(&mut nodes);
    let update = TreeUpdate {
        nodes,
        tree: Some(Tree::new(NodeId(ROOT))),
        tree_id: TreeId::ROOT,
        focus: NodeId(ROOT),
    };
    let mut held = Held::default();
    let changes = held.page.update(update, 2.);
    held.write(changes.now);
    let place = Place {
        left: 10.,
        top: 10.,
        width: 100.,
        height: 20.,
    };
    assert_eq!(held.place(11), place);
}

#[test]
fn an_element_is_known_by_its_id() {
    let actions = [Part::Action(3), Part::Action(-3)];
    let parts = [Part::Whole, Part::Face, Part::Room, Part::Words(12)];
    for part in parts.into_iter().chain(actions) {
        let key = Key::of(NodeId(u64::MAX), part);
        assert_eq!(Key::read(&key.id()), Some(key));
    }
    for id in ["", "ax-", "ax-keys", "ax-1-", "bx-1"] {
        assert_eq!(Key::read(id), None);
    }
}
