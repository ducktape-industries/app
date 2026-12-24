//! Motion filmed: trees drawn by wgpu's headless renderer while gpui's clock steps a frame at a
//! time, never on real time: `film` (`--ignored`, `FILM_OUT` a folder) writes each scene as GIFs, before
//! (every motion dropped, as a host before motion drew it) and after. Tests read gpui's scene (motion.rs).
use super::*;
use gpui_kit::{AnyWindowHandle, HeadlessAppContext, PlatformHeadlessRenderer};
use std::time::Duration;

const FRAME: Duration = Duration::from_millis(20);
const INK: u32 = 0x1f2328;
const QUIET: u32 = 0x57606a;
const FAINT: u32 = 0xd0d7de;
const ACCENT: u32 = 0x0969da;
const CHOSEN: u32 = 0xddf4ff;
const PRESSED: u32 = 0x0550ae;
const AGENT: u32 = 0x7a4bd8;
const AGENT_SOFT: u32 = 0xf0eafc;

struct Shot {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct Framed(Entity<ViewTree>);

impl Render for Framed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut frame = div();
        frame.text_style().font_fallbacks = Some(crate::fonts::fallback_chain());
        frame.text_style().font_family = Some(crate::fonts::FAMILY_UI.into());
        frame
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(INK))
            .child(self.0.clone())
    }
}

struct Camera {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    tree: Entity<ViewTree>,
}

impl Camera {
    fn open(width: f32, height: f32, first: wire::Node) -> Self {
        let text = Arc::new(crate::fonts::font_fallback::text_system());
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
            let renderer: Box<dyn PlatformHeadlessRenderer> =
                Box::new(gpui_wgpu::WgpuHeadlessRenderer::new()?);
            Ok(Some(renderer))
        });
        cx.update(gpui_kit::init);
        let tree = cx.new(|_| ViewTree::new(first));
        let held = tree.clone();
        let window: AnyWindowHandle = cx
            .open_window(size(px(width), px(height)), |_, cx| {
                cx.new(|_| Framed(held))
            })
            .unwrap()
            .into();
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        let mut camera = Self { cx, window, tree };
        camera.draw();
        camera
    }

    fn draw(&mut self) {
        self.tree.update(&mut self.cx, |_, cx| cx.notify());
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    fn shot(&mut self) -> Shot {
        let image = self.cx.capture_screenshot(self.window).unwrap();
        Shot {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        }
    }

    fn show(&mut self, root: wire::Node) -> Shot {
        self.tree
            .update(&mut self.cx, |tree, cx| tree.replace(root, &[], cx));
        self.draw();
        self.shot()
    }

    fn roll(&mut self, frames: usize) -> Vec<Shot> {
        (0..frames)
            .map(|_| {
                self.cx.advance_clock(FRAME);
                self.cx.run_until_parked();
                self.draw();
                self.shot()
            })
            .collect()
    }

    fn hover(&mut self, at: gpui_kit::Point<gpui_kit::Pixels>) {
        let input = gpui_kit::MouseMoveEvent {
            position: at,
            pressed_button: None,
            modifiers: Default::default(),
        }
        .to_platform_input();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(input, cx);
            })
            .unwrap();
        self.draw();
    }

    fn press(&mut self, at: gpui_kit::Point<gpui_kit::Pixels>, down: bool) -> Shot {
        let input = match down {
            true => gpui_kit::MouseDownEvent {
                position: at,
                modifiers: Default::default(),
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            false => gpui_kit::MouseUpEvent {
                position: at,
                modifiers: Default::default(),
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
            }
            .to_platform_input(),
        };
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(input, cx);
            })
            .unwrap();
        self.draw();
        self.shot()
    }
}

#[derive(Clone, Copy)]
enum Film {
    Before,
    After,
}

impl Film {
    fn tree(self, node: wire::Node) -> wire::Node {
        match self {
            Film::Before => still(node),
            Film::After => node,
        }
    }
}

fn still(node: wire::Node) -> wire::Node {
    match node {
        wire::Node::Container(mut container) => {
            if let Some(interactivity) = container.interactivity.as_mut() {
                interactivity.motion = None;
            }
            container.children = container.children.into_iter().map(still).collect();
            wire::Node::Container(container)
        }
        other => other,
    }
}

fn look(mut style: gpui_kit::Div) -> wire::StyleId {
    crate::render::test_style(style.style().clone())
}

fn timing(duration_ms: u32, bezier: [f32; 4]) -> wire::Timing {
    wire::Timing {
        duration_ms,
        delay_ms: 0,
        curve: wire::Curve {
            bezier: Some(bezier),
            ..Default::default()
        },
    }
}

fn arrive() -> wire::Timing {
    timing(250, [0.05, 0.7, 0.1, 1.0])
}

fn leave() -> wire::Timing {
    timing(200, [0.3, 0.0, 0.8, 0.15])
}

