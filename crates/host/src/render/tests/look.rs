//! `dev/screens/README.md`: open a series of routes in one seat of the network's own view.
//! Where the app would present a frame, lay it out headlessly. Once the seat stands, keep
//! the requested element alone, at its display density, from the very scene gpui drew.
use super::*;
use crate::runtime::{Network, Seat, Until, chain_named, intern, route_to, serve_starts};
use gpui_kit::component::Root;
use gpui_kit::{AnyWindowHandle, HeadlessAppContext};
use picture_pixels::rendering_app;
use std::path::PathBuf;

#[derive(serde::Deserialize)]
struct Route {
    route: String,
    required: String,
}

#[derive(serde::Deserialize)]
struct Look {
    program: String,
    routes: Vec<Route>,
    element: String,
    size: [u32; 2],
    scale: u32,
    touch: bool,
    dark: bool,
    cache: PathBuf,
    out: PathBuf,
}

struct Alone {
    seat: Entity<Seat>,
    _moved: Subscription,
}

impl Render for Alone {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let seat = self.seat.read(cx);
        let drawn = match (seat.standin(), seat.tree()) {
            (Some(standin), _) => standin.element(self.seat.clone(), cx),
            (None, Some(tree)) => gpui_kit::AnyView::from(tree).into_any_element(),
            (None, None) => div().into_any_element(),
        };
        snap::framed(drawn, cx)
    }
}

fn draw_through_callbacks(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    loop {
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        cx.run_until_parked();
        let ran = cx
            .update_window(window, |_, window, cx| window.simulate_next_frame(cx))
            .unwrap();
        if ran == 0 {
            return;
        }
        cx.run_until_parked();
    }
}

fn settled(cx: &mut HeadlessAppContext, window: AnyWindowHandle, seat: &Entity<Seat>) {
    loop {
        cx.run_until_parked();
        let (tell, changed) = async_channel::bounded(1);
        let _wake = cx.update(|cx| {
            let view = seat.read(cx).tree();
            let also = tell.clone();
            let moved = cx.observe(seat, move |_, _| {
                let _ = tell.try_send(());
            });
            let drawn = view.map(|tree| {
                cx.observe(&tree, move |_, _| {
                    let _ = also.try_send(());
                })
            });
            (moved, drawn)
        });
        draw_through_callbacks(cx, window);
        if changed.try_recv().is_ok() {
            continue;
        }
        let wait = seat.update(cx, |seat, _| {
            if !seat.in_flight() && seat.has_come() {
                assert!(seat.standin().is_none(), "the seat could not open");
                None
            } else {
                Some(seat.next_landing())
            }
        });
        let Some(landing) = wait else { return };
        cx.foreground_executor().block_test(async {
            futures::future::select(landing, std::pin::pin!(changed.recv())).await;
        });
    }
}

fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &str) -> [i32; 4] {
    cx.update_window(window, |_, window, _| {
        let found = window
            .try_find(crate::render::view_id(id))
            .unwrap_or_else(|| panic!("no {id} on screen"));
        let b = found.bounds();
        [b.left(), b.top(), b.right(), b.bottom()].map(|p| f32::from(p).round() as i32)
    })
    .unwrap()
}

fn shot(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    [left, top, right, bottom]: [i32; 4],
    scale: u32,
) -> image::RgbaImage {
    let whole = cx.capture_screenshot(window).expect("a picture");
    assert!(
        left >= 0
            && top >= 0
            && right as u32 * scale <= whole.width()
            && bottom as u32 * scale <= whole.height(),
        "part of the element is outside the window"
    );
    image::imageops::crop_imm(
        &whole,
        left as u32 * scale,
        top as u32 * scale,
        (right - left) as u32 * scale,
        (bottom - top) as u32 * scale,
    )
    .to_image()
}

