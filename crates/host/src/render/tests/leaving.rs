//! What a screen reader meets while something goes: the page that came and not the one still sliding
//! off, no sheet on its way down, no node its view took away. And how it goes: as it stood, a list at
//! the rows it was scrolled to.
use super::*;
use gpui_kit::{Role, VisualTestContext};

fn titled(key: &str, depth: Option<u32>) -> wire::Node {
    let title = labelled(&format!("{key}-title"), key, wire::Interactivity::default());
    let page = wire::Interactivity {
        page: depth,
        ..Default::default()
    };
    let page = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
        interactivity: Some(Box::new(page)),
        children: vec![title],
    });
    sized("view", page, Some(fill()), Some(fill()))
}

fn labelled(id: &str, words: &str, own: wire::Interactivity) -> wire::Node {
    let mut own = own;
    own.role = Some(Role::Heading);
    own.aria.label = Some(words.into());
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(id)),
        style: crate::render::test_style(div().w(px(200.)).h(px(40.)).style().clone()),
        interactivity: Some(Box::new(own)),
        children: Vec::new(),
    })
}

fn sheet(open: bool) -> wire::Node {
    let copy = labelled("copy", "Copy text", Default::default());
    sheet_of(open.then_some(copy))
}

fn sheet_of(held: Option<wire::Node>) -> wire::Node {
    let sheet = held.map(|held| wire::Node::Sheet {
        id: named_id("actions"),
        label: Some("Message actions".into()),
        style: crate::render::plain_style(),
        detents: vec![0.5],
        on_dismiss: None,
        docks_below: None,
        child: Box::new(held),
    });
    let under = labelled("room", "room", Default::default());
    let children = std::iter::once(under).chain(sheet);
    let page = container("page", children);
    sized("view", page, Some(fill()), Some(fill()))
}

fn goes(id: &str) -> wire::Node {
    let exit = wire::Exit {
        timing: wire::Timing {
            duration_ms: 200,
            ..Default::default()
        },
        ..Default::default()
    };
    let own = wire::Interactivity {
        motion: Some(Box::new(wire::Motion {
            exit: Some(exit),
            ..Default::default()
        })),
        ..Default::default()
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(id)),
        style: crate::render::test_style(div().w(px(200.)).h(px(40.)).style().clone()),
        interactivity: Some(Box::new(own)),
        children: vec![text("words", id)],
    })
}

struct Reader {
    tree: Entity<ViewTree>,
    native: VisualTestContext,
}

impl Reader {
    fn of(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(390.), px(844.)), |_, _| ViewTree::new(root));
        let tree = window.root(cx).unwrap();
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
        native.update(crate::render::refresh_and_draw);
        Self { tree, native }
    }

    fn turns(&mut self, root: wire::Node) {
        self.tree
            .update(&mut self.native, |tree, cx| tree.replace(root, &[], cx));
        self.native.update(crate::render::draw_frame);
    }

    fn rests(&mut self) {
        let slide = crate::motion::idiom().push.duration * 2;
        self.native.executor().advance_clock(slide);
        for _ in 0..2 {
            self.native.update(crate::render::refresh_and_draw);
        }
    }

    /// The titles and words in the tree, and those of them that nothing around hides.
    fn said(&mut self) -> [Vec<String>; 2] {
        let json = self
            .native
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("a tree");
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let nodes = tree["nodes"].as_object().unwrap();
        let [mut drawn, mut met] = [Vec::new(), Vec::new()];
        let mut left = vec![(tree["root"].as_str().expect("a root"), false)];
        while let Some((key, hidden)) = left.pop() {
            let node = &nodes[key];
            let aria = &node["aria"];
            let hidden = hidden || aria["hidden"] == true;
            if aria["role"] == "Heading" || aria["role"] == "Label" {
                let words = aria["label"].as_str().or(aria["value"].as_str());
                let words = words.unwrap_or_default().to_owned();
                met.extend((!hidden).then(|| words.clone()));
                drawn.push(words);
            }
            let children = node["children"].as_array().into_iter().flatten();
            left.extend(children.filter_map(|child| Some((child.as_str()?, hidden))));
        }
        drawn.sort();
        [drawn, met]
    }
}