fn change() -> wire::Timing {
    timing(200, [0.2, 0.0, 0.0, 1.0])
}

fn faded(rise: f32) -> wire::Pose {
    wire::Pose {
        style: Some(look(div().opacity(0.))),
        translate: Some([0., rise]),
        ..Default::default()
    }
}

fn appears() -> wire::Motion {
    wire::Motion {
        enter: Some(wire::Enter {
            pose: faded(4.),
            timing: arrive(),
            joining: false,
        }),
        exit: Some(wire::Exit {
            pose: faded(0.),
            timing: leave(),
            dust: false,
        }),
        change: Some(change()),
        ..Default::default()
    }
}

fn changes() -> wire::Motion {
    wire::Motion {
        change: Some(change()),
        press: Some(wire::Press {
            timing: change(),
            ripple: None,
        }),
        ..Default::default()
    }
}

fn boxed(
    key: &str,
    style: gpui_kit::Div,
    motion: Option<wire::Motion>,
    active: Option<gpui_kit::Div>,
    children: Vec<wire::Node>,
) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: look(style),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: motion.map(Box::new),
            active: active.map(look),
            ..Default::default()
        })),
        children,
    })
}

fn words(key: &str, content: &str, colour: Option<u32>) -> wire::Node {
    let style = div().text_size(px(14.));
    let style = match colour {
        Some(colour) => style.text_color(rgb(colour)),
        None => style,
    };
    wire::Node::Text(view_wire::TextNode {
        id: Some(named_id(key)),
        style: look(style),
        content: content.into(),
        transform: None,
    })
}

fn page(children: Vec<wire::Node>) -> wire::Node {
    boxed(
        "page",
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.)),
        None,
        None,
        children,
    )
}

fn bytes(hex: u32) -> [u8; 3] {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

fn dots_gif() -> Vec<u8> {
    const SIDE: u16 = 12;
    const DOTS: u16 = 3;
    let width = SIDE * (2 * DOTS - 1);
    let palette = [[0, 0, 0], bytes(QUIET), bytes(FAINT)].concat();
    let mut encoder = gif::Encoder::new(Vec::new(), width, SIDE, &palette).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for step in 0..DOTS {
        let buffer: Vec<u8> = (0..SIDE)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    let cell = x / SIDE;
                    let centre = f32::from(SIDE) / 2.;
                    let across = f32::from(x % SIDE) + 0.5 - centre;
                    let down = f32::from(y) + 0.5 - centre;
                    let inside = across * across + down * down <= centre * centre;
                    match (cell.is_multiple_of(2) && inside, cell / 2 == step) {
                        (false, _) => 0,
                        (true, true) => 1,
                        (true, false) => 2,
                    }
                })
            })
            .collect();
        let frame = gif::Frame {
            width,
            height: SIDE,
            buffer: buffer.into(),
            delay: 40,
            transparent: Some(0),
            dispose: gif::DisposalMethod::Background,
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    encoder.into_inner().unwrap()
}

fn dots() -> wire::Node {
    wire::Node::Image {
        id: Some(named_id("dots")),
        hash: 1644,
        data: Some(wire::ImageData::Encoded(dots_gif())),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: look(div().w(px(30.)).h(px(6.)).flex_none()),
        interactivity: Default::default(),
    }
}

fn waits(film: Film) -> Vec<Shot> {
    let line = match film {
        Film::Before => boxed(
            "wait",
            div().flex().items_center(),
            None,
            None,
            vec![words("words", "Sending…", Some(QUIET))],
        ),
        Film::After => boxed(
            "wait",
            div().flex().items_center().gap(px(6.)),
            None,
            None,
            vec![words("words", "Sending", Some(QUIET)), dots()],
        ),
    };
    Camera::open(220., 64., page(vec![line])).roll(75)
}

