use super::*;

const PRESENTATION_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><path d="M0 0h1v1H0z"/></svg>"#;

struct Host {
    tree: Entity<ViewTree>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.tree.clone())
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];

fn pictures(with_bytes: bool) -> wire::Node {
    let mut image_style = div().size(px(30.));
    let mut svg_style = div().size(px(30.)).text_color(rgb(0x00ff00));
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("pictures".into())),
        style: crate::render::test_style(
            div()
                .flex()
                .flex_row()
                .size_full()
                .bg(rgb(0xffffff))
                .style()
                .clone(),
        ),
        interactivity: Default::default(),
        children: vec![
            wire::Node::Image {
                id: Some(wire::ElementIdWire::Name("raster".into())),
                hash: 11,
                data: with_bytes.then(|| wire::ImageData::Rgba {
                    width: 1,
                    height: 1,
                    pixels: RED.to_vec(),
                }),
                label: None,
                image_style: wire::ImageStyle {
                    grayscale: false,
                    object_fit: wire::ImageObjectFit::Fill,
                },
                loading: false,
                fallback: false,
                state_children: Vec::new(),
                style: crate::render::test_style(image_style.style().clone()),
                interactivity: Default::default(),
                plays: None,
            },
            wire::Node::Svg {
                id: Some(wire::ElementIdWire::Name("vector".into())),
                source: wire::SvgSource::Data {
                    hash: 22,
                    bytes: with_bytes.then(|| PRESENTATION_SVG.to_vec()),
                },
                transformation: wire::SvgTransformation {
                    scale: [1.0, 1.0],
                    translate: [0.0, 0.0],
                    rotate: 0.0,
                },
                label: None,
                style: crate::render::test_style(svg_style.style().clone()),
                interactivity: Default::default(),
            },
        ],
    })
}

fn pixel(seed: u64) -> wire::ImageData {
    let [a, b, c, ..] = seed.to_le_bytes();
    wire::ImageData::Rgba {
        width: 1,
        height: 1,
        pixels: vec![a, b, c, 255],
    }
}

fn held() -> Arc<PictureBytes> {
    let mut held = PictureBytes::default();
    held.raster.insert(
        11,
        Arc::new(wire::ImageData::Rgba {
            width: 1,
            height: 1,
            pixels: RED.to_vec(),
        }),
    );
    held.vector.insert(
        22,
        crate::runtime::pictures::Vector::new(Arc::from(PRESENTATION_SVG)),
    );
    Arc::new(held)
}

fn drawn(
    tree: ViewTree,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<Host>, gpui_kit::VisualTestContext) {
    let window = cx.open_window(size(px(80.), px(40.)), |_, cx| Host {
        tree: cx.new(|_| tree),
    });
    let host = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    (host, native)
}

fn svg_admitted(native: &mut gpui_kit::VisualTestContext) -> u64 {
    native
        .update(|window, cx| svg_limits::svg_admitted_bytes(window.window_handle().window_id(), cx))
}

fn decodes(native: &mut gpui_kit::VisualTestContext) -> u64 {
    native.update(|_, cx| cx.global::<Rasters>().decodes())
}

fn rasters(native: &mut gpui_kit::VisualTestContext) -> Vec<Arc<RenderImage>> {
    native.update(|_, cx| ViewTree::rasters_for_test(cx))
}

#[gpui_kit::test]
fn a_hash_only_picture_draws_from_the_seats_bytes(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, mut native) = drawn(ViewTree::new(pictures(false)), cx);
    assert_eq!(svg_admitted(&mut native), 0, "no bytes, no SVG paint");
    assert!(rasters(&mut native).is_empty(), "no bytes, no raster");

    let mut tree = ViewTree::new(pictures(false));
    tree.set_pictures(held());
    let (_, mut native) = drawn(tree, cx);
    assert!(
        svg_admitted(&mut native) > 0,
        "the SVG drew the seat's bytes"
    );
    assert_eq!(
        rasters(&mut native).len(),
        1,
        "the raster decoded the seat's bytes"
    );
}

