//! No id a view can send equals one the host invents beside its children
//! (briefs/guest-id-collision.md). Each frame below passed sanitize and
//! crashed the host on dev with "Duplicate a11y node id", or made two
//! elements share one gpui state; now each draws with every node in the
//! tree and every click on its own element.
use super::*;

fn box_of(id: Option<wire::ElementIdWire>, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id,
        style: crate::render::test_style(div().flex().flex_col().style().clone()),
        interactivity: Default::default(),
        children,
    })
}

fn button(id: Option<wire::ElementIdWire>, name: &str, handler: u32) -> wire::Node {
    let mut node = box_of(id, Vec::new());
    if let wire::Node::Container(view_wire::ContainerNode {
        interactivity,
        style,
        ..
    }) = &mut node
    {
        *style = crate::render::test_style(div().w(px(80.)).h(px(24.)).style().clone());
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::Button);
        interactivity.aria.label = Some(name.into());
        interactivity.on_click = Some(handler);
    }
    node
}

#[gpui_kit::test]
fn a_click_on_a_container_spelled_like_a_host_id_fires_its_own_handler(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = axis_container(
        "root",
        Axis::Column,
        [
            button(None, "A", 1),
            button(
                Some(wire::ElementIdWire::NamedInteger(
                    "view-container".into(),
                    0,
                )),
                "B",
                2,
            ),
        ],
    );
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    let centre = point(px(40.), px(24. + 8. + 12.));
    native.simulate_mouse_move(centre, None, Default::default());
    native.simulate_mouse_down(centre, MouseButton::Left, Default::default());
    native.simulate_mouse_up(centre, MouseButton::Left, Default::default());
    let clicked: Vec<u32> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Click { handler, .. } => Some(*handler),
            _ => None,
        })
        .collect();
    assert_eq!(clicked, [2]);
}

const FX_K: u64 = 0xf135_7aea_2e62_a9c5;
const FX_ROTATE: u32 = 26;
const RE_DERIVE: &str = "the forged ids no longer collide as sent, so FxHasher's arithmetic, \
    gpui's path hash or ElementId's layout changed: re-derive the forgery for the new arithmetic";

fn fx_k_inverse() -> u64 {
    let mut inverse = FX_K;
    for _ in 0..6 {
        inverse = inverse.wrapping_mul(2u64.wrapping_sub(FX_K.wrapping_mul(inverse)));
    }
    assert_eq!(FX_K.wrapping_mul(inverse), 1);
    inverse
}

fn path_hash(ids: &[gpui_kit::ElementId]) -> u64 {
    use std::hash::{Hash, Hasher};
    ids.iter().fold(0, |prefix, id| {
        let mut hasher = rustc_hash::FxHasher::with_seed(prefix as usize);
        id.hash(&mut hasher);
        hasher.finish()
    })
}

fn under(prefix: &[gpui_kit::ElementId], last: gpui_kit::ElementId) -> u64 {
    path_hash(&[prefix, &[last]].concat())
}

#[test]
fn an_integer_a_view_solves_for_a_host_controls_node_id_lands_elsewhere() {
    let seat = [crate::render::host_id("seat")];
    let host = under(&seat, crate::render::host_id("approve"));
    let prefix = path_hash(&seat);
    let x = host
        .rotate_right(FX_ROTATE)
        .wrapping_mul(fx_k_inverse())
        .wrapping_sub(prefix.wrapping_add(1).wrapping_mul(FX_K));
    assert_eq!(
        under(&seat, gpui_kit::ElementId::Integer(x)),
        host,
        "{RE_DERIVE}"
    );
    let lowered = native_id(&wire::ElementIdWire::Integer(x));
    assert_ne!(under(&seat, lowered), host);
}

#[test]
fn two_sibling_ids_that_collide_as_sent_land_apart() {
    let k_inverse = fx_k_inverse();
    let name_term = |name: &'static str| {
        use std::hash::{Hash, Hasher};
        let mut hasher = rustc_hash::FxHasher::with_seed(0);
        gpui_kit::SharedString::from(name).hash(&mut hasher);
        hasher
            .finish()
            .rotate_right(FX_ROTATE)
            .wrapping_mul(k_inverse)
            .wrapping_sub(0xff)
            .wrapping_mul(k_inverse)
    };
    let row = 7u64;
    let cell = row.wrapping_add(
        name_term("row")
            .wrapping_sub(name_term("cell"))
            .wrapping_mul(FX_K)
            .wrapping_mul(FX_K),
    );
    let seat = [crate::render::host_id("seat")];
    for prefix in [&[][..], &seat[..]] {
        let as_sent = |name: &'static str, at: u64| {
            under(prefix, gpui_kit::ElementId::NamedInteger(name.into(), at))
        };
        assert_eq!(as_sent("row", row), as_sent("cell", cell), "{RE_DERIVE}");
        let lowered = |name: &'static str, at: u64| {
            under(
                prefix,
                native_id(&wire::ElementIdWire::NamedInteger(name.into(), at)),
            )
        };
        assert_ne!(lowered("row", row), lowered("cell", cell));
    }
}

#[test]
fn a_view_id_lowers_to_one_gpui_id_each_time_it_is_drawn() {
    let sent = wire::ElementIdWire::Name("composer".into());
    assert_eq!(native_id(&sent), native_id(&sent));
    assert_ne!(
        native_id(&sent),
        native_id(&wire::ElementIdWire::Name("composer2".into()))
    );
}
