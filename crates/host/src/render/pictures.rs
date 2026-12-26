//! Image, Svg and Canvas nodes. A picture's bytes cross the wire once; later frames name it by the
//! view's content hash, drawn from the seat's [`PictureBytes`], and its raster from the app's
//! [`Rasters`], decoded off the UI thread.
use super::picture_resources::{RasterFit, decode_fitted, decode_image, halved, raster_fit};
use super::*;
use crate::render::native_id;
use crate::runtime::pictures::{Origin, PictureReader, Read};

pub use crate::runtime::pictures::PictureBytes;

mod rasters;
pub(crate) use rasters::Rasters;
use rasters::Shown;
pub(super) use rasters::{pin, unpin};

/// The bytes a raster decodes from.
enum Decode {
    /// Held by the seat, or brought by the node.
    Held(Arc<wire::ImageData>),
    /// Read from the network by the picture's blobs.
    Read(Read),
}

async fn decoded(decode: Decode, fit: RasterFit) -> Result<RenderImage, String> {
    let unfit =
        || "the picture does not decode, or not within the memory a decode may take".to_owned();
    let bytes = match decode {
        Decode::Held(data) => return decode_image(&data, Some(fit)).ok_or_else(unfit),
        Decode::Read(read) => (read.await).map_err(|why| why.of(Tongue::English).to_string())?,
    };
    decode_fitted(&bytes, fit).ok_or_else(unfit)
}

fn blob_key(rasters: &Rasters, network: u64, ids: &[String], fit: RasterFit) -> u64 {
    rasters.key(("blobs", network, ids, fit.drawn_box()))
}

fn start_decode(key: u64, decode: Decode, fit: RasterFit, cx: &mut App) {
    let background = cx.background_executor().clone();
    let landing = cx.spawn(async move |cx| {
        let landed = match background.spawn(decoded(decode, fit)).await {
            Ok(whole) => {
                let halvings = cx.update(|cx| rasters::halvings_of(key, whole.bytes(), cx));
                Ok(background
                    .spawn(async move { halved(whole, halvings) })
                    .await)
            }
            Err(reason) => Err(reason),
        };
        cx.update(|cx| rasters::land(key, landed, cx));
    });
    cx.default_global::<Rasters>().decoding(key, landing);
}

fn with_raster(
    mut element: Div,
    image: Arc<RenderImage>,
    style: &wire::ImageStyle,
    arrives: Option<super::moving::Shown>,
) -> Div {
    let picture = img(image)
        .size_full()
        .grayscale(style.grayscale)
        .object_fit(primitive_object_fit(style.object_fit));
    let given = element.style().size.clone();
    let box_is_the_views = side_given(given.width) && side_given(given.height);
    let mut picture = match box_is_the_views {
        true => picture.absolute().top_0().left_0(),
        false => picture,
    };
    picture.style().corner_radii = element.style().corner_radii.clone();
    let picture = picture.id(host_id("raster"));
    match arrives {
        Some(shown) => element.child(super::moving::fades_in(picture, shown)),
        None => element.child(picture),
    }
}

fn side_given(side: Option<gpui_kit::Length>) -> bool {
    matches!(side, Some(gpui_kit::Length::Definite(_)))
}

mod svg_canvas;
use svg_canvas::SvgCanvas;

impl ViewTree {
    /// The first glyph drawn in the node, which it is known by.
    pub(super) fn glyph_of(&self, node: &wire::Node) -> Option<GlyphSource> {
        let its_own = match node {
            wire::Node::Svg { source, .. } => match source {
                wire::SvgSource::Data { hash, bytes } => {
                    let held = || Some(self.supplies.pictures.vector.get(hash)?.bytes.clone());
                    let brought = bytes.as_ref().map(|bytes| Arc::from(bytes.as_slice()));
                    brought.or_else(held).map(GlyphSource::Data)
                }
                wire::SvgSource::Asset(path) if wire::safe_asset_path(path) => {
                    Some(GlyphSource::Asset(path.clone().into()))
                }
                _ => None,
            },
            _ => None,
        };
        let children = || node.children().iter();
        its_own.or_else(|| children().find_map(|child| self.glyph_of(child)))
    }