fn light(film: Film) -> Vec<Shot> {
    let motion = wire::Motion {
        repeat: Some(wire::Repeat {
            timing: wire::Timing {
                duration_ms: 1900,
                delay_ms: 0,
                curve: wire::Curve {
                    steps: Some(57),
                    ..Default::default()
                },
            },
            light: Some(wire::Light {
                rest: 0.5,
                reach: 54.,
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let said = boxed(
        "said",
        div().text_color(rgb(AGENT)),
        Some(motion),
        None,
        vec![words("words", "생각하고 있어요", None)],
    );
    let chip = boxed(
        "chip",
        div()
            .rounded(px(6.))
            .px(px(8.))
            .py(px(2.))
            .bg(rgb(AGENT_SOFT)),
        None,
        None,
        vec![film.tree(said)],
    );
    Camera::open(160., 40., page(vec![chip])).roll(95)
}

fn link(copied: bool) -> wire::Node {
    let (key, text, colour) = match copied {
        true => ("copied", "Copied", ACCENT),
        false => ("copy", "Copy link", INK),
    };
    boxed(
        key,
        div(),
        Some(appears()),
        None,
        vec![words(&format!("{key}-words"), text, Some(colour))],
    )
}

fn copied(film: Film) -> Vec<Shot> {
    let mut camera = Camera::open(220., 64., film.tree(page(vec![link(false)])));
    let mut shots = camera.roll(15);
    shots.push(camera.show(film.tree(page(vec![link(true)]))));
    shots.extend(camera.roll(40));
    shots.push(camera.show(film.tree(page(vec![link(false)]))));
    shots.extend(camera.roll(30));
    shots
}

fn rows(chosen: usize) -> wire::Node {
    let row = |n: usize, name: &str| {
        let style = div()
            .w(px(180.))
            .h(px(32.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(6.));
        let style = match n == chosen {
            true => style.bg(rgb(CHOSEN)).text_color(rgb(ACCENT)),
            false => style.bg(rgb(0xffffff)).text_color(rgb(INK)),
        };
        boxed(
            &format!("row-{n}"),
            style,
            Some(changes()),
            None,
            vec![words(&format!("row-{n}-words"), name, None)],
        )
    };
    page(vec![
        row(0, "general"),
        row(1, "engineering"),
        row(2, "alive"),
    ])
}

fn chosen_rows(film: Film) -> Vec<Shot> {
    let mut camera = Camera::open(220., 140., film.tree(rows(0)));
    let mut shots = camera.roll(15);
    for chosen in [1, 2, 0] {
        shots.push(camera.show(film.tree(rows(chosen))));
        shots.extend(camera.roll(25));
    }
    shots
}

fn card() -> wire::Node {
    let turned = |turns: f32| wire::Pose {
        style: Some(look(div().opacity(0.))),
        scale: Some(0.5),
        rotate_turns: Some(turns),
        ..Default::default()
    };
    let motion = wire::Motion {
        enter: Some(wire::Enter {
            pose: turned(0.25),
            timing: arrive(),
            joining: false,
        }),
        exit: Some(wire::Exit {
            pose: turned(-0.25),
            timing: leave(),
            dust: false,
        }),
        ..Default::default()
    };
    boxed(
        "card",
        div().w(px(72.)).h(px(72.)).rounded(px(12.)).bg(rgb(ACCENT)),
        Some(motion),
        None,
        Vec::new(),
    )
}

fn turn(film: Film) -> Vec<Shot> {
    let mut camera = Camera::open(160., 160., page(Vec::new()));
    let mut shots = camera.roll(10);
    shots.push(camera.show(film.tree(page(vec![card()]))));
    shots.extend(camera.roll(35));
    shots.push(camera.show(film.tree(page(Vec::new()))));
    shots.extend(camera.roll(25));
    shots
}

fn button() -> wire::Node {
    let mut button = boxed(
        "button",
        div()
            .w(px(120.))
            .h(px(40.))
            .rounded(px(8.))
            .bg(rgb(ACCENT))
            .text_color(rgb(0xffffff))
            .flex()
            .items_center()
            .justify_center(),
        Some(changes()),
        Some(div().bg(rgb(PRESSED))),
        vec![words("button-words", "Send", None)],
    );
    if let wire::Node::Container(container) = &mut button
        && let Some(interactivity) = container.interactivity.as_mut()
    {
        interactivity.on_click = Some(1);
    }
    button
}

fn press(film: Film) -> Vec<Shot> {
    let mut camera = Camera::open(200., 100., film.tree(page(vec![button()])));
    let middle = gpui_kit::point(px(100.), px(50.));
    camera.hover(middle);
    let mut shots = camera.roll(10);
    shots.push(camera.press(middle, true));
    shots.extend(camera.roll(20));
    shots.push(camera.press(middle, false));
    shots.extend(camera.roll(25));
    shots
}

fn write_gif(shots: &[Shot], path: &std::path::Path) {
    let (width, height) = (shots[0].width as u16, shots[0].height as u16);
    let mut encoder = gif::Encoder::new(Vec::new(), width, height, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for shot in shots {
        let mut rgba = shot.rgba.clone();
        let mut frame = gif::Frame::from_rgba_speed(width, height, &mut rgba, 10);
        frame.delay = (FRAME.as_millis() / 10) as u16;
        encoder.write_frame(&frame).unwrap();
    }
    std::fs::write(path, encoder.into_inner().unwrap()).unwrap();
}

type Scene = fn(Film) -> Vec<Shot>;

const SCENES: [(&str, Scene); 6] = [
    ("light", light),
    ("waits", waits),
    ("copied", copied),
    ("rows", chosen_rows),
    ("scale-rotate", turn),
    ("press", press),
];

#[test]
#[ignore]
fn film() {
    let out = std::path::PathBuf::from(std::env::var("FILM_OUT").expect("FILM_OUT names a folder"));
    for (name, scene) in SCENES {
        write_gif(
            &scene(Film::Before),
            &out.join(format!("{name}-before.gif")),
        );
        write_gif(&scene(Film::After), &out.join(format!("{name}-after.gif")));
    }
}
