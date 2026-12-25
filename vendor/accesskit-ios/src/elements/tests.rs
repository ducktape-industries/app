use super::*;
use accesskit::{Node, NodeId, Tree as TreeInfo, TreeId, TreeUpdate};
use accesskit_consumer::Tree;

/// A tree written as an outline: each node with what is in it.
struct Outline {
    id: u64,
    node: Node,
    held: Vec<Outline>,
}

fn at(id: u64, role: Role, frame: [f64; 4], held: Vec<Outline>) -> Outline {
    let mut node = Node::new(role);
    node.set_bounds(Rect::new(frame[0], frame[1], frame[2], frame[3]));
    Outline { id, node, held }
}

fn plain(id: u64, role: Role, held: Vec<Outline>) -> Outline {
    let node = Node::new(role);
    Outline { id, node, held }
}

impl Outline {
    fn says(mut self, words: &str) -> Self {
        match self.node.role() {
            Role::Label => self.node.set_value(words),
            _ => self.node.set_label(words),
        }
        self
    }

    fn pressed(mut self) -> Self {
        self.node.add_action(Action::Click);
        self
    }

    fn modal(mut self) -> Self {
        self.node.set_modal();
        self
    }

    fn clips(mut self) -> Self {
        self.node.set_clips_children();
        self
    }

    fn into_nodes(mut self, nodes: &mut Vec<(NodeId, Node)>) {
        let ids: Vec<_> = self.held.iter().map(|held| NodeId(held.id)).collect();
        self.node.set_children(ids);
        nodes.push((NodeId(self.id), self.node));
        for held in self.held {
            held.into_nodes(nodes);
        }
    }
}

fn words(id: u64, words: &str) -> Outline {
    plain(id, Role::Label, vec![]).says(words)
}

fn button(id: u64, words: &str) -> Outline {
    plain(id, Role::Button, vec![]).says(words).pressed()
}

fn tree(held: Vec<Outline>) -> Tree {
    let mut nodes = Vec::new();
    at(0, Role::Window, [0., 0., 400., 800.], held).into_nodes(&mut nodes);
    let update = TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(NodeId(0))),
        tree_id: TreeId::ROOT,
        focus: NodeId(0),
    };
    Tree::new(update, true)
}

fn local(tree: &Tree, node: FullNodeId) -> u64 {
    tree.state().node_by_id(node).unwrap().locate().0.0
}

/// What the reader hears from the first element to the last.
fn heard(held: Vec<Outline>) -> Vec<String> {
    let tree = tree(held);
    let elements = Elements::new(tree.state(), &[]);
    let words = |(id, _): &(ElementId, _)| elements.words(*id).unwrap_or("").to_owned();
    elements.order.iter().map(words).collect()
}

fn found(held: Vec<Outline>, x: f64, y: f64) -> Option<u64> {
    let tree = tree(held);
    let elements = Elements::new(tree.state(), &[]);
    let id = elements.at(Point::new(x, y))?;
    Some(local(&tree, id.node))
}

#[test]
fn what_is_in_a_sheet_is_met_though_its_panel_hears_a_press() {
    let sheet = plain(
        1,
        Role::Dialog,
        vec![words(2, "Only you see this"), button(3, "Leave")],
    );
    let sheet = sheet.says("Leave the room?").pressed();
    assert_eq!(heard(vec![sheet]), ["Only you see this", "Leave"]);
}

#[test]
fn a_controls_drawn_words_are_said_once_as_its_own() {
    let named = button(1, "Send");
    let named = Outline {
        held: vec![words(2, "↑"), plain(3, Role::Image, vec![]).says("Arrow")],
        ..named
    };
    let unnamed = plain(4, Role::Switch, vec![words(5, "Notify me")]).pressed();
    assert_eq!(heard(vec![named, unnamed]), ["Send", "Notify me"]);
}

#[test]
fn a_press_inside_a_pressed_row_is_an_element_of_its_own() {
    let row = plain(
        1,
        Role::Button,
        vec![words(2, "general"), button(3, "Mute")],
    );
    assert_eq!(
        heard(vec![row.says("general").pressed()]),
        ["general", "Mute"]
    );
}

