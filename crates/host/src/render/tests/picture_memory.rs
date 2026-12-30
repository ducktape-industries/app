//! Large pictures drawn together, as a gallery opens one over a room of others: those in sight have
//! the picture memory first, and each is drawn however little of it is left.
use super::redraw::arrives_with_no_input;
use super::*;
use crate::render::picture_resources::halved;
use crate::runtime::{Framed, Network, Placed, Seat as Pane, seat_drawn_once_for_test};
use futures::FutureExt as _;
use futures::channel::oneshot;
use gpui_kit::TestAppContext;

/// A sixteenth of a device's, the window and the pictures a quarter as wide and high as on one: each is
/// decoded several times over.
const PICTURE_MEMORY: u64 = 4 << 20;
const WINDOW: (f32, f32) = (432., 279.);
const PAGES_APART: f32 = WINDOW.0 + 6.;
const SMALL: u32 = 150;
const SMALL_ONES: usize = 14;

/// A picture a post carries, by the byte its blob's name repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Posted {
    blob: u8,
    sides: (u32, u32),
}

const FIRST: Posted = Posted {
    blob: 0xf1,
    sides: (691, 642),
};
const SECOND: Posted = Posted {
    blob: 0xf2,
    sides: (691, 696),
};

impl Posted {
    fn small(at: usize) -> Self {
        Self {
            blob: at as u8,
            sides: (SMALL, SMALL),
        }
    }

    fn whole_bytes(self) -> usize {
        self.sides.0 as usize * self.sides.1 as usize * 4
    }

    fn png(self) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(self.sides.0, self.sides.1, image::Rgb([self.blob, 40, 90]))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("a PNG");
        bytes.into_inner()
    }

    fn node(self, style: gpui_kit::Div) -> wire::Node {
        let blob = format!("{:02x}", self.blob).repeat(32);
        self.drawn_from(
            wire::ImageData::Blobs(vec![format!("sha256:{blob}")]),
            style,
        )
    }

    fn drawn_from(self, data: wire::ImageData, style: gpui_kit::Div) -> wire::Node {
        let state = |state: &str| {
            let style = div().size(px(10.)).style().clone();
            container_with_style(&format!("{state}/{}", self.blob), style, [])
        };
        wire::Node::Image {
            id: Some(named_id(&format!("picture/{}", self.blob))),
            hash: self.blob.into(),
            data: Some(data),
            label: None,
            image_style: wire::ImageStyle {
                grayscale: false,
                object_fit: wire::ImageObjectFit::Contain,
            },
            loading: true,
            fallback: true,
            state_children: vec![state("loading"), state("fallback")],
            style: crate::render::test_style({ style }.style().clone()),
            interactivity: Default::default(),
            plays: None,
        }
    }
}

fn room() -> wire::Node {
    let small = |at| Posted::small(at).node(div().size(px(60.)).flex_none());
    let style = div().absolute().inset_0().flex().flex_wrap();
    container_with_style(
        "room",
        { style }.style().clone(),
        (0..SMALL_ONES).map(small),
    )
}

fn gallery(front: Posted) -> wire::Node {
    let page = |at: usize, posted: Posted| {
        let pages_on = match (posted == front, at) {
            (true, _) => 0.,
            (false, 0) => -1.,
            (false, _) => 1.,
        };
        let style = div().absolute().top_0().left(px(pages_on * PAGES_APART));
        let picture = posted.node(div().size_full());
        let style = { style.size_full() }.style().clone();
        container_with_style(&format!("page/{at}"), style, [picture])
    };
    let stage = div().absolute().inset_0().overflow_hidden();
    let pages = [page(0, FIRST), page(1, SECOND)];
    let stage = container_with_style("stage", { stage }.style().clone(), pages);
    container_with_style("root", div().size_full().style().clone(), [room(), stage])
}

fn bytes_held_of(posted: Posted, native: &mut gpui_kit::VisualTestContext) -> usize {
    let sides = size(posted.sides.0.into(), posted.sides.1.into());
    let held = native.update(|_, cx| ViewTree::rasters_for_test(cx));
    let mut of_it = held.iter().filter(|raster| raster.size() == sides);
    of_it.next().map_or(0, |raster| raster.bytes())
}

/// The post open in a window, each large picture's bytes held back until it is let land.
struct Post {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    held_back: Vec<(Posted, oneshot::Sender<()>)>,
}

