//! Image, Svg and Canvas nodes. A picture's bytes cross the wire once; later frames name it by the
//! view's content hash, drawn from the seat's [`PictureBytes`], and its raster from the app's
//! [`Rasters`], decoded off the UI thread.
use super::moving::{fades_in, stands_under};
use super::picture_resources::{RasterFit, decode_image, halved, own_sides, raster_fit};
use super::*;
use crate::locale::Tongue;
use crate::render::native_id;
use crate::runtime::pictures::{Origin, PictureReader, Read};

pub use crate::runtime::pictures::PictureBytes;

mod rasters;
pub(crate) use rasters::Rasters;
pub(super) use rasters::{RasterKey, asks, go_to, pin, unpin, was_asked_to_move};
use rasters::{Shown, Whole};

/// The bytes a raster decodes from.
enum Decode {
    /// Held by the seat, or brought by the node.
    Held(Arc<wire::ImageData>),
    /// Read from the network by the picture's blobs.
    Read(Read),
}

async fn decoded(decode: Decode, fit: RasterFit) -> Result<(RenderImage, Whole), String> {
    let data = match decode {
        Decode::Held(data) => data,
        Decode::Read(read) => {
            let bytes = (read.await).map_err(|why| why.english().to_string())?;
            Arc::new(wire::ImageData::Encoded(bytes))
        }
    };
    let image = decode_image(&data, Some(fit))
        .ok_or("the picture does not decode, or not within the memory a decode may take")?;
    let whole = Whole::of(&image, own_sides(&data), fit);
    Ok((image, whole))
}

fn start_decode(key: RasterKey, keys: usize, decode: Decode, fit: RasterFit, cx: &mut App) {
    let background = cx.background_executor().clone();
    let landing = cx.spawn(async move |cx| {
        let landed = match background.spawn(decoded(decode, fit)).await {
            Ok((image, whole)) => {
                let (halvings, there) = cx.update(|cx| {
                    let halvings = rasters::halvings_of(key, whole, cx);
                    (halvings, rasters::reached(key, cx))
                });
                let begun = async move {
                    let image = match there {
                        Some(there) => image.begun_at(there),
                        None => image,
                    };
                    halved(image, halvings)
                };
                Ok(background.spawn(begun).await)
            }
            Err(reason) => Err(reason),
        };
        cx.update(|cx| rasters::land(key, landed, cx));
    });
    cx.default_global::<Rasters>().decoding(key, keys, landing);
}

