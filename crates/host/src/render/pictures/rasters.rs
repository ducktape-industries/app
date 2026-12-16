//! The app's one cache of decoded pictures, shared by every view and window: a raster by what it
//! shows and the box it is drawn in, decoded off the UI thread, and kept within the device's
//! picture memory setting (`backend::memory_bounds`) beside what the trees draw.
use crate::render::ViewTree;
use gpui_kit::{App, EntityId, Global, RenderImage, Task, WeakEntity};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash, RandomState};
use std::sync::Arc;

#[derive(Clone)]
pub(super) enum Viewer {
    Tree(WeakEntity<ViewTree>),
    Shell(WeakEntity<()>),
}

impl Viewer {
    fn entity_id(&self) -> EntityId {
        match self {
            Self::Tree(tree) => tree.entity_id(),
            Self::Shell(element) => element.entity_id(),
        }
    }

    fn ready(self, key: u64, cx: &mut App) {
        match self {
            Self::Tree(tree) => {
                let _ = tree.update(cx, |tree, cx| tree.touch_picture(key, cx));
            }
            Self::Shell(element) => {
                let _ = element.update(cx, |_, cx| cx.notify());
            }
        }
    }
}

/// One picture's raster in the cache.
enum Entry {
    /// Decoding off the UI thread; each tree that asked is told when it lands.
    Pending {
        _decoding: Task<()>,
        waiting: Vec<Viewer>,
    },
    /// Decoded, with the use that drew it last.
    Drawn { image: Arc<RenderImage>, used: u64 },
    /// Decoded to this many bytes, with no room for them beside the rasters the trees draw.
    Refused { bytes: usize },
    /// Its bytes did not read or decode.
    Failed,
}

/// What a tree draws for a picture.
pub(in crate::render) enum Shown {
    /// Its raster.
    Drawn(Arc<RenderImage>),
    /// Its loading state, while it decodes.
    Pending,
    /// Its fallback.
    Failed,
    /// Nothing held: the tree starts its decode (`Rasters::decoding`).
    Undecoded,
}

/// What a landed decode leaves to do: the trees to tell, and the rasters evicted to hold it.
#[derive(Default)]
pub(in crate::render) struct Landed {
    waiting: Vec<Viewer>,
    pub(in crate::render) evicted: Vec<Arc<RenderImage>>,
}

/// The cache, a gpui global: each entry by key, the bytes the drawn ones hold, and what each tree drew last.
#[derive(Default)]
pub(crate) struct Rasters {
    entries: HashMap<u64, Entry>,
    bytes: usize,
    uses: u64,
    pinned: HashMap<EntityId, HashSet<u64>>,
    keys: RandomState,
    refusal_logged: bool,
    #[cfg(test)]
    decodes: u64,
}

impl Global for Rasters {}

const ENTRY_BYTES: usize = std::mem::size_of::<(u64, Entry)>();

fn cache_fits(count: usize, used: usize, additional: usize, budget: u64) -> bool {
    let charged = (count.saturating_add(1))
        .saturating_mul(ENTRY_BYTES)
        .saturating_add(used)
        .saturating_add(additional);
    charged as u64 <= budget
}

fn raster_len(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame))
        .map(<[u8]>::len)
        .sum()
}

fn first_frame(image: &RenderImage) -> Option<RenderImage> {
    let is_animated = image.frame_count() > 1;
    if !is_animated {
        return None;
    }
    let size = image.size(0);
    let pixels = image::RgbaImage::from_raw(
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
        image.as_bytes(0)?.to_vec(),
    )?;
    Some(RenderImage::new(vec![image::Frame::new(pixels)]))
}

impl Rasters {
    pub(in crate::render) fn pixel_budget(budget: u64) -> u64 {
        budget.saturating_sub(ENTRY_BYTES as u64)
    }