#[test]
fn a_message_says_its_text_then_its_links() {
    let text = plain(
        1,
        Role::Group,
        vec![plain(2, Role::Link, vec![]).says("the plan").pressed()],
    );
    let text = text.says("I wrote the plan, please read it");
    assert_eq!(
        heard(vec![text]),
        ["I wrote the plan, please read it", "the plan"]
    );
}

#[test]
fn a_text_that_is_all_link_is_the_link() {
    let text = plain(
        1,
        Role::Group,
        vec![
            plain(2, Role::Link, vec![])
                .says("https://duck.ing")
                .pressed(),
        ],
    );
    assert_eq!(
        heard(vec![text.says("https://duck.ing")]),
        ["https://duck.ing"]
    );
}

#[test]
fn a_row_of_a_list_is_read_whole_at_one_stop() {
    let row = plain(
        2,
        Role::ListItem,
        vec![
            words(3, "Mina"),
            words(4, "See you\nat ten"),
            button(5, "Reply"),
        ],
    );
    let list = plain(1, Role::List, vec![row.says("Mina See you at ten")]);
    let list = list.says("Mina See you at ten");
    assert_eq!(heard(vec![list]), ["Mina See you at ten", "Reply"]);
}

#[test]
fn a_groups_name_is_its_containers_and_no_stop() {
    let tree = tree(vec![
        plain(1, Role::Group, vec![words(2, "ocean"), words(3, "maple")]).says("Recovery words"),
    ]);
    let elements = Elements::new(tree.state(), &[]);
    let Met::Element(group) = elements.top()[0] else {
        panic!("the group stands in the view");
    };
    assert!(elements.stands(group) && !elements.is_element(group));
    assert_eq!(elements.words(group), Some("Recovery words"));
    assert_eq!(elements.held_by(group).len(), 2);
    assert_eq!(
        elements.container_of(elements.held_by(group)[0]),
        Some(group)
    );
}

#[test]
fn a_box_that_says_only_what_is_in_it_adds_nothing() {
    let strip = plain(
        1,
        Role::Status,
        vec![words(2, "Reconnecting…"), button(3, "Retry")],
    );
    let tree = tree(vec![strip.says("Reconnecting… Retry")]);
    let elements = Elements::new(tree.state(), &[]);
    let Met::Element(strip) = elements.top()[0] else {
        panic!("the strip stands in the view");
    };
    assert_eq!(elements.words(strip), None);
    assert_eq!(elements.held_by(strip).len(), 2);
}

#[test]
fn a_heading_with_a_link_stays_a_heading() {
    let heading = plain(
        1,
        Role::Heading,
        vec![plain(2, Role::Link, vec![]).says("Docs").pressed()],
    );
    assert_eq!(heard(vec![heading.says("Docs")]), ["Docs", "Docs"]);
}

#[test]
fn nothing_is_met_that_says_nothing_and_does_nothing() {
    let empty = plain(1, Role::Group, vec![plain(2, Role::Image, vec![])]);
    let unnamed = plain(3, Role::Button, vec![]).pressed();
    assert_eq!(heard(vec![empty, unnamed]), [""]);
}

#[test]
fn only_the_modal_in_front_is_met() {
    let page = at(1, Role::Main, [0., 0., 400., 800.], vec![button(2, "Send")]);
    let first = plain(3, Role::Dialog, vec![button(4, "Save")]).modal();
    let front = plain(5, Role::AlertDialog, vec![button(6, "OK")]).modal();
    assert_eq!(heard(vec![page, first, front]), ["OK"]);

    let page = at(1, Role::Button, [0., 0., 400., 800.], vec![]).says("Send");
    let sheet = at(
        3,
        Role::Dialog,
        [0., 400., 400., 800.],
        vec![at(4, Role::Button, [0., 700., 400., 800.], vec![]).says("Save")],
    );
    assert_eq!(found(vec![page, sheet.modal()], 200., 100.), None);
}