    pub(super) fn vector(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Svg {
            source,
            transformation,
            style,
            ..
        } = node
        else {
            unreachable!()
        };
        let t = Tongue::of(cx);
        // the bytes the node brings, else the seat's under its hash
        let data: Option<(Arc<[u8]>, crate::runtime::pictures::Checked)> = match source {
            wire::SvgSource::Data {
                bytes: Some(bytes), ..
            } => {
                let bytes: Arc<[u8]> = Arc::from(bytes.as_slice());
                let checked = super::svg_check::parse(&bytes).map(drop);
                Some((bytes, checked))
            }
            wire::SvgSource::Data { hash, bytes: None } => {
                self.supplies.pictures.vector.get(hash).map(|held| {
                    let checked = held
                        .checked
                        .get_or_init(|| super::svg_check::parse(&held.bytes).map(drop));
                    (held.bytes.clone(), *checked)
                })
            }
            _ => None,
        };
        let mut element = div();
        *element.style() = Arc::unwrap_or_clone(self.style(*style));
        element = match source {
            wire::SvgSource::Data { .. } => match data {
                Some((_, Err(refused))) => element.child(refused.said(t)),
                Some((bytes, Ok(()))) => {
                    element.child(svg_glyph(GlyphSource::Data(bytes), *transformation))
                }
                None => element.child(t.says("SVG data unavailable", "SVG를 불러올 수 없습니다")),
            },
            wire::SvgSource::Asset(path) if wire::safe_asset_path(path) => element.child(
                svg_glyph(GlyphSource::Asset(path.clone().into()), *transformation),
            ),
            wire::SvgSource::Asset(_) => element.child(t.says(
                "SVG asset identifier refused",
                "SVG 자산 이름이 올바르지 않습니다",
            )),
            wire::SvgSource::External(_) => element.child(t.says(
                "External SVG path refused",
                "바깥 SVG 경로는 표시하지 않습니다",
            )),
            wire::SvgSource::None => {
                element.child(t.says("SVG source unavailable", "SVG가 지정되지 않았습니다"))
            }
        };
        self.primitive_interactivity(element, node, window, cx)
    }