impl Post {
    fn open(root: wire::Node, cx: &mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        crate::backend::hold_pictures_in(PICTURE_MEMORY);
        let mut held_back = Vec::new();
        let small = (0..SMALL_ONES).map(Posted::small);
        let posted: HashMap<u8, _> = (small.chain([FIRST, SECOND]))
            .map(|posted| {
                let (lets_go, waits) = oneshot::channel();
                match posted.sides == (SMALL, SMALL) {
                    true => lets_go.send(()).expect("it is waited for"),
                    false => held_back.push((posted, lets_go)),
                }
                (posted.blob, (waits.shared(), posted.png()))
            })
            .collect();
        let reader = crate::runtime::pictures::PictureReader::of(move |ids| {
            let [abi::BlobId::Sha256(id)] = ids[..] else {
                panic!("one blob a picture");
            };
            let (waits, png) = posted[&id[0]].clone();
            Box::pin(async move {
                waits.await.expect("the post stands");
                Ok(png)
            })
        });
        let window = cx.open_window(size(px(WINDOW.0), px(WINDOW.1)), |_, cx| {
            Seat(cx.new(|_| ViewTree::new(root).with_reader(reader)))
        });
        let seat = window.root(cx).unwrap();
        let tree = seat.read_with(cx, |seat, _| seat.0.clone());
        let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let mut post = Self {
            tree,
            native,
            held_back,
        };
        post.settles();
        post
    }

    fn settles(&mut self) {
        for _ in 0..4 {
            self.native.update(crate::render::draw_frame);
            self.native.run_until_parked();
        }
        (self.native.executor()).advance_clock(crate::motion::FADE.duration * 2);
        self.native.update(crate::render::refresh_and_draw);
    }

    fn lands(&mut self, posted: Posted) {
        let at = self.held_back.iter().position(|(held, _)| *held == posted);
        let (_, lets_go) = self.held_back.remove(at.expect("it is held back"));
        lets_go.send(()).expect("it is waited for");
        self.settles();
    }

    fn turns_to(&mut self, root: wire::Node) {
        arrives_with_no_input(&self.tree, &root, &mut self.native);
        self.settles();
    }

    fn bytes_held_of(&mut self, posted: Posted) -> usize {
        bytes_held_of(posted, &mut self.native)
    }

    fn draws(&mut self, state: &str, posted: Posted) -> bool {
        let id = format!("{state}/{}", posted.blob);
        (self.native).update(|window, _| window.try_find(crate::render::view_id(&id)).is_some())
    }

    fn is_whole_with_the_other_beside_it(&mut self, front: Posted, beside: Posted) {
        for posted in [front, beside] {
            assert!(!self.draws("fallback", posted), "{posted:?} is refused");
            assert!(!self.draws("loading", posted), "{posted:?} is not drawn");
        }
        assert_eq!(self.bytes_held_of(front), front.whole_bytes());
        assert!(self.bytes_held_of(beside) > beside.whole_bytes() / 8);
        let held = self.native.update(|_, cx| crate::render::raster_bytes(cx));
        assert!(held <= PICTURE_MEMORY);
    }
}

fn each_opens_in_front_of_the_other(first: Posted, second: Posted, cx: &mut TestAppContext) {
    let every_small_one = SMALL_ONES * 128 * 128 * 4;
    let all = every_small_one + FIRST.whole_bytes() + SECOND.whole_bytes();
    assert!(all as u64 > PICTURE_MEMORY);
    let mut post = Post::open(gallery(FIRST), cx);
    post.lands(first);
    post.lands(second);
    post.is_whole_with_the_other_beside_it(FIRST, SECOND);
    post.turns_to(gallery(SECOND));
    post.is_whole_with_the_other_beside_it(SECOND, FIRST);
    let small = Posted::small(0);
    assert!(!post.draws("fallback", small) && !post.draws("loading", small));
}

#[gpui_kit::test]
fn two_large_pictures_open_where_the_one_in_front_lands_first(cx: &mut TestAppContext) {
    each_opens_in_front_of_the_other(FIRST, SECOND, cx);
}

#[gpui_kit::test]
fn two_large_pictures_open_where_the_one_beside_lands_first(cx: &mut TestAppContext) {
    each_opens_in_front_of_the_other(SECOND, FIRST, cx);
}

#[gpui_kit::test]
fn a_picture_is_whole_again_once_the_one_beside_it_goes(cx: &mut TestAppContext) {
    let page = |pictures: &[Posted]| {
        let half = |posted: &Posted| posted.node(div().w(gpui_kit::relative(0.5)).h_full());
        let row = div().absolute().inset_0().flex().flex_row();
        let halves = pictures.iter().map(half);
        let row = container_with_style("row", { row }.style().clone(), halves);
        container_with_style("root", div().size_full().style().clone(), [room(), row])
    };
    let mut post = Post::open(page(&[FIRST, SECOND]), cx);
    post.lands(FIRST);
    post.lands(SECOND);
    for posted in [FIRST, SECOND] {
        let held = post.bytes_held_of(posted);
        let half = posted.whole_bytes() / 2;
        assert!((half * 9 / 10..=half).contains(&held), "both are in sight");
    }
    post.turns_to(page(&[SECOND]));
    assert_eq!(post.bytes_held_of(SECOND), SECOND.whole_bytes());
}

