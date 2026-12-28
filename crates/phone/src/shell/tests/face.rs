//! The face at the head of the Settings tab: the account's own picture as its network names it.
use super::*;
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::render::{KeptPicture, Worn};
use ducktape_host::session::{KnownState, SessionState, Wearer};

const GENESIS: [u8; 32] = [1; 32];

#[gpui_kit::test]
fn the_account_wears_its_picture_and_the_pattern_of_its_name_only_where_it_has_none(
    cx: &mut TestAppContext,
) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let mut known = KnownState::reached(vec![RecentEndpoint {
        network: "lab".into(),
        url: "https://north.example".into(),
        genesis: Some(GENESIS),
        ..Default::default()
    }]);
    known.networks[0].account = Some(9);
    shared.session.update(cx, |session, cx| {
        let on_it = SessionState {
            network: "lab".into(),
            genesis: Some(GENESIS),
            ..session.get().clone()
        };
        session.seed(on_it, cx);
    });
    seed_found(&shared, None, false, cx);
    root.update(cx, |root, cx| root.pick(Tab::Account, cx));
    run_out(cx);
    let draws = |wears: Worn, cx: &mut VisualTestContext| -> (bool, Vec<f32>) {
        let mut known = known.clone();
        match wears {
            Worn::Nothing => {}
            Worn::Unread => _ = known.unread.insert(Wearer::Holder(GENESIS)),
            Worn::Picture(picture) => _ = known.pictures.insert(Wearer::Holder(GENESIS), picture),
        }
        shared.known.update(cx, |it, cx| it.seed(known, cx));
        run_out(cx);
        let images: Vec<_> = cx.update(|window, cx| {
            ducktape_host::render::draw_frame(window, cx);
            let scale = window.scale_factor();
            (window.painted_images().iter())
                .map(|image| image.bounds.map(|side| px(side.as_f32() / scale)))
                .collect()
        });
        let face = cx.debug_bounds("account/face").expect("the face");
        let on_the_face = images.iter().filter(|image| face.contains(&image.center()));
        let sides = on_the_face.map(|image| image.size.width.as_f32().round());
        let sides = sides.collect();
        (cx.debug_bounds("face/pattern").is_some(), sides)
    };
    let picture = |shade| Worn::Picture(KeptPicture::of_shade(shade));
    let worn = |cx: &mut VisualTestContext| {
        root.read_with(cx, |root, cx| root.drawn.heading(cx).face.clone())
    };
    assert_eq!(draws(Worn::Nothing, cx), (true, vec![]));
    assert_eq!(draws(Worn::Unread, cx), (false, vec![]), "it is on its way");
    assert_eq!(draws(picture(1), cx), (false, vec![40.]));
    assert_eq!(draws(picture(2), cx), (false, vec![40.]), "another picture");
    assert_eq!(worn(cx), picture(2));
    assert_eq!(draws(Worn::Nothing, cx), (true, vec![]), "it was taken off");
}