#[gpui_kit::test]
fn picture_caches_survive_view_tree_recreation(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (host, mut native) = drawn(ViewTree::new(pictures(true)), cx);
    let admitted_before = svg_admitted(&mut native);
    assert!(admitted_before > 0, "the first SVG paint was admitted");
    assert_eq!(decodes(&mut native), 1, "the raster decoded once");

    let original = host.read_with(&native, |host, _| host.tree.clone());
    native.update(|_, cx| {
        let saved = original.update(cx, |tree, _| tree.take_presentation());
        host.update(cx, |host, cx| {
            host.tree = cx.new(|_| {
                let mut tree = ViewTree::new(pictures(false)).with_presentation(saved);
                tree.set_pictures(held());
                tree
            });
            cx.notify();
        });
    });
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    assert_eq!(
        svg_admitted(&mut native),
        admitted_before,
        "ViewTree recreation reused the native SVG admission key"
    );
    assert_eq!(
        decodes(&mut native),
        1,
        "the new tree drew the raster the old one decoded"
    );
}

fn image_with_states(hash: u64) -> wire::Node {
    let state = |name: &str| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(name.into())),
            style: crate::render::test_style(div().size(px(10.)).style().clone()),
            interactivity: Default::default(),
            children: Vec::new(),
        })
    };
    wire::Node::Image {
        id: Some(wire::ElementIdWire::Name("picture".into())),
        hash,
        data: Some(pixel(hash)),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: true,
        fallback: true,
        state_children: vec![state("loading"), state("fallback")],
        style: crate::render::test_style(div().size(px(30.)).style().clone()),
        interactivity: Default::default(),
        plays: None,
    }
}

fn drew(native: &mut gpui_kit::VisualTestContext, name: &'static str) -> bool {
    native.update(|window, _| window.try_find(crate::render::view_id(name)).is_some())
}

/// The pictures that came where a state stood have faded in over it.
fn arrives_whole(native: &mut gpui_kit::VisualTestContext) {
    let fade = crate::motion::FADE.duration * 2;
    native.executor().advance_clock(fade);
    native.update(crate::render::refresh_and_draw);
}

fn blob_named() -> String {
    format!("sha256:{}", "5a".repeat(32))
}

fn blob_picture(hash: u64) -> wire::Node {
    let mut node = image_with_states(hash);
    if let wire::Node::Image { data, .. } = &mut node {
        *data = Some(wire::ImageData::Blobs(vec![blob_named()]));
    }
    node
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba(RED))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("a PNG");
    bytes
}

type Asked = Arc<std::sync::Mutex<Vec<Vec<abi::BlobId>>>>;

fn reading(
    answer: Result<Vec<u8>, ducktape_locale::Phrase>,
) -> (crate::runtime::pictures::PictureReader, Asked) {
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = asked.clone();
    let reader = crate::runtime::pictures::PictureReader::of(move |ids| {
        heard.lock().unwrap().push(ids);
        Box::pin(futures::future::ready(answer.clone()))
    });
    (reader, asked)
}

fn a_held_and_a_read_picture() -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("chat".into())),
        style: crate::render::test_style(div().flex().flex_row().size_full().style().clone()),
        interactivity: Default::default(),
        children: vec![image_with_states(3), blob_picture(4)],
    })
}

#[gpui_kit::test]
fn a_reopened_view_draws_its_pictures_from_the_cache_without_reading_or_decoding_them(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, asked) = reading(Ok(png(40, 20)));
    let (host, mut opened) = drawn(
        ViewTree::new(a_held_and_a_read_picture()).with_reader(reader),
        cx,
    );
    assert_eq!(decodes(&mut opened), 2, "each picture decoded once");
    assert_eq!(asked.lock().unwrap().len(), 1, "the blob read once");
    let closed = host.read_with(&opened, |host, _| host.tree.clone());
    opened.update(|_, cx| closed.update(cx, |tree, cx| tree.release(cx)));

    let (reader, asked_again) = reading(Ok(png(40, 20)));
    let (_, mut reopened) = drawn(
        ViewTree::new(a_held_and_a_read_picture()).with_reader(reader),
        cx,
    );
    assert_eq!(decodes(&mut reopened), 2, "no picture decoded again");
    assert!(asked_again.lock().unwrap().is_empty(), "no blob read again");
    assert!(!drew(&mut reopened, "loading") && !drew(&mut reopened, "fallback"));
    assert_eq!(rasters(&mut reopened).len(), 2);
}

fn unseals(key: u8) -> wire::methods::Unseal {
    let named = crate::runtime::pictures::blob_id(&blob_named());
    let Some(abi::BlobId::Sha256(blob)) = named else {
        panic!("a picture's blob is named by sha256");
    };
    wire::methods::Unseal {
        key: [key; 32],
        blobs: vec![blob],
    }
}