/// A program's pane over a tree of the window's own.
struct PaneOverAPage {
    pane: Entity<Pane>,
    page: Entity<ViewTree>,
    _watch: gpui_kit::Subscription,
}

impl Render for PaneOverAPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.pane.read(cx);
        let shown = pane.tree().filter(|_| !pane.placed().hidden);
        let shown = shown.map(|tree| {
            let whole = gpui_kit::StyleRefinement::default().size_full();
            let tree = gpui_kit::AnyView::from(tree).cached(whole);
            div().absolute().inset_0().child(tree)
        });
        let page = div().absolute().inset_0().child(self.page.clone());
        div().size_full().child(page).children(shown)
    }
}

#[gpui_kit::test]
fn a_pane_out_of_sight_leaves_the_picture_memory_to_those_in_sight(cx: &mut TestAppContext) {
    const PROGRAM: &str = "pane-of-a-drawing";
    let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300"><rect width="400" height="300" fill="red"/></svg>"#;
    let drawing = wire::ImageData::Encoded(drawing.to_vec());
    let drawing = Posted::small(0).drawn_from(drawing, div().w(px(425.)).h(px(275.)));
    let of_its_own = |posted: Posted| {
        let whole = div().absolute().top_0().left_0().size_full();
        posted.drawn_from(wire::ImageData::Encoded(posted.png()), whole)
    };
    let page = [FIRST, SECOND].map(of_its_own);
    let page = container_with_style("page", div().size_full().style().clone(), page);
    cx.update(gpui_kit::init);
    crate::backend::hold_pictures_in(PICTURE_MEMORY);
    let network = Network::new();
    seat_drawn_once_for_test(&network, PROGRAM, 0, drawing);
    let window = cx.open_window(size(px(WINDOW.0), px(WINDOW.1)), |window, cx| {
        let pane = cx.new(|cx| Pane::on(network, PROGRAM, 2127, cx));
        pane.update(cx, |pane, cx| {
            pane.place(window.window_handle(), Some(WINDOW), true, cx)
        });
        PaneOverAPage {
            _watch: cx.observe(&pane, |_, _, cx| cx.notify()),
            page: cx.new(|_| ViewTree::new(page)),
            pane,
        }
    });
    let pane = window.read_with(cx, |root, _| root.pane.clone()).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    for is_hidden in [false, true, false] {
        native.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                let placed = Placed {
                    hidden: is_hidden,
                    ..pane.placed()
                };
                pane.set_placed(placed, cx);
            })
        });
        for _ in 0..6 {
            native.run_until_parked();
            native.update(crate::render::draw_frame);
        }
        for posted in [FIRST, SECOND] {
            let held = bytes_held_of(posted, &mut native);
            let is_whole = held == posted.whole_bytes();
            assert!(held > 0, "{posted:?} is drawn");
            assert_eq!(is_whole, is_hidden, "{posted:?} in {held} bytes");
        }
    }
}

const EACH_FITS_ALONE: [Posted; 2] = [
    Posted {
        blob: 0xf3,
        sides: (691, 800),
    },
    Posted {
        blob: 0xf4,
        sides: (691, 775),
    },
];
const ROW_HEIGHT: f32 = WINDOW.1 - 4.;
const ROW_WIDTH: f32 = WINDOW.0 - 25.;
const ROWS_APART: f32 = 25.;

fn with_its_bytes(posted: Posted) -> wire::Node {
    let style = div().w_full().h(px(ROW_HEIGHT));
    posted.drawn_from(wire::ImageData::Encoded(posted.png()), style)
}

fn a_frame() -> wire::Node {
    wire::Node::Embed {
        id: named_id("frame"),
        link: "test:frame-of-a-picture".into(),
        style: crate::render::test_style({ div().w_full() }.style().clone()),
        shares_layer: false,
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: true,
        body: false,
        retired_lend: false,
        fits: false,
    }
}

fn two_rows(second: wire::Node) -> wire::Node {
    let row = |at: usize, held: wire::Node| {
        let style = div().w(px(ROW_WIDTH)).h(px(ROW_HEIGHT));
        let style = { style.mb(px(ROWS_APART)).flex_none() }.style().clone();
        container_with_style(&format!("row-{at}"), style, [held])
    };
    let mut scroller = div().size_full().flex().flex_col();
    scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = [row(0, with_its_bytes(EACH_FITS_ALONE[0])), row(1, second)];
    container_with_style("rows", scroller.style().clone(), rows)
}