#[test]
fn only_the_named_element_at_the_displays_density() {
    let mut cx = rendering_app(Arc::new(()));
    let map = container_with_style(
        "map",
        div()
            .absolute()
            .left(px(6.))
            .top(px(9.))
            .w(px(32.))
            .h(px(15.))
            .bg(rgb(0xff0000))
            .style()
            .clone(),
        [],
    );
    let root = container_with_style(
        "page",
        div().size_full().bg(rgb(0xffffff)).style().clone(),
        [map],
    );
    let window = cx
        .open_window(size(px(60.), px(40.)), |_, cx| {
            cx.new(|_| ViewTree::new(root))
        })
        .unwrap()
        .into();
    for scale in [3, 1] {
        cx.simulate_window_scale_factor_change(window, scale as f32);
        let moved = Rc::new(std::cell::Cell::new(false));
        let after_layout = moved.clone();
        cx.update_window(window, |_, window, _| {
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, _| after_layout.set(true));
            });
        })
        .unwrap();
        cx.run_until_parked();
        draw_through_callbacks(&mut cx, window);
        assert!(moved.get(), "the command queued by the next frame ran");
        let area = bounds(&mut cx, window, "map");
        assert_eq!(area, [6, 9, 38, 24]);
        let map = shot(&mut cx, window, area, scale);
        assert_eq!(map.dimensions(), (32 * scale, 15 * scale));
        assert!(map.pixels().all(|p| p.0 == [255, 0, 0, 255]));
    }
}

#[test]
#[ignore]
fn look() {
    let look: Look = serde_json::from_reader(std::io::stdin().lock()).expect("the shots to take");
    let program = intern(&look.program);
    let id = look.element;
    let [width, height] = look.size;
    let scale = look.scale;
    let mut body = (width as f32, height as f32);
    crate::contract::install_runner(Arc::new(crate::runner::WasmtimeRunner::new(
        crate::contract::RunnerConfig {
            cache_dir: Some(look.cache),
            compile_apart: None,
        },
    )));
    crate::contract::testing::touch_first_for_test(look.touch);
    let mut cx = rendering_app(Arc::new(gpui_kit::assets::AllAssets));
    cx.allow_parking();
    cx.update(|cx| {
        snap::theme(look.dark, cx);
        cx.set_reduce_motion(true);
        serve_starts(cx);
    });
    let node = std::env::var("DUCKTAPE_NODE").expect("a node to read");
    let client = crate::backend::rpc_client(node);
    let status = rt::task::handle()
        .block_on(client.status())
        .unwrap_or_else(|_| panic!("the node did not say what it is"));
    let chain = chain_named(&status.network, &status.genesis);
    let keys = crate::backend::test_seats().of(&chain, &status.network);
    let network = Network::without_feeds();
    network
        .connected(&client, &keys, false)
        .unwrap_or_else(|_| panic!("the node is of another network"));
    let seat = cx.new(|cx| Seat::on(network.clone(), program, 1, cx));
    route_to(&network, program, 1, look.routes[0].route.clone());
    let window = cx
        .open_window(size(px(body.0), px(body.1)), |window, cx| {
            seat.update(cx, |seat, cx| {
                seat.place(window.window_handle(), Some(body), true, cx)
            });
            let alone = cx.new(|cx| Alone {
                _moved: cx.observe(&seat, |_, _, cx| cx.notify()),
                seat: seat.clone(),
            });
            cx.new(|cx| Root::new(alone, window, cx))
        })
        .unwrap();
    let window: AnyWindowHandle = window.into();
    cx.simulate_window_scale_factor_change(window, scale as f32);
    for (index, Route { route, required }) in look.routes.into_iter().enumerate() {
        if index != 0 {
            seat.update(&mut *cx, |seat, cx| {
                route_to(&network, program, seat.instance(), route);
                seat.goes_elsewhere(Until::ItStandsThere, cx);
            });
        }
        settled(&mut cx, window, &seat);
        let mut area = bounds(&mut cx, window, &id);
        let [left, top, right, bottom] = area;
        let extra = (
            width as i32 - (right - left),
            height as i32 - (bottom - top),
        );
        if extra != (0, 0) {
            body.0 += extra.0 as f32;
            body.1 += extra.1 as f32;
            cx.update_window(window, |_, w, _| w.resize(size(px(body.0), px(body.1))))
                .unwrap();
            cx.simulate_window_scale_factor_change(window, scale as f32);
            seat.update(&mut *cx, |seat, cx| {
                seat.place(window, Some(body), true, cx)
            });
            settled(&mut cx, window, &seat);
            area = bounds(&mut cx, window, &id);
        }
        let [left, top, right, bottom] = area;
        assert_eq!(
            [right - left, bottom - top],
            [width as i32, height as i32],
            "the element does not fill the space"
        );
        bounds(&mut cx, window, &required);
        let picture = shot(&mut cx, window, area, scale);
        picture
            .save(look.out.join(format!("{index}.png")))
            .expect("write picture");
    }
}