#[gpui_kit::test]
fn a_picture_a_wrong_key_did_not_open_is_drawn_once_the_right_one_is_named_and_stays(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let is_right = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let has_the_right_key = is_right.clone();
    let reader = crate::runtime::pictures::PictureReader::of(move |_| {
        let answer = match has_the_right_key.load(std::sync::atomic::Ordering::Relaxed) {
            true => Ok(png(40, 20)),
            false => Err(ducktape_locale::Phrase::as_is("sealed")),
        };
        Box::pin(futures::future::ready(answer))
    });
    let reader = reader.opening(unseals(8));
    let (_, mut forged) = drawn(
        ViewTree::new(blob_picture(4)).with_reader(reader.clone()),
        cx,
    );
    forged.update(crate::render::refresh_and_draw);
    assert!(drew(&mut forged, "fallback"));
    assert_eq!(decodes(&mut forged), 1, "not read again under the same key");

    is_right.store(true, std::sync::atomic::Ordering::Relaxed);
    let reader = reader.opening(unseals(7));
    let (_, mut real) = drawn(
        ViewTree::new(blob_picture(4)).with_reader(reader.clone()),
        cx,
    );
    assert_eq!(decodes(&mut real), 2, "read again under the new one");
    assert!(!drew(&mut real, "fallback"));
    assert_eq!(rasters(&mut real).len(), 1);

    let _ = reader.opening(unseals(9));
    arrives_whole(&mut real);
    assert!(!drew(&mut real, "loading") && !drew(&mut real, "fallback"));
    assert_eq!(
        decodes(&mut real),
        2,
        "a wrong key named later takes nothing"
    );
}

#[gpui_kit::test]
fn a_picture_opened_for_one_program_is_not_drawn_in_anothers_view_that_names_its_blobs(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, _) = reading(Ok(png(40, 20)));
    let reader = reader.opening(unseals(7));
    let (_, mut opened) = drawn(ViewTree::new(blob_picture(4)).with_reader(reader), cx);
    assert_eq!(decodes(&mut opened), 1);

    let (reader, asked) = reading(Err(ducktape_locale::Phrase::as_is("sealed")));
    let (_, mut other) = drawn(ViewTree::new(blob_picture(4)).with_reader(reader), cx);
    assert_eq!(
        asked.lock().unwrap().len(),
        1,
        "read by the other view itself"
    );
    assert!(drew(&mut other, "fallback"));
}

#[gpui_kit::test]
fn a_released_tree_leaves_its_rasters_and_their_atlas_tiles_for_the_next_view(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (host, mut native) = drawn(ViewTree::new(pictures(true)), cx);
    let held = rasters(&mut native);
    let [image] = held.as_slice() else {
        panic!("one raster held, held {}", held.len());
    };
    let tiles = |window: &mut Window, _: &mut App| window.image_atlas_entries(image);
    assert_eq!(native.update(tiles), 1);

    let released = host.read_with(&native, |host, _| host.tree.clone());
    native.update(|_, cx| released.update(cx, |tree, cx| tree.release(cx)));
    assert_eq!(
        native.update(tiles),
        1,
        "the tile stays while the cache holds its raster"
    );
    assert_eq!(rasters(&mut native).len(), 1);
}

#[gpui_kit::test]
fn a_picture_named_by_its_blobs_is_read_once_and_drawn_no_larger_than_the_window(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, asked) = reading(Ok(png(400, 200)));
    let tree = ViewTree::new(blob_picture(5)).with_reader(reader);
    let (_, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    let id = crate::runtime::pictures::blob_id(&blob_named()).expect("a blob id");
    assert_eq!(*asked.lock().unwrap(), [vec![id]], "one read, of its blob");
    let held = rasters(&mut native);
    let [image] = held.as_slice() else {
        panic!("one raster held for the read picture, held {}", held.len());
    };
    let (most_w, most_h) = native.update(|window, _| {
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        (
            (f32::from(viewport.width) * scale) as i32,
            (f32::from(viewport.height) * scale) as i32,
        )
    });
    let drawn_at = image.size();
    assert!(
        (1..=most_w).contains(&drawn_at.width.0) && (1..=most_h).contains(&drawn_at.height.0),
        "a 400x200 picture held at {drawn_at:?} in a {most_w}x{most_h} window"
    );
    arrives_whole(&mut native);
    assert!(!drew(&mut native, "loading") && !drew(&mut native, "fallback"));
}