    pub(super) fn drawing(&mut self, node: &wire::Node, _cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Canvas { commands, style } = node else {
            unreachable!()
        };
        let mut root = div().relative().overflow_hidden();
        *root.style() = Arc::unwrap_or_clone(self.style(*style));
        let commands = super::zoom::canvas_in_window_pixels(commands, self.text_scale);
        if native_canvas_commands(&commands) {
            return root
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_canvas_commands(&commands, bounds.origin, window);
                        },
                    )
                    .moving_along()
                    .size_full(),
                )
                .into_any_element();
        }
        root.child(SvgCanvas { commands }).into_any_element()
    }

    /// The loading or the fallback child of an Image. `children` holds them
    /// in that order, each present only when its flag says so (the view SDK
    /// pushes loading first, then fallback), so which index is which depends
    /// on both flags.
    fn image_state(
        loading: bool,
        fallback: bool,
        children: &[wire::Node],
        want_fallback: bool,
    ) -> Option<&wire::Node> {
        match (want_fallback, loading, fallback) {
            (false, true, _) => children.first(),
            (true, true, true) => children.get(1),
            (true, false, true) => children.first(),
            _ => None,
        }
    }

    pub(crate) fn lets_go_of_its_pictures(&mut self, cx: &mut Context<Self>) {
        unpin(cx.entity_id(), cx);
    }

    pub fn release(&mut self, cx: &mut Context<Self>) {
        self.lets_go_of_its_pictures(cx);
        self.release_media(cx);
    }

    pub(super) fn picture(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Image {
            hash,
            data,
            image_style,
            loading,
            fallback,
            state_children,
            style,
            ..
        } = node
        else {
            unreachable!()
        };
        let t = Tongue::of(cx);
        let held = self.supplies.pictures.raster.get(hash).cloned();
        let data = data.as_ref().or(held.as_deref());
        let mut element = div();
        *element.style() = Arc::unwrap_or_clone(self.style(*style));
        let state = match data {
            Some(wire::ImageData::Refusal(reason)) => {
                let state = Self::image_state(*loading, *fallback, state_children, true);
                if state.is_none() {
                    element = element.child(reason.clone());
                }
                state
            }
            Some(wire::ImageData::Resource(_)) => {
                element = element.child(t.says(
                    "Host image resource unavailable",
                    "이미지를 불러올 수 없습니다",
                ));
                None
            }
            _ => {
                let fit = raster_fit(element.style(), image_style.object_fit, window);
                let (key, shown) = self.raster(*hash, data, fit, cx);
                self.owned().pictures.entry(key).or_default();
                element = element.child(self.tells_where_it_is(key));
                match shown {
                    Shown::Drawn(image) | Shown::AtAnotherShare(image) => {
                        let arrives = self
                            .owned()
                            .played
                            .picture_arrives(&self.authored_path, *hash);
                        element = with_raster(element, image, image_style, arrives);
                        None
                    }
                    Shown::Pending | Shown::Undecoded => {
                        if *loading {
                            self.owned()
                                .played
                                .picture_waits(&self.authored_path, *hash);
                        }
                        Self::image_state(*loading, *fallback, state_children, false)
                    }
                    Shown::Failed => Self::image_state(*loading, *fallback, state_children, true),
                }
            }
        };
        if let Some(child) = state {
            element = element.child(self.node(child, window, cx));
        }
        self.primitive_interactivity(element, node, window, cx)
    }

    /// Has the pictures in `node` read and decoded for the drawing that comes to it.
    pub(super) fn reads_pictures(
        &mut self,
        node: &wire::Node,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let wire::Node::Image {
            hash,
            data,
            image_style,
            style,
            ..
        } = node
        {
            let held = self.supplies.pictures.raster.get(hash).cloned();
            let data = data.as_ref().or(held.as_deref());
            let is_readable = !matches!(
                data,
                Some(wire::ImageData::Refusal(_) | wire::ImageData::Resource(_))
            );
            if is_readable {
                let fit = raster_fit(&self.style(*style), image_style.object_fit, window);
                self.raster(*hash, data, fit, cx);
            }
        }
        for child in node.children() {
            self.reads_pictures(child, window, cx);
        }
    }

    fn raster(
        &mut self,
        hash: u64,
        data: Option<&wire::ImageData>,
        fit: RasterFit,
        cx: &mut Context<Self>,
    ) -> (u64, Shown) {
        let origin =
            (self.supplies.reader.as_ref()).map_or_else(Origin::default, PictureReader::origin);
        let rasters = cx.default_global::<Rasters>();
        let key = match data {
            Some(wire::ImageData::Blobs(ids)) => blob_key(rasters, origin.network, ids, fit),
            _ => rasters.key(("held", origin, hash, fit.drawn_box())),
        };
        let shown = rasters.show(key);
        let until_it_lands = match shown {
            Shown::Undecoded => Shown::Pending,
            Shown::AtAnotherShare(image) => Shown::Drawn(image),
            Shown::Drawn(_) | Shown::Pending | Shown::Failed => return (key, shown),
        };
        let decode = match data {
            None => return (key, until_it_lands),
            Some(wire::ImageData::Blobs(ids)) => {
                let named: Option<Vec<abi::BlobId>> = (ids.iter())
                    .map(String::as_str)
                    .map(crate::runtime::pictures::blob_id)
                    .collect();
                let read = (self.supplies.reader.as_ref())
                    .zip(named)
                    .map(|(reader, named)| reader.read(named));
                let Some(read) = read else {
                    let Shown::Pending = until_it_lands else {
                        return (key, until_it_lands);
                    };
                    cx.default_global::<Rasters>().failed(key);
                    return (key, Shown::Failed);
                };
                Decode::Read(read)
            }
            Some(data) => Decode::Held(
                (self.supplies.pictures.raster.get(&hash).cloned())
                    .unwrap_or_else(|| Arc::new(data.clone())),
            ),
        };
        start_decode(key, decode, fit, cx);
        (key, until_it_lands)
    }

    fn tells_where_it_is(&self, key: u64) -> impl IntoElement + use<> {
        let owner = self.standing();
        canvas(
            move |bounds, window, _| owner.draws_picture(key, window.drawn_bounds(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .moving_along()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rasters_for_test(cx: &App) -> Vec<Arc<RenderImage>> {
        cx.try_global::<Rasters>()
            .map(Rasters::drawn_rasters)
            .unwrap_or_default()
    }

    /// An Image's or Svg's box as the view styled and wired it; its role
    /// and name come through `accessible` (`view_aria`), so a labelled
    /// picture with no role is an Image.
    fn primitive_interactivity(
        &mut self,
        element: Div,
        node: &wire::Node,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (wire::Node::Image {
            id, interactivity, ..
        }
        | wire::Node::Svg {
            id, interactivity, ..
        }) = node
        else {
            unreachable!()
        };
        let interactivity = interactivity
            .as_deref()
            .unwrap_or(wire::Interactivity::none());
        let native_id = id.as_ref().map(native_id).unwrap_or_else(|| {
            let index = self.render_index;
            self.render_index += 1;
            host_id(format!("primitive-{index}"))
        });
        let element = element.id(native_id);
        self.view_aria(element, node, interactivity, window, cx)
            .into_any_element()
    }
}

/// gpui's fit for a picture's: an image's, a camera's (`render/av.rs`).
pub(super) fn primitive_object_fit(fit: wire::ImageObjectFit) -> ObjectFit {
    match fit {
        wire::ImageObjectFit::Fill => ObjectFit::Fill,
        wire::ImageObjectFit::Contain => ObjectFit::Contain,
        wire::ImageObjectFit::Cover => ObjectFit::Cover,
        wire::ImageObjectFit::ScaleDown => ObjectFit::ScaleDown,
        wire::ImageObjectFit::None => ObjectFit::None,
    }
}
