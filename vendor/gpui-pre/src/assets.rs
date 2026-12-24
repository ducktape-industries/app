use crate::{
    AtlasTile, DevicePixels, Pixels, PlatformAtlas, Result, SharedString, Size, reel::Reel, size,
};
use parking_lot::Mutex;
use smallvec::SmallVec;

use image::Frame;
use std::{
    borrow::Cow,
    fmt,
    hash::Hash,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

/// A source of assets for this app to use.
pub trait AssetSource: 'static + Send + Sync {
    /// Load the given asset from the source path.
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>>;

    /// List the assets at the given path.
    fn list(&self, path: &str) -> Result<Vec<SharedString>>;
}

impl AssetSource for () {
    fn load(&self, _path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(None)
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

/// A unique identifier for the image cache
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ImageId(pub usize);

#[derive(PartialEq, Eq, Hash, Clone)]
#[expect(missing_docs)]
pub struct RenderImageParams {
    pub image_id: ImageId,
    pub frame_index: usize,
}

/// A cached and processed image, in BGRA format
pub struct RenderImage {
    /// The ID associated with this image
    pub id: ImageId,
    /// The scale factor of this image on render.
    pub(crate) scale_factor: f32,
    size: Size<DevicePixels>,
    bytes: usize,
    frames: Frames,
}

enum Frames {
    Still(Option<Frame>),
    Moving(Mutex<Reel>),
}

fn frame_size(frame: &Frame) -> Size<DevicePixels> {
    let (width, height) = frame.buffer().dimensions();
    size(width.into(), height.into())
}

fn frame_bytes(frame: &Frame) -> usize {
    frame.buffer().as_raw().len()
}

impl PartialEq for RenderImage {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for RenderImage {}

impl RenderImage {
    /// Create a new image from the given data, all of it held. Several frames show one after
    /// another, round after round, unless none of them has a delay.
    pub fn new(data: impl Into<SmallVec<[Frame; 1]>>) -> Self {
        let data = data.into();
        let has_a_delay = |frame: &Frame| !Duration::from(frame.delay()).is_zero();
        let moves = data.len() > 1 && data.iter().any(has_a_delay);
        if !moves {
            return Self::still(data.into_iter().next());
        }
        let holds = data.iter().map(frame_bytes).sum();
        let held: Arc<[Frame]> = data.into_vec().into();
        let rounds = (0..held.len()).cycle().map(move |at| held[at].clone());
        Self::moving(rounds, holds).unwrap_or_else(|| Self::still(None))
    }

    /// An image that shows `frames` one after another, each for its delay, and stays at the last
    /// one if they end; none when there is not one. Each is asked for off the UI thread while the
    /// one before it shows, so the image holds two of them however many there are, beside the
    /// `holds` bytes that `frames` keeps for itself.
    pub fn moving(
        mut frames: impl Iterator<Item = Frame> + Send + 'static,
        holds: usize,
    ) -> Option<Self> {
        let first = frames.next()?;
        let Some(second) = frames.next() else {
            return Some(Self::still(Some(first)));
        };
        Some(Self::of(
            frame_size(&first),
            holds + frame_bytes(&first) + frame_bytes(&second),
            Frames::Moving(Mutex::new(Reel::new(first, second, Box::new(frames)))),
        ))
    }

    fn still(frame: Option<Frame>) -> Self {
        Self::of(
            frame.as_ref().map(frame_size).unwrap_or_default(),
            frame.as_ref().map_or(0, frame_bytes),
            Frames::Still(frame),
        )
    }

    fn of(size: Size<DevicePixels>, bytes: usize, frames: Frames) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

        Self {
            id: ImageId(NEXT_ID.fetch_add(1, SeqCst)),
            scale_factor: 1.0,
            size,
            bytes,
            frames,
        }
    }

    /// The same image, standing still at the frame it shows.
    pub fn into_still(self) -> Self {
        match self.frames {
            Frames::Still(_) => self,
            Frames::Moving(reel) => Self::still(Some(reel.into_inner().into_shown())),
        }
    }

    /// Whether it shows one frame after another.
    pub fn moves(&self) -> bool {
        self.reel().is_some()
    }

    pub(crate) fn reel(&self) -> Option<&Mutex<Reel>> {
        match &self.frames {
            Frames::Still(_) => None,
            Frames::Moving(reel) => Some(reel),
        }
    }

    /// How many bytes it holds, the same however long it runs.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The pixels of an image that stands still; the frames of one that moves come and go.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match &self.frames {
            Frames::Still(frame) => frame
                .as_ref()
                .map(|frame| frame.buffer().as_raw().as_slice()),
            Frames::Moving(_) => None,
        }
    }

    fn shown<R>(&self, read: impl FnOnce(usize, &Frame) -> R) -> Option<R> {
        match &self.frames {
            Frames::Still(frame) => frame.as_ref().map(|frame| read(0, frame)),
            Frames::Moving(reel) => {
                let reel = reel.lock();
                let (shown_before, frame) = reel.shown();
                Some(read(shown_before, frame))
            }
        }
    }

    /// Which frame it shows, counted from its first, with that frame.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shown_frame(&self) -> Option<(usize, Frame)> {
        self.shown(|frame_index, frame| (frame_index, frame.clone()))
    }

    /// The tile in `atlas` of the frame it shows, put there the first time it is asked for, and
    /// which frame that is.
    pub(crate) fn tile(&self, atlas: &dyn PlatformAtlas) -> Result<Option<(usize, AtlasTile)>> {
        let tile = self.shown(|frame_index, frame| {
            let params = RenderImageParams {
                image_id: self.id,
                frame_index,
            };
            let tile = atlas.get_or_insert_with(params.into(), &mut || {
                Ok(Some((
                    frame_size(frame),
                    Cow::Borrowed(frame.buffer().as_raw().as_slice()),
                )))
            })?;
            Ok(tile.map(|tile| (frame_index, tile)))
        });
        tile.unwrap_or(Ok(None))
    }

    /// Get the size of this image, in pixels.
    pub fn size(&self) -> Size<DevicePixels> {
        self.size
    }

    /// Get the size of this image, in pixels for display, adjusted for the scale factor.
    pub(crate) fn render_size(&self) -> Size<Pixels> {
        self.size().map(|v| (v.0 as f32 / self.scale_factor).into())
    }
}

impl fmt::Debug for RenderImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageData")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smallvec::SmallVec;

    #[test]
    fn empty_render_image_does_not_panic() {
        let image = RenderImage::new(SmallVec::new());
        assert!(!image.moves());
        assert_eq!(image.size(), Size::default());
        assert_eq!(image.as_bytes(), None);
        assert_eq!(image.render_size(), Size::default());
        let _ = format!("{image:?}");
    }
}