fn blob_picture_sized(hash: u64, width: Pixels, height: Pixels) -> wire::Node {
    let mut node = blob_picture(hash);
    if let wire::Node::Image { style, .. } = &mut node {
        *style = crate::render::test_style(div().w(width).h(height).style().clone());
    }
    node
}

fn boxed(id: Option<&str>, mut style: gpui_kit::Div, child: wire::Node) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: id.map(named_id),
        style: crate::render::test_style(style.style().clone()),
        interactivity: Default::default(),
        children: vec![child],
    })
}

fn blob_picture_that_fills(hash: u64) -> wire::Node {
    let mut node = blob_picture(hash);
    if let wire::Node::Image { style, .. } = &mut node {
        *style = crate::render::test_style(div().size_full().style().clone());
    }
    node
}

#[gpui_kit::test]
fn a_picture_whose_box_grows_is_drawn_all_along_and_read_no_more_once_whole(
    cx: &mut gpui_kit::TestAppContext,
) {
    use futures::FutureExt as _;
    const OWN_SIDE: u32 = 100;
    cx.update(gpui_kit::init);
    let (lets_land, waits) = futures::channel::oneshot::channel::<()>();
    let (waits, asked) = (waits.shared(), Asked::default());
    let heard = asked.clone();
    let reader = crate::runtime::pictures::PictureReader::of(move |ids| {
        let mut heard = heard.lock().unwrap();
        heard.push(ids);
        let (is_first, waits) = (heard.len() == 1, waits.clone());
        Box::pin(async move {
            if !is_first {
                waits.await.expect("the view stands");
            }
            Ok(png(OWN_SIDE, OWN_SIDE))
        })
    });
    let zoomed = |side: f32| {
        boxed(
            Some("zoomed"),
            div().size(px(side)),
            blob_picture_that_fills(7),
        )
    };
    let (host, mut native) = drawn(ViewTree::new(zoomed(8.)).with_reader(reader), cx);
    let tree = host.read_with(&native, |host, _| host.tree.clone());
    let turns_to = |side: f32, native: &mut gpui_kit::VisualTestContext| {
        super::redraw::arrives_with_no_input(&tree, &zoomed(side), native);
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        native.update(crate::render::draw_frame);
        assert!(!drew(native, "loading"), "nothing drawn at {side}");
        asked.lock().unwrap().len()
    };
    arrives_whole(&mut native);
    assert!(!drew(&mut native, "loading"));
    assert_eq!(turns_to(16., &mut native), 2, "read for the larger box");
    lets_land.send(()).expect("it is waited for");
    native.run_until_parked();
    let reads = turns_to(OWN_SIDE as f32, &mut native);
    let widest = (rasters(&mut native).iter())
        .map(|image| image.size().width.0)
        .max();
    assert_eq!(widest, Some(OWN_SIDE as i32));
    for side in [2., 4., 8.] {
        assert_eq!(turns_to(OWN_SIDE as f32 * side, &mut native), reads);
    }
}

#[gpui_kit::test]
fn a_picture_that_fills_a_box_is_decoded_for_that_box(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (reader, asked) = reading(Ok(png(256, 256)));
    let fills = || blob_picture_that_fills(7);
    let face = boxed(None, div().size(px(20.)), fills());
    let layer = div().absolute().top_0().left_0().size_full();
    let layer = boxed(Some("layer"), layer, fills());
    let layered = boxed(None, div().relative().size(px(20.)), layer);
    let faces = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("faces")),
        style: crate::render::test_style(div().flex().flex_row().size_full().style().clone()),
        interactivity: Default::default(),
        children: vec![face, layered],
    });
    let tree = ViewTree::new(faces).with_reader(reader);
    let (_, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    assert_eq!(asked.lock().unwrap().len(), 1, "one size, so one read");
    let held = rasters(&mut native);
    let [image] = held.as_slice() else {
        panic!("one raster for the two of a size, held {}", held.len());
    };
    let scale = native.update(|window, _| window.scale_factor());
    let side = ((20. * scale).ceil() as u32).next_power_of_two();
    assert_eq!(image.size(), size(side.into(), side.into()));
}