fn with_raster(
    mut element: Div,
    image: Arc<RenderImage>,
    style: &wire::ImageStyle,
    was_asked_to_move: bool,
    arrives: Option<super::moving::Shown>,
) -> Div {
    let picture = img(image)
        .size_full()
        .grayscale(style.grayscale)
        .was_asked_to_move(was_asked_to_move)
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
        Some(shown) => element.child(fades_in(picture, shown)),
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
                    (held.bytes.clone(), checked.clone())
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
                None => element.child(say!(t, svg_data_unavailable)),
            },
            wire::SvgSource::Asset(path) if wire::safe_asset_path(path) => element.child(
                svg_glyph(GlyphSource::Asset(path.clone().into()), *transformation),
            ),
            wire::SvgSource::Asset(_) => element.child(say!(t, svg_asset_identifier_refused)),
            wire::SvgSource::External(_) => element.child(say!(t, external_svg_path_refused)),
            wire::SvgSource::None => element.child(say!(t, svg_source_unavailable)),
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
        self.plays.pictures_go();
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
            plays,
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
                element = element.child(say!(t, host_image_resource_unavailable));
                None
            }
            _ => {
                let fit = raster_fit(self.extent, image_style.object_fit, window);
                let named = self.names_raster(*hash, data, fit, cx);
                let (key, _) = named;
                rasters::goes_along(key, cx);
                let shown = self.raster(named, *hash, data, fit, cx);
                self.owned().pictures.entry(key).or_default();
                element = element.child(self.tells_where_it_is(key));
                match shown {
                    Shown::Drawn(image) | Shown::AtAnotherShare(image) => {
                        let arrives = self
                            .owned()
                            .played
                            .picture_arrives(&self.authored_path, *hash);
                        let stood = Self::image_state(*loading, *fallback, state_children, false);
                        if let Some((shown, stood)) = arrives.as_ref().zip(stood) {
                            let stood = self.node(stood, window, cx);
                            let style = element.style().clone();
                            element = element.child(stands_under(stood, &style, shown));
                        }
                        let tells = self.steers(node, key, &image, cx);
                        let was_asked = plays.is_some() && was_asked_to_move(key, cx);
                        element = with_raster(element, image, image_style, was_asked, arrives)
                            .children(tells);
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
        let extent = self.extent_of(node, window.rem_size());
        let around = std::mem::replace(&mut self.extent, extent);
        if let wire::Node::Image {
            hash,
            data,
            image_style,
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
                let fit = raster_fit(self.extent, image_style.object_fit, window);
                let named = self.names_raster(*hash, data, fit, cx);
                self.raster(named, *hash, data, fit, cx);
            }
        }
        for child in node.children() {
            self.reads_pictures(child, window, cx);
        }
        self.extent = around;
    }

    /// The raster a picture is drawn from where it is decoded for `fit`, and how many keys its blobs are
    /// named with by now.
    fn names_raster(
        &self,
        hash: u64,
        data: Option<&wire::ImageData>,
        fit: RasterFit,
        cx: &mut Context<Self>,
    ) -> (RasterKey, usize) {
        let origin =
            (self.supplies.reader.as_ref()).map_or_else(Origin::default, PictureReader::origin);
        let rasters = cx.default_global::<Rasters>();
        let (picture, keys) = match data {
            Some(wire::ImageData::Blobs(ids)) => {
                let reader = self.supplies.reader.as_ref();
                let opened_for = reader.and_then(|reader| reader.opened_for(ids));
                let (program, keys) = opened_for.unzip();
                let picture = rasters.named(("blobs", origin.network, program, ids));
                (picture, keys.unwrap_or_default())
            }
            _ => (rasters.named(("held", origin, hash)), 0),
        };
        (rasters.key(picture, fit), keys)
    }

    fn raster(
        &mut self,
        (key, keys): (RasterKey, usize),
        hash: u64,
        data: Option<&wire::ImageData>,
        fit: RasterFit,
        cx: &mut Context<Self>,
    ) -> Shown {
        let rasters = cx.default_global::<Rasters>();
        let (is_to_decode, its_own) = match rasters.show(key, keys) {
            Shown::Undecoded => (true, Shown::Pending),
            Shown::AtAnotherShare(image) => (true, Shown::Drawn(image)),
            shown => (false, shown),
        };
        let shown = match its_own {
            Shown::Pending | Shown::Failed if fit.takes_another_size() => {
                (rasters.at_another_size(key)).map_or(its_own, Shown::Drawn)
            }
            _ => its_own,
        };
        if !is_to_decode {
            return shown;
        }
        let decode = match data {
            None => return shown,
            Some(wire::ImageData::Blobs(ids)) => {
                let named: Option<Vec<abi::BlobId>> = (ids.iter())
                    .map(String::as_str)
                    .map(crate::runtime::pictures::blob_id)
                    .collect();
                let read = (self.supplies.reader.as_ref())
                    .zip(named)
                    .map(|(reader, named)| reader.read(named));
                let Some(read) = read else {
                    let Shown::Pending = shown else {
                        return shown;
                    };
                    cx.default_global::<Rasters>().failed(key, keys);
                    return Shown::Failed;
                };
                Decode::Read(read)
            }
            Some(data) => Decode::Held(
                (self.supplies.pictures.raster.get(&hash).cloned())
                    .unwrap_or_else(|| Arc::new(data.clone())),
            ),
        };
        start_decode(key, keys, decode, fit, cx);
        shown
    }

    fn tells_where_it_is(&self, key: RasterKey) -> impl IntoElement + use<> {
        let owner = self.standing();
        canvas(
            move |bounds, window, _| owner.draws_picture(key, window.drawn_bounds(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .moving_along()
        .showing(gpui_kit::Shows::Nothing)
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