fn drawings_of_the_row_a_scroll_brings_in_sight(is_framed: bool, cx: &mut TestAppContext) -> u64 {
    const PROGRAM: &str = "frame-of-a-picture";
    let [first, second] = EACH_FITS_ALONE;
    cx.update(gpui_kit::init);
    crate::backend::hold_pictures_in(PICTURE_MEMORY);
    let page = two_rows(match is_framed {
        true => a_frame(),
        false => with_its_bytes(second),
    });
    let window = cx.open_window(size(px(WINDOW.0), px(WINDOW.1)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(page)))
    });
    let tree = window.read_with(cx, |seat, _| seat.0.clone()).unwrap();
    if is_framed {
        let network = Network::new();
        seat_drawn_once_for_test(&network, PROGRAM, 0, with_its_bytes(second));
        let frame = cx.new(|cx| Pane::on(network, PROGRAM, 2127, cx));
        let body = Some((ROW_WIDTH, ROW_HEIGHT));
        frame.update(cx, |frame, cx| frame.place(window.into(), body, true, cx));
        let path = ["rows", "row-1", "frame"].map(named_id).to_vec();
        let framed = HashMap::from([(path, Framed::Seated(frame))]);
        tree.update(cx, |tree, cx| tree.set_frames(framed, cx));
    }
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let settles = |native: &mut gpui_kit::VisualTestContext| {
        for _ in 0..8 {
            native.run_until_parked();
            native.update(crate::render::draw_frame);
        }
    };
    let is_whole_beside = |seen: Posted, unseen: Posted, native: &mut _| {
        let half = unseen.whole_bytes() / 2;
        assert_eq!(bytes_held_of(seen, native), seen.whole_bytes());
        assert!((half * 9 / 10..=half).contains(&bytes_held_of(unseen, native)));
    };
    settles(&mut native);
    is_whole_beside(first, second, &mut native);

    let drawings = |cx: &App| {
        let row = [named_id("rows"), named_id("row-1")];
        let mut drawings = tree.read(cx).boundary_renders(cx).into_iter();
        drawings.find(|(path, _)| path[..] == row).expect("a row").1
    };
    let drawn_by_the_scroll = native.update(|window, cx| {
        let before = drawings(cx);
        let wheel = gpui_kit::ScrollEvent {
            position: point(px(WINDOW.0 - 12.), px(125.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-ROW_HEIGHT - ROWS_APART))),
            ..Default::default()
        };
        window.dispatch_event(wheel.to_platform_input(), cx);
        crate::render::draw_frame(window, cx);
        drawings(cx) - before
    });
    settles(&mut native);
    is_whole_beside(second, first, &mut native);
    drawn_by_the_scroll
}

#[gpui_kit::test]
fn a_picture_a_scroll_brings_in_sight_with_no_drawing_is_whole(cx: &mut TestAppContext) {
    let drawings = drawings_of_the_row_a_scroll_brings_in_sight(false, cx);
    assert_eq!(drawings, 0, "the scroll took it along");
}

#[gpui_kit::test]
fn a_picture_a_scroll_brings_in_sight_in_a_frame_is_whole(cx: &mut TestAppContext) {
    drawings_of_the_row_a_scroll_brings_in_sight(true, cx);
}

/// Pictures drawn over one another in one box.
struct OverOneAnother {
    pictures: Vec<Arc<RenderImage>>,
    fit: ObjectFit,
}

impl Render for OverOneAnother {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drawn = |picture: &Arc<RenderImage>| {
            let picture = img(picture.clone()).object_fit(self.fit);
            picture.absolute().top_0().left_0().w(px(200.)).h(px(90.))
        };
        div().size_full().children(self.pictures.iter().map(drawn))
    }
}

#[gpui_kit::test]
fn a_picture_held_in_fewer_pixels_is_painted_where_the_whole_one_is(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for fit in [
        ObjectFit::None,
        ObjectFit::ScaleDown,
        ObjectFit::Contain,
        ObjectFit::Cover,
        ObjectFit::Fill,
    ] {
        let whole = || {
            let pixels = image::RgbaImage::from_pixel(120, 40, image::Rgba([9, 9, 9, 255]));
            RenderImage::new(vec![image::Frame::new(pixels)])
        };
        let pictures = [0, 3].map(|halvings| Arc::new(halved(whole(), halvings)));
        let window = cx.open_window(size(px(300.), px(200.)), |_, _| OverOneAnother {
            pictures: pictures.into(),
            fit,
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        let painted = native.update(|window, _| window.painted_images());
        let [whole, fewer] = &painted[..] else {
            panic!("two pictures painted, not {}", painted.len());
        };
        assert_eq!(whole.bounds, fewer.bounds);
        assert_ne!(whole.tile.bounds.size, fewer.tile.bounds.size);
    }
}