#[gpui_kit::test]
fn a_picture_named_by_its_blobs_is_decoded_at_each_size_it_is_drawn_at(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, asked) = reading(Ok(png(400, 200)));
    let thumbnail_and_whole = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("both".into())),
        style: crate::render::test_style(div().flex().flex_row().size_full().style().clone()),
        interactivity: Default::default(),
        children: vec![
            blob_picture_sized(7, px(20.), px(10.)),
            blob_picture_sized(7, px(70.), px(35.)),
        ],
    });
    let tree = ViewTree::new(thumbnail_and_whole).with_reader(reader);
    let (_, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    assert_eq!(asked.lock().unwrap().len(), 2, "one read for each size");
    let mut held_sizes: Vec<(i32, i32)> = (rasters(&mut native).iter())
        .map(|image| (image.size().width.0, image.size().height.0))
        .collect();
    held_sizes.sort();
    let scale = native.update(|window, _| window.scale_factor());
    let device_bucket = |logical: f32| ((logical * scale).ceil() as u32).next_power_of_two() as i32;
    assert_eq!(
        held_sizes,
        [
            (device_bucket(20.), device_bucket(10.)),
            (device_bucket(70.), device_bucket(35.)),
        ],
        "each raster is decoded within its own drawn box, not the window's"
    );
}

fn blob_picture_fitted(hash: u64, side: Pixels, fit: wire::ImageObjectFit) -> wire::Node {
    let mut node = blob_picture_sized(hash, side, side);
    if let wire::Node::Image { image_style, .. } = &mut node {
        image_style.object_fit = fit;
    }
    node
}

#[gpui_kit::test]
fn a_picture_named_by_its_blobs_is_decoded_to_cover_its_box_or_at_the_window_by_its_fit(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, asked) = reading(Ok(png(400, 200)));
    let three_fits = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("fits".into())),
        style: crate::render::test_style(div().flex().flex_row().size_full().style().clone()),
        interactivity: Default::default(),
        children: vec![
            blob_picture_fitted(8, px(20.), wire::ImageObjectFit::Contain),
            blob_picture_fitted(8, px(20.), wire::ImageObjectFit::Cover),
            blob_picture_fitted(8, px(20.), wire::ImageObjectFit::None),
        ],
    });
    let tree = ViewTree::new(three_fits).with_reader(reader);
    let (_, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    assert_eq!(asked.lock().unwrap().len(), 3, "one read for each fit");
    let mut held_sizes: Vec<(i32, i32)> = (rasters(&mut native).iter())
        .map(|image| (image.size().width.0, image.size().height.0))
        .collect();
    held_sizes.sort();
    let scale = native.update(|window, _| window.scale_factor());
    let device_bucket = |logical: f32| ((logical * scale).ceil() as u32).next_power_of_two() as i32;
    let side = device_bucket(20.);
    let device = |logical: f32| (logical * scale) as i32;
    let mut expected = vec![
        (side, side / 2),
        (side * 2, side),
        (device(80.), device(40.)),
    ];
    expected.sort();
    assert_eq!(
        held_sizes, expected,
        "a 2:1 picture in a square box: Contain fits inside it, Cover covers it, None fits the window exactly"
    );
}

#[gpui_kit::test]
fn a_picture_whose_blobs_do_not_read_draws_its_fallback_and_is_not_asked_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, asked) = reading(Err(noded_client::words::no_node()));
    let tree = ViewTree::new(blob_picture(6)).with_reader(reader);
    let (_, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    assert_eq!(asked.lock().unwrap().len(), 1, "one read");
    assert!(
        drew(&mut native, "fallback"),
        "the failed read drew the fallback"
    );
    assert!(!drew(&mut native, "loading"));
}

struct Pane {
    tree: Entity<ViewTree>,
    covered: bool,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tree = (!self.covered).then(|| self.tree.clone());
        div().size_full().children(tree)
    }
}

struct Fading {
    pane: Entity<Pane>,
    native: gpui_kit::VisualTestContext,
}

impl Fading {
    fn begun(cx: &mut gpui_kit::TestAppContext) -> Self {
        let (reader, _) = reading(Ok(png(40, 20)));
        Self::of(blob_picture(6), reader, cx)
    }