#[gpui_kit::test]
fn the_page_that_came_is_the_screen_at_once(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let mut reader = Reader::of(titled("rooms", Some(0)), cx);
    assert_eq!(reader.said(), [["rooms"], ["rooms"]]);
    for (key, depth) in [("room", 1), ("rooms", 0)] {
        reader.turns(titled(key, Some(depth)));
        let [drawn, met] = reader.said();
        assert_eq!(drawn, ["room", "rooms"], "the other page is still drawn");
        assert_eq!(met, [key]);
        reader.rests();
        assert_eq!(reader.said(), [[key], [key]]);
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_sheet_going_down_is_met_no_more(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let mut reader = Reader::of(sheet(true), cx);
    assert!(reader.said()[1].contains(&"Copy text".to_owned()));
    reader.turns(sheet(false));
    let [drawn, met] = reader.said();
    assert_eq!(drawn, ["Copy text", "room"], "the sheet is still drawn");
    assert_eq!(met, ["room"]);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_node_its_view_took_away_is_met_no_more(cx: &mut gpui_kit::TestAppContext) {
    let still = || labelled("kept", "kept", Default::default());
    let mut reader = Reader::of(container("view", [still(), goes("gone")]), cx);
    assert_eq!(reader.said()[1].len(), 2);
    reader.turns(container("view", [still()]));
    let [drawn, met] = reader.said();
    assert_eq!(drawn, ["gone", "kept"], "it is still drawn");
    assert_eq!(met, ["kept"]);
}

#[gpui_kit::test]
fn a_picture_that_goes_is_drawn_as_it_was_decoded(cx: &mut gpui_kit::TestAppContext) {
    let picture = wire::Node::Image {
        id: Some(named_id("picture")),
        hash: 7,
        data: Some(wire::ImageData::Rgba {
            width: 256,
            height: 256,
            pixels: vec![255; 256 * 256 * 4],
        }),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Cover,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        plays: None,
    };
    let mut face = goes("face");
    let wire::Node::Container(holder) = &mut face else {
        unreachable!("it is a container")
    };
    holder.style = crate::render::test_style(div().size(px(24.)).style().clone());
    holder.children = vec![picture];
    let mut reader = Reader::of(container("view", [face]), cx);
    let drawn = |reader: &mut Reader| {
        (reader.native).update(|window, cx| {
            let decodes = cx.global::<Rasters>().decodes();
            (window.painted_images().len(), decodes)
        })
    };
    assert_eq!(drawn(&mut reader), (1, 1));
    reader.turns(container("view", []));
    assert_eq!(drawn(&mut reader), (1, 1), "from the raster it had");
}

#[gpui_kit::test]
fn nothing_is_kept_of_a_node_that_is_gone(cx: &mut gpui_kit::TestAppContext) {
    let still = || labelled("kept", "kept", Default::default());
    let mut inside = div().w(px(200.)).h(px(20.));
    inside.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let inside = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("inside")),
        style: crate::render::test_style(inside.style().clone()),
        interactivity: None,
        children: vec![text("more", "more")],
    });
    let mut gone = goes("gone");
    let wire::Node::Container(holder) = &mut gone else {
        unreachable!("it is a container")
    };
    holder.children.push(inside);
    let mut reader = Reader::of(container("view", [still(), gone]), cx);
    let kept = |reader: &Reader| {
        reader.tree.read_with(&reader.native, |tree, _| {
            let within = tree.kept_within(&[Vec::new()]).into_iter();
            let kept = within.chain(tree.scrollers());
            kept.filter(|path| tree.tree.at(path).is_none()).count()
        })
    };
    reader.turns(container("view", [still()]));
    let is_drawn = |reader: &mut Reader| reader.said()[0].contains(&"more".to_owned());
    assert!(is_drawn(&mut reader), "the scroller is drawn while it goes");
    assert_eq!(
        kept(&reader),
        0,
        "by its copy, which the tree keeps nothing of"
    );
    reader.rests();
    reader.turns(container("view", [still()]));
    assert!(!is_drawn(&mut reader));
    assert_eq!(kept(&reader), 0);
}

fn rows_at(path: &[&str], sent: std::ops::Range<usize>) -> wire::Node {
    let mut list = super::uniform_list::uniform_node("rows", 2_000, sent);
    let wire::Node::UniformList { path: at, .. } = &mut list else {
        unreachable!("it is a list")
    };
    *at = path.iter().copied().map(named_id).collect();
    list
}

fn a_list_goes_at_the_rows_it_was_scrolled_to(
    path: &[&str],
    held: impl Fn(Option<wire::Node>) -> wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) {
    let (far, at_the_top) = ("Row 500".to_owned(), "Row 1".to_owned());
    let mut reader = Reader::of(held(Some(rows_at(path, 0..10))), cx);
    reader.rests();
    let list: AuthoredPath = path.iter().copied().map(named_id).collect();
    reader.tree.update(&mut reader.native, |tree, _| {
        let list = tree.uniform_lists.get(&list).expect("the list is drawn");
        (list.scroll).scroll_to_item(500, gpui_kit::ScrollStrategy::Top);
    });
    reader.turns(held(Some(rows_at(path, 495..510))));
    assert!(reader.said()[1].contains(&far));
    reader.turns(held(None));
    let [drawn, met] = reader.said();
    assert!(drawn.contains(&far), "it goes as it stood: {drawn:?}");
    assert!(!met.contains(&far));
    reader.turns(held(Some(rows_at(path, 0..10))));
    reader.rests();
    let [_, met] = reader.said();
    assert!(
        met.contains(&at_the_top),
        "the next begins at its top: {met:?}"
    );
}

#[gpui_kit::test]
fn a_list_in_a_node_that_goes_is_drawn_where_it_stood(cx: &mut gpui_kit::TestAppContext) {
    let held = |list: Option<wire::Node>| {
        let holder = list.map(|list| {
            let mut holder = goes("holder");
            let wire::Node::Container(own) = &mut holder else {
                unreachable!("it is a container")
            };
            own.children.push(list);
            holder
        });
        let still = labelled("kept", "kept", Default::default());
        container("view", std::iter::once(still).chain(holder))
    };
    a_list_goes_at_the_rows_it_was_scrolled_to(&["view", "holder", "rows"], held, cx);
}

#[gpui_kit::test]
fn a_list_in_a_sheet_going_down_is_drawn_where_it_stood(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let path = ["view", "page", "actions", "rows"];
    a_list_goes_at_the_rows_it_was_scrolled_to(&path, sheet_of, cx);
    crate::contract::testing::touch_first_for_test(false);
}
