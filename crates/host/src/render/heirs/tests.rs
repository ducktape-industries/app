//! What a frame is asked for names the heirs that all of the tree before it would: trees of every
//! shape lose some of what takes the keys, and each lost handle goes where the whole document says.

use super::*;
use crate::render::tests::named_id;
use gpui_kit::Role;

const TREES: u64 = 200;

struct Dice(u64);

impl Dice {
    fn one_in(&mut self, sides: u64) -> bool {
        self.0 = (self.0)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33).is_multiple_of(sides)
    }
}

fn keys_taken(dice: &mut Dice, id: u64) -> wire::Interactivity {
    let is_a_list = dice.one_in(6);
    let is_a_row = dice.one_in(4);
    let takes_the_keys = dice.one_in(2);
    let by_a_handle = takes_the_keys && dice.one_in(3);
    wire::Interactivity {
        role: match (is_a_list, is_a_row) {
            (true, _) => Some(Role::ListBox),
            (false, true) => Some(Role::ListBoxOption),
            (false, false) => Some(Role::Button),
        },
        focusable: takes_the_keys,
        focus_handle: by_a_handle.then_some(id),
        tab_stop: Some(!dice.one_in(5)),
        aria: wire::Aria {
            active_descendant: dice.one_in(6),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn grown(dice: &mut Dice, depth: usize, named: &mut u64) -> wire::Node {
    *named += 1;
    let id = *named;
    let mut children = Vec::new();
    while depth > 0 && children.len() < 5 && !dice.one_in(5) {
        children.push(grown(dice, depth - 1, named));
    }
    let is_a_dialog = children.len() > 1 && dice.one_in(6);
    if is_a_dialog {
        children.truncate(2);
        return wire::Node::Overlay {
            id: named_id(&format!("dialog-{id}")),
            label: Some("Sure?".into()),
            on_dismiss: None,
            children,
            style: crate::render::plain_style(),
        };
    }
    let hidden = || crate::render::test_style(div().invisible().style().clone());
    let interactivity = keys_taken(dice, id);
    let has_a_name = !dice.one_in(4);
    wire::Node::Container(view_wire::ContainerNode {
        id: has_a_name.then(|| named_id(&format!("box-{id}"))),
        style: match dice.one_in(15) {
            true => hidden(),
            false => crate::render::plain_style(),
        },
        interactivity: (!dice.one_in(3)).then(|| Box::new(interactivity)),
        children,
    })
}

fn after_a_frame(mut node: wire::Node, dice: &mut Dice, named: &mut u64) -> wire::Node {
    if let wire::Node::Overlay { children, .. } = &mut node {
        let is_closed = dice.one_in(3);
        children.truncate(2 - usize::from(is_closed));
        let left = std::mem::take(children).into_iter();
        *children = left
            .map(|child| after_a_frame(child, dice, named))
            .collect();
    }
    if let wire::Node::Container(it) = &mut node {
        if dice.one_in(12) {
            *named += 1;
            it.interactivity = Some(Box::new(keys_taken(dice, *named)));
        }
        let left = std::mem::take(&mut it.children).into_iter();
        for child in left {
            if !dice.one_in(6) {
                it.children.push(after_a_frame(child, dice, named));
            }
        }
    }
    node
}

fn with_handles(tree: &mut ViewTree, dice: &mut Dice, cx: &App) -> Vec<(Held, FocusHandle)> {
    let mut all = Vec::new();
    tree.tree.clone().each(&mut |place, node| {
        let interactivity = node.interactivity().unwrap_or(wire::Interactivity::none());
        let was_drawn = keys::takes_the_keys(interactivity) && !dice.one_in(8);
        if !was_drawn {
            return;
        }
        let handle = cx.focus_handle();
        if let Some(id) = interactivity.focus_handle {
            tree.view_focus_targets.insert(id, handle.clone());
            all.push((Held::View(id), handle));
        } else if node.identity().is_some() {
            let kind = std::mem::discriminant(node);
            (tree.focus_targets).insert(place.path.clone(), (kind, handle.clone()));
            all.push((Held::Path(place.path.clone()), handle));
        }
    });
    all
}

fn by_all_of_it(
    tree: &ViewTree,
    was: &wire::Held,
    styles: &DrawnStyles,
    took: &[(Held, FocusHandle)],
    cx: &App,
) -> Vec<Option<FocusHandle>> {
    let mut places = Vec::new();
    was.each(&mut |place, _| places.push(place.at.clone()));
    let places: Vec<_> = places.iter().map(Vec::as_slice).collect();
    let stood = stands_at(was, &places, styles);
    let stays: Vec<_> = (stood.iter())
        .map(|(held, stand, _)| tree.stops_still(held, stand, cx))
        .collect();
    let heirs = heirs(&stood, &stays);
    (took.iter())
        .map(|(held, handle)| {
            let is_kept = tree.tab_handle(held, cx).as_ref() == Some(handle);
            let at = stood.iter().position(|(stood, ..)| stood == held);
            let heir = at.filter(|_| !is_kept).and_then(|at| heirs[at])?;
            tree.tab_handle(&stood[heir].0, cx)
        })
        .collect()
}

#[gpui_kit::test]
fn what_stood_next_to_the_lost_says_what_all_that_stood_says(cx: &mut gpui_kit::TestAppContext) {
    let (mut heirs_named, mut left_with_none) = (0, 0);
    for seed in 0..TREES {
        let mut dice = Dice(seed);
        let mut named = 0;
        let boxes = (0..6).map(|_| grown(&mut dice, 3, &mut named)).collect();
        let first = wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id("page")),
            style: crate::render::plain_style(),
            interactivity: None,
            children: boxes,
        });
        let next = after_a_frame(first.clone(), &mut dice, &mut named);
        cx.update(|cx| {
            let tree = cx.new(|_| ViewTree::new(first));
            tree.update(cx, |tree, cx| {
                let took = with_handles(tree, &mut dice, cx);
                let (was, styles) = (tree.tree.clone(), tree.styles.clone());
                tree.replace(next, &[], cx);
                let said = by_all_of_it(tree, &was, &styles, &took, cx);
                for ((held, lost), said) in took.iter().zip(said) {
                    let heir = heir_of(&tree.heirs, lost).map(|heir| heir.to.clone());
                    assert_eq!(heir, said, "of {held:?} in tree {seed}");
                    let is_kept = tree.tab_handle(held, cx).as_ref() == Some(lost);
                    heirs_named += usize::from(heir.is_some());
                    left_with_none += usize::from(heir.is_none() && !is_kept);
                }
            });
        });
    }
    assert!(heirs_named > 0, "no tree lost what has an heir");
    assert!(left_with_none > 0, "every heir was near");
}