#[test]
fn a_finger_finds_what_is_in_front_and_never_a_row_under_the_header() {
    let screen = || {
        let header = at(1, Role::Heading, [0., 0., 400., 50.], vec![]).says("general");
        let row = |id, top: f64| {
            at(id, Role::ListItem, [0., top, 400., top + 40.], vec![]).says("a message")
        };
        let list = plain(3, Role::List, vec![row(4, 5.), row(5, 45.), row(6, 85.)]);
        let scroller = at(2, Role::GenericContainer, [0., 50., 400., 800.], vec![list]);
        vec![header, scroller.clips()]
    };
    assert_eq!(found(screen(), 200., 20.), Some(1));
    assert_eq!(found(screen(), 200., 48.), Some(1));
    assert_eq!(found(screen(), 200., 60.), Some(5));
    assert_eq!(found(screen(), 200., 300.), None);
    assert_eq!(heard(screen()).len(), 4);
}

#[test]
fn a_finger_finds_a_rows_own_button_before_the_row() {
    let row = || {
        at(
            1,
            Role::ListItem,
            [0., 0., 400., 40.],
            vec![at(2, Role::Button, [300., 0., 400., 40.], vec![]).says("Reply")],
        )
    };
    let row = || vec![row().says("Mina, hello")];
    assert_eq!(found(row(), 350., 20.), Some(2));
    assert_eq!(found(row(), 50., 20.), Some(1));
}

#[test]
fn a_link_with_no_place_of_its_own_is_where_its_text_is() {
    let text = at(
        1,
        Role::Group,
        [10., 10., 200., 30.],
        vec![plain(2, Role::Link, vec![]).says("the plan").pressed()],
    );
    let tree = tree(vec![text.says("read the plan")]);
    let elements = Elements::new(tree.state(), &[]);
    let (link, _) = elements.order[1];
    assert_eq!(elements.bounds(link), Some(Rect::new(10., 10., 200., 30.)));
    let (text, _) = elements.order[0];
    assert_eq!(elements.at(Point::new(50., 20.)), Some(text));
}

/// An artifact's page is a view of the system's over ours, between the title and the composer.
#[test]
fn a_native_view_stands_in_reading_order_among_elements_of_the_view() {
    let page = at(
        1,
        Role::Main,
        [0., 0., 400., 800.],
        vec![
            at(2, Role::Heading, [0., 0., 400., 50.], vec![]).says("Plan"),
            at(3, Role::TextInput, [0., 740., 400., 800.], vec![]).says("Message"),
        ],
    );
    let tree = tree(vec![page.says("Plan")]);
    let native = [Rect::new(0., 50., 400., 740.)];
    let elements = Elements::new(tree.state(), &native);
    let ids = |met: &Met| match met {
        Met::Element(id) => local(&tree, id.node),
        Met::Native(index) => 100 + *index as u64,
    };
    let top: Vec<_> = elements.top().iter().map(ids).collect();
    assert_eq!(top, [2, 100, 3]);
    for met in elements.top() {
        if let Met::Element(id) = met {
            assert_eq!(elements.container_of(*id), None);
        }
    }
}

#[test]
fn a_native_view_under_a_modal_is_not_met() {
    let sheet = at(
        1,
        Role::Dialog,
        [0., 600., 400., 800.],
        vec![button(2, "OK")],
    );
    let tree = tree(vec![sheet.modal()]);
    let elements = Elements::new(tree.state(), &[Rect::new(0., 50., 400., 500.)]);
    assert!(!elements.top().contains(&Met::Native(0)));
}

fn screen(title: Option<(u64, &str)>, rows: std::ops::Range<u64>) -> Elements {
    let mut held: Vec<_> = (title.into_iter())
        .map(|(id, title)| plain(id, Role::Heading, vec![]).says(title))
        .collect();
    held.extend(rows.map(|id| plain(id, Role::ListItem, vec![]).says("a row")));
    held.extend([button(1, "Home"), button(2, "Account")]);
    Elements::new(tree(held).state(), &[])
}

#[test]
fn another_title_is_another_screen() {
    let home = screen(Some((10, "Home")), 20..25);
    let room = screen(Some((11, "general")), 30..40);
    assert!(room.is_another_screen_than(&home, None));
    let same_box = screen(Some((10, "general")), 30..40);
    assert!(same_box.is_another_screen_than(&home, None));
}