    fn of(
        picture: wire::Node,
        reader: crate::runtime::pictures::PictureReader,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(80.), px(40.)), |_, cx| Pane {
            tree: cx.new(|_| ViewTree::new(picture).with_reader(reader)),
            covered: false,
        });
        let pane = window.root(cx).unwrap();
        let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let mut fading = Self { pane, native };
        fading.settles();
        fading
    }

    fn settles(&mut self) {
        self.draws();
        self.native.run_until_parked();
        self.draws();
    }

    fn draws(&mut self) {
        self.native.update(crate::render::refresh_and_draw);
    }

    fn passes(&mut self, millis: u64) {
        let time = std::time::Duration::from_millis(millis);
        self.native.executor().advance_clock(time);
        self.draws();
    }

    fn covers(&mut self, covered: bool) {
        let pane = self.pane.clone();
        self.native.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                pane.covered = covered;
                cx.notify();
            })
        });
        self.draws();
    }

    fn arriving(&mut self) -> Vec<f32> {
        let pane = self.pane.clone();
        self.native.update(|_, cx| {
            (pane.read(cx).tree.read(cx).holds().iter())
                .flat_map(|owned| owned.borrow().played.arriving())
                .collect()
        })
    }
}

#[gpui_kit::test]
fn a_picture_fades_in_once_where_its_placeholder_was_drawn(cx: &mut gpui_kit::TestAppContext) {
    let mut fading = Fading::begun(cx);
    assert_eq!(fading.arriving(), [0.], "it takes the placeholder's place");
    fading.passes(100);
    let [partly] = fading.arriving()[..] else {
        panic!("one picture arriving");
    };
    assert!(0. < partly && partly < 1., "halfway at {partly}");
    fading.passes(300);
    fading.draws();
    assert!(fading.arriving().is_empty(), "the fade ended");
    fading.covers(true);
    fading.covers(false);
    assert!(fading.arriving().is_empty(), "back whole, with no fade");
}

#[gpui_kit::test]
fn what_stands_for_a_picture_goes_once_the_picture_is_whole(cx: &mut gpui_kit::TestAppContext) {
    use futures::FutureExt as _;
    let (lets_land, waits) = futures::channel::oneshot::channel::<()>();
    let waits = waits.shared();
    let reader = crate::runtime::pictures::PictureReader::of(move |_| {
        let waits = waits.clone();
        Box::pin(async move {
            waits.await.expect("the view stands");
            Ok(png(40, 20))
        })
    });
    let mut picture = blob_picture(6);
    if let wire::Node::Image {
        style,
        state_children,
        ..
    } = &mut picture
    {
        let mut centres = div().size(px(30.)).flex().items_center().justify_center();
        *style = crate::render::test_style(centres.style().clone());
        let mut stands = div().size(px(10.)).bg(rgb(super::redraw::GREEN));
        state_children[0] = container_with_style("loading", stands.style().clone(), []);
    }
    let mut fading = Fading::of(picture, reader, cx);
    let stands = |fading: &mut Fading| {
        fading.native.update(|window, _| {
            let stands = window.try_find(crate::render::view_id("loading"));
            stands.map(|stands| stands.bounds())
        })
    };
    let is_whole =
        |fading: &mut Fading| super::redraw::painted(super::redraw::GREEN, &mut fading.native) == 1;
    let waiting = stands(&mut fading);
    assert!(waiting.is_some() && is_whole(&mut fading));
    lets_land.send(()).expect("it is waited for");
    fading.settles();
    assert_eq!(fading.arriving(), [0.], "the picture is not seen yet");
    assert!(is_whole(&mut fading), "so what stood for it is, whole");
    assert_eq!(stands(&mut fading), waiting, "and where it stood");
    fading.passes(100);
    assert!(is_whole(&mut fading), "it is under the picture that comes");
    assert_eq!(stands(&mut fading), waiting);
    fading.passes(300);
    assert_eq!(stands(&mut fading), None, "the picture alone");
}

#[gpui_kit::test]
fn a_picture_whose_pane_is_covered_as_it_fades_goes_on_when_the_pane_is_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut fading = Fading::begun(cx);
    let one = |fading: &mut Fading| match fading.arriving()[..] {
        [shown] => shown,
        ref arriving => panic!("one picture arriving: {arriving:?}"),
    };
    fading.passes(60);
    let before = one(&mut fading);
    assert!(0. < before && before < 1., "on its way at {before}");
    fading.covers(true);
    fading.passes(30);
    assert_eq!(one(&mut fading), before, "covered as it fades");
    fading.covers(false);
    let shown = one(&mut fading);
    assert!(before < shown && shown < 1., "{before}, then {shown}");
    fading.passes(300);
    fading.draws();
    assert!(fading.arriving().is_empty());
}