    pub(in crate::render) fn key(&self, named: impl Hash) -> u64 {
        self.keys.hash_one(named)
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn show(&mut self, key: u64, tree: &Viewer, budget: u64) -> Shown {
        let refused = match self.entries.get_mut(&key) {
            None => return Shown::Undecoded,
            Some(Entry::Drawn { image, used }) => {
                self.uses += 1;
                *used = self.uses;
                return Shown::Drawn(image.clone());
            }
            Some(Entry::Pending { waiting, .. }) => {
                let asked = waiting
                    .iter()
                    .any(|asked| asked.entity_id() == tree.entity_id());
                if !asked {
                    waiting.push(tree.clone());
                }
                return Shown::Pending;
            }
            Some(Entry::Failed) => return Shown::Failed,
            Some(Entry::Refused { bytes }) => *bytes,
        };
        match self.room_for(refused, budget) {
            true => Shown::Undecoded,
            false => Shown::Failed,
        }
    }

    pub(super) fn decoding(&mut self, key: u64, decoding: Task<()>, tree: Viewer) {
        #[cfg(test)]
        {
            self.decodes += 1;
        }
        let waiting = vec![tree];
        self.entries.insert(
            key,
            Entry::Pending {
                _decoding: decoding,
                waiting,
            },
        );
    }

    pub(in crate::render) fn failed(&mut self, key: u64) {
        self.entries.insert(key, Entry::Failed);
    }

    pub(in crate::render) fn landed(
        &mut self,
        key: u64,
        landed: Result<RenderImage, String>,
        budget: u64,
    ) -> Landed {
        let Some(Entry::Pending { waiting, .. }) = self.entries.remove(&key) else {
            return Landed::default();
        };
        let mut evicted = Vec::new();
        let entry = match landed {
            Err(reason) => {
                tracing::warn!(
                    target: "ducktape::app",
                    reason = "program_view_picture_unread",
                    error = reason,
                    "a picture the view named did not read or decode; drawing its fallback"
                );
                Entry::Failed
            }
            Ok(image) => match self.fitting(image, budget, &mut evicted) {
                Ok(image) => {
                    self.bytes += raster_len(&image);
                    self.uses += 1;
                    Entry::Drawn {
                        image: Arc::new(image),
                        used: self.uses,
                    }
                }
                Err(bytes) => {
                    self.log_refusal();
                    Entry::Refused { bytes }
                }
            },
        };
        self.entries.insert(key, entry);
        Landed { waiting, evicted }
    }

    pub(in crate::render) fn pin(&mut self, tree: EntityId, keys: HashSet<u64>) {
        self.pinned.insert(tree, keys);
        self.forget_failures_no_tree_draws();
    }

    pub(in crate::render) fn unpin(&mut self, tree: EntityId) {
        self.pinned.remove(&tree);
        self.forget_failures_no_tree_draws();
    }

    fn forget_failures_no_tree_draws(&mut self) {
        let drawn: HashSet<u64> = self.pinned.values().flatten().copied().collect();
        self.entries.retain(|key, entry| match entry {
            Entry::Refused { .. } | Entry::Failed => drawn.contains(key),
            Entry::Pending { .. } | Entry::Drawn { .. } => true,
        });
    }

    fn is_pinned(&self, key: u64) -> bool {
        self.pinned.values().any(|keys| keys.contains(&key))
    }

    fn drawn_count(&self) -> usize {
        (self.entries.values())
            .filter(|entry| matches!(entry, Entry::Drawn { .. }))
            .count()
    }

    fn room_for(&self, bytes: usize, budget: u64) -> bool {
        let (count, held) = (self.entries.iter())
            .filter(|(key, _)| self.is_pinned(**key))
            .filter_map(|(_, entry)| match entry {
                Entry::Drawn { image, .. } => Some(raster_len(image)),
                _ => None,
            })
            .fold((0, 0), |(count, held), bytes| (count + 1, held + bytes));
        cache_fits(count, held, bytes, budget)
    }

    fn fitting(
        &mut self,
        image: RenderImage,
        budget: u64,
        evicted: &mut Vec<Arc<RenderImage>>,
    ) -> Result<RenderImage, usize> {
        let whole = raster_len(&image);
        let held = match self.room_for(whole, budget) {
            true => image,
            false => {
                let Some(still) = first_frame(&image) else {
                    return Err(whole);
                };
                let still_bytes = raster_len(&still);
                if !self.room_for(still_bytes, budget) {
                    return Err(still_bytes);
                }
                still
            }
        };
        self.make_room(raster_len(&held), budget, evicted);
        Ok(held)
    }

    fn make_room(&mut self, additional: usize, budget: u64, evicted: &mut Vec<Arc<RenderImage>>) {
        while !cache_fits(self.drawn_count(), self.bytes, additional, budget) {
            let least_recently_drawn = (self.entries.iter())
                .filter(|(key, _)| !self.is_pinned(**key))
                .filter_map(|(key, entry)| match entry {
                    Entry::Drawn { used, .. } => Some((*key, *used)),
                    _ => None,
                })
                .min_by_key(|(_, used)| *used)
                .map(|(key, _)| key);
            let Some(key) = least_recently_drawn else {
                return;
            };
            if let Some(Entry::Drawn { image, .. }) = self.entries.remove(&key) {
                self.bytes -= raster_len(&image);
                evicted.push(image);
            }
        }
    }

    fn log_refusal(&mut self) {
        if !std::mem::replace(&mut self.refusal_logged, true) {
            tracing::warn!(
                target: "ducktape::app",
                reason = "program_view_image_cache_full",
                held = self.bytes,
                rasters = self.drawn_count(),
                "program view pictures past the app's raster cache; drawing their fallback"
            );
        }
    }

    #[cfg(test)]
    pub(in crate::render) fn decodes(&self) -> u64 {
        self.decodes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::render) fn drawn_rasters(&self) -> Vec<Arc<RenderImage>> {
        (self.entries.values())
            .filter_map(|entry| match entry {
                Entry::Drawn { image, .. } => Some(image.clone()),
                _ => None,
            })
            .collect()
    }
}

pub(in crate::render) fn land(key: u64, landed: Result<RenderImage, String>, cx: &mut App) {
    let budget = crate::backend::memory_bounds().picture_bytes;
    let Landed { waiting, evicted } = cx.default_global::<Rasters>().landed(key, landed, budget);
    for image in evicted {
        cx.drop_image(image, None);
    }
    for viewer in waiting {
        viewer.ready(key, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::AppContext as _;

    const ONE_FRAME: usize = 64 * 64 * 4;

    fn animation(frames: usize) -> RenderImage {
        let frame = |shade: u8| {
            image::Frame::new(image::RgbaImage::from_pixel(
                64,
                64,
                image::Rgba([shade, 0, 0, 255]),
            ))
        };
        RenderImage::new((0..frames).map(|at| frame(at as u8)).collect::<Vec<_>>())
    }

    fn a_picture(side: u32) -> RenderImage {
        let pixels = image::RgbaImage::from_pixel(side, side, image::Rgba([0, 0, 255, 255]));
        RenderImage::new(vec![image::Frame::new(pixels)])
    }

    fn a_tree(cx: &mut gpui_kit::TestAppContext) -> gpui_kit::Entity<ViewTree> {
        cx.update(|cx| cx.new(|_| ViewTree::new(view_wire::Node::empty())))
    }

    fn decoded_as(
        rasters: &mut Rasters,
        key: u64,
        landed: Result<RenderImage, String>,
        tree: &WeakEntity<ViewTree>,
        budget: u64,
    ) -> Landed {
        rasters.decoding(key, Task::ready(()), Viewer::Tree(tree.clone()));
        rasters.landed(key, landed, budget)
    }

    fn drawn(rasters: &Rasters, key: u64) -> Option<Arc<RenderImage>> {
        match rasters.entries.get(&key) {
            Some(Entry::Drawn { image, .. }) => Some(image.clone()),
            _ => None,
        }
    }

    #[gpui_kit::test]
    fn a_shell_mark_and_a_view_share_one_decode_and_both_hear_it_land(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let tree = a_tree(cx);
        let shell = cx.update(|cx| cx.new(|_| ()));
        let tile = Viewer::Shell(shell.downgrade());
        let view = Viewer::Tree(tree.downgrade());
        let mut rasters = Rasters::default();
        rasters.decoding(4, Task::ready(()), tile.clone());
        for viewer in [&view, &tile, &view] {
            assert!(matches!(rasters.show(4, viewer, u64::MAX), Shown::Pending));
        }
        let ready = rasters.landed(4, Ok(a_picture(32)), u64::MAX);
        let asked: Vec<_> = ready.waiting.iter().map(Viewer::entity_id).collect();
        assert_eq!(asked, [shell.entity_id(), tree.entity_id()]);
        for viewer in [&view, &tile] {
            assert!(matches!(rasters.show(4, viewer, u64::MAX), Shown::Drawn(_)));
        }
        assert_eq!(rasters.decodes(), 1);
    }

    #[test]
    fn the_cache_charges_each_raster_its_bytes_and_its_entry() {
        let budget = 10 * ENTRY_BYTES as u64 + 100;
        assert!(cache_fits(9, 100, 0, budget));
        assert!(!cache_fits(10, 100, 0, budget));
        assert!(!cache_fits(9, 100, 1, budget));
        assert!(!cache_fits(1, 0, usize::MAX, budget));
    }

    #[gpui_kit::test]
    fn a_picture_with_no_room_beside_what_the_trees_draw_is_not_decoded_again_each_frame(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let entity = a_tree(cx);
        let tree = entity.downgrade();
        let budget = (3 * ENTRY_BYTES + ONE_FRAME + ONE_FRAME / 2) as u64;
        let mut rasters = Rasters::default();
        decoded_as(&mut rasters, 1, Ok(animation(1)), &tree, budget);
        rasters.pin(entity.entity_id(), HashSet::from([1, 2]));
        let refused = decoded_as(&mut rasters, 2, Ok(animation(1)), &tree, budget);
        assert!(refused.evicted.is_empty(), "the raster a tree draws stays");
        assert!(drawn(&rasters, 2).is_none());
        for _frame in 0..3 {
            assert!(matches!(
                rasters.show(2, &Viewer::Tree(tree.clone()), budget),
                Shown::Failed
            ));
        }
        assert_eq!(rasters.decodes(), 2, "the refused picture was decoded once");

        rasters.pin(entity.entity_id(), HashSet::from([2]));
        assert!(
            matches!(
                rasters.show(2, &Viewer::Tree(tree.clone()), budget),
                Shown::Undecoded
            ),
            "once the tree no longer draws the other, there is room to decode it again"
        );
        let held = decoded_as(&mut rasters, 2, Ok(animation(1)), &tree, budget);
        assert_eq!(held.evicted.len(), 1, "the raster no tree draws made room");
        assert!(drawn(&rasters, 1).is_none());
        assert!(drawn(&rasters, 2).is_some());
        assert_eq!(rasters.bytes(), ONE_FRAME);
    }

    #[gpui_kit::test]
    fn a_picture_with_no_room_beside_the_drawn_ones_leaves_the_rasters_no_tree_draws(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let entity = a_tree(cx);
        let tree = entity.downgrade();
        let budget = (2 * ENTRY_BYTES + 2 * ONE_FRAME) as u64;
        let mut rasters = Rasters::default();
        decoded_as(&mut rasters, 1, Ok(animation(1)), &tree, budget);
        decoded_as(&mut rasters, 3, Ok(animation(1)), &tree, budget);
        rasters.pin(entity.entity_id(), HashSet::from([1, 2]));
        let refused = decoded_as(&mut rasters, 2, Ok(a_picture(128)), &tree, budget);
        assert!(
            refused.evicted.is_empty(),
            "a refused picture evicted nothing"
        );
        assert!(drawn(&rasters, 2).is_none());
        assert!(
            drawn(&rasters, 3).is_some(),
            "the closed view's raster stays"
        );
        assert_eq!(rasters.bytes(), 2 * ONE_FRAME);
    }

    #[gpui_kit::test]
    fn an_animation_whose_first_frame_fits_beside_the_others_evicts_nothing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let entity = a_tree(cx);
        let tree = entity.downgrade();
        let budget = (3 * ENTRY_BYTES + 3 * ONE_FRAME) as u64;
        let mut rasters = Rasters::default();
        decoded_as(&mut rasters, 1, Ok(animation(1)), &tree, budget);
        decoded_as(&mut rasters, 3, Ok(animation(1)), &tree, budget);
        rasters.pin(entity.entity_id(), HashSet::from([1, 2]));
        let held = decoded_as(&mut rasters, 2, Ok(animation(3)), &tree, budget);
        assert!(
            held.evicted.is_empty(),
            "the whole animation evicted nothing"
        );
        assert_eq!(
            drawn(&rasters, 2).expect("its first frame").frame_count(),
            1
        );
        assert!(
            drawn(&rasters, 3).is_some(),
            "the closed view's raster stays"
        );
        assert_eq!(rasters.bytes(), 3 * ONE_FRAME);
    }

    #[gpui_kit::test]
    fn a_failure_is_kept_while_a_tree_draws_it_and_forgotten_once_none_does(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let entity = a_tree(cx);
        let tree = entity.downgrade();
        let mut rasters = Rasters::default();
        decoded_as(&mut rasters, 5, Err("no such blob".into()), &tree, u64::MAX);
        rasters.pin(entity.entity_id(), HashSet::from([5]));
        assert!(matches!(
            rasters.show(5, &Viewer::Tree(tree.clone()), u64::MAX),
            Shown::Failed
        ));
        rasters.unpin(entity.entity_id());
        assert!(matches!(
            rasters.show(5, &Viewer::Tree(tree), u64::MAX),
            Shown::Undecoded
        ));
    }

    #[gpui_kit::test]
    fn an_animation_with_no_room_beside_the_others_is_held_as_its_first_frame(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let entity = a_tree(cx);
        let tree = entity.downgrade();
        let budget = (3 * ENTRY_BYTES + 2 * ONE_FRAME) as u64;
        let mut rasters = Rasters::default();
        decoded_as(&mut rasters, 1, Ok(animation(1)), &tree, budget);
        rasters.pin(entity.entity_id(), HashSet::from([1, 2]));
        decoded_as(&mut rasters, 2, Ok(animation(3)), &tree, budget);
        let held = drawn(&rasters, 2).expect("its first frame is held");
        assert_eq!(held.frame_count(), 1);
        assert_eq!(held.as_bytes(0), animation(3).as_bytes(0));
        assert_eq!(rasters.bytes(), 2 * ONE_FRAME);
    }

    #[gpui_kit::test]
    fn an_animation_with_room_is_held_whole(cx: &mut gpui_kit::TestAppContext) {
        let entity = a_tree(cx);
        let mut rasters = Rasters::default();
        decoded_as(
            &mut rasters,
            1,
            Ok(animation(3)),
            &entity.downgrade(),
            u64::MAX,
        );
        assert_eq!(drawn(&rasters, 1).expect("held").frame_count(), 3);
        assert_eq!(rasters.bytes(), 3 * ONE_FRAME);
    }
}