#[test]
fn a_title_that_counts_and_a_list_that_scrolls_are_the_same_screen() {
    let inbox = screen(Some((10, "Inbox (3)")), 20..30);
    let one_more = screen(Some((10, "Inbox (4)")), 20..31);
    assert!(!one_more.is_another_screen_than(&inbox, None));

    let sections = |first: u64| {
        let heading = |id: u64| plain(id, Role::Heading, vec![]).says("A section");
        Elements::new(tree(vec![heading(first), heading(first + 1)]).state(), &[])
    };
    assert!(!sections(11).is_another_screen_than(&sections(10), None));
    let arrived = screen(Some((10, "Release notes")), 20..25);
    assert!(!arrived.is_another_screen_than(&screen(None, 20..25), None));
}

#[test]
fn a_search_is_one_screen_whatever_its_results_are_headed() {
    let search = |heading: u64, results: &str| {
        let field = plain(1, Role::SearchInput, vec![]).says("Search");
        let heading = plain(heading, Role::Heading, vec![]).says(results);
        tree(vec![field, heading])
    };
    let (rooms, people) = (search(10, "Rooms"), search(11, "People"));
    let field = people
        .state()
        .root()
        .children()
        .next()
        .map(|field| field.id());
    let [rooms, people] = [rooms, people].map(|tree| Elements::new(tree.state(), &[]));
    assert!(people.is_another_screen_than(&rooms, None));
    assert!(!people.is_another_screen_than(&rooms, field));
}

#[test]
fn a_modal_that_opens_is_another_screen_and_opens_at_its_title() {
    let page = || button(1, "Send");
    let sheet = plain(
        2,
        Role::Dialog,
        vec![
            button(3, "Close"),
            plain(4, Role::Heading, vec![]).says("Add a device"),
        ],
    );
    let before = Elements::new(tree(vec![page()]).state(), &[]);
    let tree = tree(vec![page(), sheet.modal()]);
    let after = Elements::new(tree.state(), &[]);
    assert!(
        after.is_another_screen_than(&before, None) && before.is_another_screen_than(&after, None)
    );
    let opening = after.opening().unwrap();
    assert_eq!(local(&tree, opening.node), 4);
    assert_eq!(after.modal().map(|modal| local(&tree, modal)), Some(2));
}

#[test]
fn an_element_that_moves_is_told_and_one_that_says_something_else_is_not() {
    let row = |top: f64, words: &str| {
        let row = at(1, Role::ListItem, [0., top, 400., top + 40.], vec![]).says(words);
        Elements::new(tree(vec![row]).state(), &[])
    };
    assert!(row(40., "typing").moved_from(&row(0., "typing")));
    assert!(!row(0., "typing more").moved_from(&row(0., "typing")));
}

#[test]
fn live_words_are_announced_once() {
    let strip = |inner: &str| {
        let mut strip = plain(1, Role::Status, vec![words(2, inner)]).says("Reconnecting…");
        strip.node.set_live(accesskit::Live::Polite);
        tree(vec![strip])
    };
    let said = |tree: &Tree, id: u64| {
        let node = tree
            .state()
            .node_by_tree_local_id(NodeId(id), TreeId::ROOT)
            .unwrap();
        announced(&node)
    };
    let same = strip("Reconnecting…");
    assert_eq!(said(&same, 1).as_deref(), Some("Reconnecting…"));
    assert_eq!(said(&same, 2), None);
    let more = strip("3 of 5");
    assert_eq!(said(&more, 2).as_deref(), Some("3 of 5"));
}

#[test]
fn the_keys_in_a_plain_box_move_the_reader_nowhere() {
    let field = plain(2, Role::TextInput, vec![]).says("Message");
    let mut root = plain(1, Role::Group, vec![field, button(3, "Send")]);
    root.node.add_action(Action::Focus);
    let tree = tree(vec![root]);
    let elements = Elements::new(tree.state(), &[]);
    let node = |id: u64| {
        tree.state()
            .node_by_tree_local_id(NodeId(id), TreeId::ROOT)
            .unwrap()
    };
    assert_eq!(elements.element_for(node(1)), None);
    let field = elements.element_for(node(2)).unwrap();
    assert_eq!(elements.words(field), Some("Message"));
}
