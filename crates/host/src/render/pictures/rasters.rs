//! The app's one cache of decoded pictures, shared by every view and window. The pictures the trees
//! draw share the device's picture memory setting (`backend::memory_bounds`), those in sight first: it
//! says how fine each is held, never whether it is drawn. Rasters no tree draws stay in what is left.
use crate::render::ViewTree;
use gpui_kit::{App, EntityId, Global, RenderImage, Task, WeakEntity};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash, RandomState};
use std::sync::Arc;

/// A decoded picture: its raster, in half the bytes of the whole one for each of its halvings.
struct Held {
    image: Arc<RenderImage>,
    whole_bytes: usize,
    halvings: u32,
    halvings_its_share_asks: u32,
    used: u64,
}

/// One picture's raster in the cache.
enum Entry {
    /// Decoding off the UI thread, drawn meanwhile from what was held before.
    Pending {
        _decoding: Task<()>,
        whole_bytes: Option<usize>,
        halvings: u32,
        before: Option<Held>,
    },
    /// Decoded.
    Drawn(Held),
    /// Its bytes did not read or decode.
    Failed,
}

impl Entry {
    fn whole_bytes(&self) -> Option<usize> {
        match self {
            Self::Pending { whole_bytes, .. } => *whole_bytes,
            Self::Drawn(held) => Some(held.whole_bytes),
            Self::Failed => None,
        }
    }

    fn held(&self) -> Option<&Held> {
        match self {
            Self::Drawn(held) => Some(held),
            Self::Pending { before, .. } => before.as_ref(),
            Self::Failed => None,
        }
    }
}

/// What a tree draws for a picture.
pub(in crate::render) enum Shown {
    /// Its raster.
    Drawn(Arc<RenderImage>),
    /// Its raster, finer or coarser than its share now asks for: the tree decodes it again.
    AtAnotherShare(Arc<RenderImage>),
    /// Its loading state, while it decodes.
    Pending,
    /// Its fallback.
    Failed,
    /// Nothing held: the tree decodes it (`Rasters::decoding`).
    Undecoded,
}

/// The trees that draw a picture, each with it, to draw it again.
type Told = Vec<(WeakEntity<ViewTree>, u64)>;

/// What a landed decode leaves to do: the trees to tell, and the rasters let go for it.
#[derive(Default)]
struct Landed {
    told: Told,
    let_go: Vec<Arc<RenderImage>>,
}

/// A tree and the pictures it draws, each with whether it is in sight.
struct Drawing {
    tree: WeakEntity<ViewTree>,
    in_sight: HashMap<u64, bool>,
}

/// The most bytes any one of the drawn pictures is held in, in sight and out of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shares {
    in_sight: usize,
    out_of_sight: usize,
}

impl Default for Shares {
    fn default() -> Self {
        Self {
            in_sight: usize::MAX,
            out_of_sight: usize::MAX,
        }
    }
}

impl Shares {
    fn of(in_sight: Vec<usize>, out_of_sight: Vec<usize>, budget: u64) -> Self {
        let entries = (in_sight.len() + out_of_sight.len() + 1).saturating_mul(ENTRY_BYTES);
        let room = usize::try_from(budget).unwrap_or(usize::MAX);
        let (in_sight, left) = shared_out(in_sight, room.saturating_sub(entries));
        let (out_of_sight, _) = shared_out(out_of_sight, left);
        Self {
            in_sight,
            out_of_sight,
        }
    }

    fn halvings(self, whole_bytes: usize, in_sight: bool) -> u32 {
        let share = match in_sight {
            true => self.in_sight,
            false => self.out_of_sight,
        };
        halvings_to_fit(whole_bytes, share)
    }
}

fn shared_out(mut pictures: Vec<usize>, room: usize) -> (usize, usize) {
    pictures.sort_unstable();
    let mut left = room;
    for (at, whole_bytes) in pictures.iter().enumerate() {
        let each = left / (pictures.len() - at);
        if *whole_bytes > each {
            let held = |whole_bytes: &usize| whole_bytes >> halvings_to_fit(*whole_bytes, each);
            let taken: usize = pictures[at..].iter().map(held).sum();
            return (each, left.saturating_sub(taken));
        }
        left -= whole_bytes;
    }
    (usize::MAX, left)
}

const ONE_PIXEL: usize = 4;

fn halvings_to_fit(whole_bytes: usize, share: usize) -> u32 {
    let share = share.max(ONE_PIXEL);
    let mut halvings = 0;
    while whole_bytes >> halvings > share {
        halvings += 1;
    }
    halvings
}

/// The cache, a gpui global: each entry by key, the bytes the held ones take, what each tree drew
/// last, and how the budget is shared out among those.
#[derive(Default)]
pub(crate) struct Rasters {
    entries: HashMap<u64, Entry>,
    bytes: usize,
    uses: u64,
    drawings: HashMap<EntityId, Drawing>,
    in_sight: HashMap<u64, bool>,
    shares: Shares,
    keys: RandomState,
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

    pub(super) fn show(&mut self, key: u64) -> Shown {
        let (held, is_decoding) = match self.entries.get_mut(&key) {
            None => return Shown::Undecoded,
            Some(Entry::Failed) => return Shown::Failed,
            Some(Entry::Pending { before: None, .. }) => return Shown::Pending,
            Some(Entry::Pending {
                before: Some(held), ..
            }) => (held, true),
            Some(Entry::Drawn(held)) => (held, false),
        };
        self.uses += 1;
        held.used = self.uses;
        let image = held.image.clone();
        let is_at_its_share = held.halvings == held.halvings_its_share_asks;
        match is_at_its_share || is_decoding {
            true => Shown::Drawn(image),
            false => Shown::AtAnotherShare(image),
        }
    }

    pub(super) fn decoding(&mut self, key: u64, decoding: Task<()>) {
        #[cfg(test)]
        {
            self.decodes += 1;
        }
        let before = match self.entries.remove(&key) {
            Some(Entry::Drawn(held)) => Some(held),
            _ => None,
        };
        self.entries.insert(
            key,
            Entry::Pending {
                _decoding: decoding,
                whole_bytes: before.as_ref().map(|held| held.whole_bytes),
                halvings: 0,
                before,
            },
        );
    }

    pub(in crate::render) fn failed(&mut self, key: u64) {
        self.entries.insert(key, Entry::Failed);
    }

    fn halvings_of(&mut self, key: u64, decoded_bytes: usize, budget: u64) -> (u32, Told) {
        if let Some(Entry::Pending { whole_bytes, .. }) = self.entries.get_mut(&key) {
            *whole_bytes = Some(decoded_bytes);
        }
        let told = self.share_out(budget);
        let asked = self.halvings_asked(key, decoded_bytes);
        if let Some(Entry::Pending { halvings, .. }) = self.entries.get_mut(&key) {
            *halvings = asked;
        }
        (asked, told)
    }

    fn halvings_asked(&self, key: u64, whole_bytes: usize) -> u32 {
        (self.in_sight.get(&key)).map_or(0, |in_sight| self.shares.halvings(whole_bytes, *in_sight))
    }

    fn landed(&mut self, key: u64, landed: Result<RenderImage, String>, budget: u64) -> Landed {
        let Some(Entry::Pending {
            whole_bytes,
            halvings,
            before,
            ..
        }) = self.entries.remove(&key)
        else {
            return Landed::default();
        };
        let mut let_go = Vec::new();
        let entry = match landed {
            Err(reason) => {
                tracing::warn!(
                    target: "ducktape::app",
                    reason = "program_view_picture_unread",
                    error = reason,
                    "a picture the view named did not read or decode; drawing what is held of it, or its fallback"
                );
                Some(before.map_or(Entry::Failed, |held| {
                    Entry::Drawn(Held {
                        halvings: held.halvings_its_share_asks,
                        ..held
                    })
                }))
            }
            Ok(image) => {
                if let Some(before) = before {
                    self.bytes -= before.image.bytes();
                    let_go.push(before.image);
                }
                let is_drawn = self.in_sight.contains_key(&key);
                let is_held = is_drawn || self.fits_beside_the_drawn(image.bytes(), budget);
                is_held.then(|| {
                    self.make_room(image.bytes(), budget, &mut let_go);
                    self.bytes += image.bytes();
                    self.uses += 1;
                    let whole_bytes = whole_bytes.unwrap_or_else(|| image.bytes());
                    Entry::Drawn(Held {
                        image: Arc::new(image),
                        whole_bytes,
                        halvings,
                        halvings_its_share_asks: self.halvings_asked(key, whole_bytes),
                        used: self.uses,
                    })
                })
            }
        };
        self.entries.extend(entry.map(|entry| (key, entry)));
        Landed {
            told: self.trees_that_draw(&HashSet::from([key])),
            let_go,
        }
    }

    fn drawn_by(&mut self, tree: WeakEntity<ViewTree>, in_sight: HashMap<u64, bool>) -> bool {
        let drawing = Drawing { tree, in_sight };
        let id = drawing.tree.entity_id();
        let was = self.drawings.get(&id).map(|was| &was.in_sight);
        let is_as_before = was == Some(&drawing.in_sight);
        if !is_as_before {
            self.drawings.insert(id, drawing);
        }
        !is_as_before
    }

    fn share_out(&mut self, budget: u64) -> Told {
        self.in_sight.clear();
        for (key, in_sight) in self.drawings.values().flat_map(|drawing| &drawing.in_sight) {
            *self.in_sight.entry(*key).or_default() |= in_sight;
        }
        self.entries.retain(|key, entry| match entry {
            Entry::Failed => self.in_sight.contains_key(key),
            Entry::Pending { .. } | Entry::Drawn(_) => true,
        });
        let whole_bytes = |seen: bool| {
            (self.in_sight.iter())
                .filter(|(_, in_sight)| **in_sight == seen)
                .filter_map(|(key, _)| self.entries.get(key)?.whole_bytes())
                .collect()
        };
        self.shares = Shares::of(whole_bytes(true), whole_bytes(false), budget);
        let mut at_another_share = HashSet::new();
        for (key, in_sight) in &self.in_sight {
            let Some(Entry::Drawn(held)) = self.entries.get_mut(key) else {
                continue;
            };
            let asks = self.shares.halvings(held.whole_bytes, *in_sight);
            let asked = std::mem::replace(&mut held.halvings_its_share_asks, asks);
            let turns = asks != asked && asks != held.halvings;
            if turns {
                at_another_share.insert(*key);
            }
        }
        self.trees_that_draw(&at_another_share)
    }

    fn trees_that_draw(&self, pictures: &HashSet<u64>) -> Told {
        (self.drawings.values())
            .flat_map(|drawing| {
                (drawing.in_sight.keys())
                    .filter(|key| pictures.contains(key))
                    .map(|key| (drawing.tree.clone(), *key))
            })
            .collect()
    }

    fn held(&self) -> impl Iterator<Item = (u64, &Held)> {
        (self.entries.iter()).filter_map(|(key, entry)| Some((*key, entry.held()?)))
    }

    fn fits_beside_the_drawn(&self, bytes: usize, budget: u64) -> bool {
        let (count, drawn) = (self.held())
            .filter(|(key, _)| self.in_sight.contains_key(key))
            .fold((0, 0), |(count, drawn), (_, held)| {
                (count + 1, drawn + held.image.bytes())
            });
        cache_fits(count, drawn, bytes, budget)
    }

    fn make_room(&mut self, additional: usize, budget: u64, let_go: &mut Vec<Arc<RenderImage>>) {
        while !cache_fits(self.held().count(), self.bytes, additional, budget) {
            let least_recently_drawn = (self.entries.iter())
                .filter(|(key, _)| !self.in_sight.contains_key(key))
                .filter_map(|(key, entry)| match entry {
                    Entry::Drawn(held) => Some((*key, held.used)),
                    Entry::Pending { .. } | Entry::Failed => None,
                })
                .min_by_key(|(_, used)| *used)
                .map(|(key, _)| key);
            let Some(Entry::Drawn(held)) =
                least_recently_drawn.and_then(|key| self.entries.remove(&key))
            else {
                return;
            };
            self.bytes -= held.image.bytes();
            let_go.push(held.image);
        }
    }

    #[cfg(test)]
    pub(in crate::render) fn decodes(&self) -> u64 {
        self.decodes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::render) fn drawn_rasters(&self) -> Vec<Arc<RenderImage>> {
        self.held().map(|(_, held)| held.image.clone()).collect()
    }
}

fn budget() -> u64 {
    crate::backend::memory_bounds().picture_bytes
}

fn tell(told: Told, cx: &mut App) {
    if told.is_empty() {
        return;
    }
    cx.defer(move |cx| {
        for (tree, key) in told {
            let _ = tree.update(cx, |tree, cx| tree.touch_picture(key, cx));
        }
    });
}

pub(in crate::render) fn pin(
    tree: WeakEntity<ViewTree>,
    in_sight: HashMap<u64, bool>,
    cx: &mut App,
) {
    let rasters = cx.default_global::<Rasters>();
    if rasters.drawn_by(tree, in_sight) {
        let told = rasters.share_out(budget());
        tell(told, cx);
    }
}

pub(in crate::render) fn unpin(tree: EntityId, cx: &mut App) {
    let rasters = cx.default_global::<Rasters>();
    if rasters.drawings.remove(&tree).is_some() {
        let told = rasters.share_out(budget());
        tell(told, cx);
    }
}

pub(super) fn halvings_of(key: u64, decoded_bytes: usize, cx: &mut App) -> u32 {
    let rasters = cx.default_global::<Rasters>();
    let (halvings, told) = rasters.halvings_of(key, decoded_bytes, budget());
    tell(told, cx);
    halvings
}

pub(super) fn land(key: u64, landed: Result<RenderImage, String>, cx: &mut App) {
    let rasters = cx.default_global::<Rasters>();
    let Landed { told, let_go } = rasters.landed(key, landed, budget());
    for image in let_go {
        cx.drop_image(image, None);
    }
    tell(told, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::picture_resources::halved;
    use gpui_kit::AppContext as _;

    const ONE_FRAME: usize = 64 * 64 * 4;

    fn animation(frames: usize) -> RenderImage {
        let frame = |shade: u8| {
            let pixels = image::RgbaImage::from_pixel(64, 64, image::Rgba([shade, 0, 0, 255]));
            image::Frame::from_parts(pixels, 0, 0, image::Delay::from_numer_denom_ms(40, 1))
        };
        RenderImage::new((0..frames).map(|at| frame(at as u8)).collect::<Vec<_>>())
    }

    fn a_picture(side: u32) -> RenderImage {
        let pixels = image::RgbaImage::from_pixel(side, side, image::Rgba([0, 0, 255, 255]));
        RenderImage::new(vec![image::Frame::new(pixels)])
    }

    fn room_for(rasters: usize, bytes: usize) -> u64 {
        ((rasters + 1) * ENTRY_BYTES + bytes) as u64
    }

    struct Cache {
        rasters: Rasters,
        budget: u64,
        tree: gpui_kit::Entity<ViewTree>,
    }

    impl Cache {
        fn of(budget: u64, cx: &mut gpui_kit::TestAppContext) -> Self {
            let tree = cx.update(|cx| cx.new(|_| ViewTree::new(view_wire::Node::empty())));
            Self {
                rasters: Rasters::default(),
                budget,
                tree,
            }
        }

        fn draws(&mut self, in_sight: &[u64], out_of_sight: &[u64]) -> Vec<u64> {
            let seen = in_sight.iter().map(|key| (*key, true));
            let unseen = out_of_sight.iter().map(|key| (*key, false));
            (self.rasters).drawn_by(self.tree.downgrade(), seen.chain(unseen).collect());
            let told = self.rasters.share_out(self.budget);
            let mut told: Vec<u64> = told.into_iter().map(|(_, key)| key).collect();
            told.sort_unstable();
            told
        }

        fn decodes(&mut self, key: u64, picture: Result<RenderImage, String>) -> Landed {
            self.rasters.decoding(key, Task::ready(()));
            let landed = picture.map(|picture| {
                let bytes = picture.bytes();
                let (halvings, _) = self.rasters.halvings_of(key, bytes, self.budget);
                halved(picture, halvings)
            });
            self.rasters.landed(key, landed, self.budget)
        }

        fn held(&self, key: u64) -> Option<Arc<RenderImage>> {
            let entry = self.rasters.entries.get(&key)?;
            Some(entry.held()?.image.clone())
        }

        fn bytes_of(&self, key: u64) -> usize {
            self.held(key).map_or(0, |image| image.bytes())
        }
    }

    #[test]
    fn the_cache_charges_each_raster_its_bytes_and_its_entry() {
        let budget = 10 * ENTRY_BYTES as u64 + 100;
        assert!(cache_fits(9, 100, 0, budget));
        assert!(!cache_fits(10, 100, 0, budget));
        assert!(!cache_fits(9, 100, 1, budget));
        assert!(!cache_fits(1, 0, usize::MAX, budget));
    }

    #[test]
    fn what_is_in_sight_has_room_first_and_no_picture_has_more_than_another_lacks() {
        let shares = |in_sight: &[usize], out_of_sight: &[usize], bytes| {
            let pictures = in_sight.len() + out_of_sight.len();
            let budget = room_for(pictures, bytes);
            Shares::of(in_sight.to_vec(), out_of_sight.to_vec(), budget)
        };
        assert_eq!(shares(&[300, 200], &[400], 900), Shares::default());
        let beside_one_in_sight = shares(&[600], &[600, 100], 1000);
        assert_eq!(beside_one_in_sight.in_sight, usize::MAX);
        assert_eq!(beside_one_in_sight.out_of_sight, 300);
        let two_in_sight = shares(&[900, 100, 900], &[500], 1100);
        assert_eq!(two_in_sight.in_sight, 500);
        assert_eq!(two_in_sight.out_of_sight, 100);
        assert_eq!(shares(&[900], &[], 0).in_sight, 0);
        assert_eq!(
            [900, 500, 499, 0].map(|share| halvings_to_fit(900, share)),
            [0, 1, 1, 8]
        );
    }

    #[gpui_kit::test]
    fn a_picture_is_drawn_however_little_room_the_others_leave_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut cache = Cache::of(room_for(2, ONE_FRAME + ONE_FRAME / 2), cx);
        cache.draws(&[1], &[2]);
        cache.decodes(1, Ok(a_picture(64)));
        cache.decodes(2, Ok(a_picture(64)));
        assert_eq!(cache.bytes_of(1), ONE_FRAME, "the one in sight is whole");
        let beside = cache.held(2).expect("the one beside it is held too");
        assert!((ONE_FRAME / 3..=ONE_FRAME / 2).contains(&beside.bytes()));
        assert_eq!(beside.size(), a_picture(64).size(), "laid out as it was");

        let mut full = Cache::of(room_for(2, ONE_FRAME), cx);
        full.draws(&[1], &[2]);
        full.decodes(1, Ok(a_picture(64)));
        full.decodes(2, Ok(a_picture(64)));
        assert_eq!(full.bytes_of(1), ONE_FRAME);
        assert_eq!(
            full.bytes_of(2),
            ONE_PIXEL,
            "with no room at all, its colour"
        );
    }

    #[gpui_kit::test]
    fn the_picture_that_comes_into_sight_is_decoded_again_and_drawn_meanwhile(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        for (first, second) in [(1, 2), (2, 1)] {
            let mut cache = Cache::of(room_for(2, ONE_FRAME + ONE_FRAME / 2), cx);
            cache.draws(&[1], &[2]);
            cache.decodes(first, Ok(a_picture(64)));
            cache.decodes(second, Ok(a_picture(64)));
            for key in [1, 2] {
                if let Shown::AtAnotherShare(_) = cache.rasters.show(key) {
                    cache.decodes(key, Ok(a_picture(64)));
                }
            }
            assert_eq!(cache.bytes_of(1), ONE_FRAME, "whichever decoded first");
            assert!(cache.bytes_of(2) <= ONE_FRAME / 2);

            assert_eq!(cache.draws(&[2], &[1]), [1, 2], "the two change places");
            assert!(cache.draws(&[2], &[1]).is_empty(), "each is told once");
            assert!(matches!(cache.rasters.show(2), Shown::AtAnotherShare(_)));
            cache.rasters.decoding(2, Task::ready(()));
            let Shown::Drawn(meanwhile) = cache.rasters.show(2) else {
                panic!("what was held of it is drawn while it decodes");
            };
            let (halvings, _) = cache.rasters.halvings_of(2, ONE_FRAME, cache.budget);
            let whole = halved(a_picture(64), halvings);
            let landed = cache.rasters.landed(2, Ok(whole), cache.budget);
            assert_eq!(landed.let_go, [meanwhile]);
            assert_eq!(landed.told.len(), 1);
            cache.decodes(1, Ok(a_picture(64)));
            assert_eq!(cache.bytes_of(2), ONE_FRAME);
            assert!(cache.bytes_of(1) <= ONE_FRAME / 2);
            assert!(cache.rasters.bytes() <= ONE_FRAME + ONE_FRAME / 2);
            assert!(matches!(cache.rasters.show(1), Shown::Drawn(_)));
        }
    }

    #[gpui_kit::test]
    fn a_picture_is_whole_again_once_the_ones_beside_it_go(cx: &mut gpui_kit::TestAppContext) {
        let mut cache = Cache::of(room_for(2, ONE_FRAME), cx);
        cache.draws(&[1, 2], &[]);
        cache.decodes(1, Ok(a_picture(64)));
        cache.decodes(2, Ok(a_picture(64)));
        assert!(matches!(cache.rasters.show(1), Shown::AtAnotherShare(_)));
        cache.decodes(1, Ok(a_picture(64)));
        assert!(cache.bytes_of(1) <= ONE_FRAME / 2 && cache.bytes_of(2) <= ONE_FRAME / 2);
        assert_eq!(cache.draws(&[2], &[]), [2]);
        cache.decodes(2, Ok(a_picture(64)));
        assert_eq!(cache.bytes_of(2), ONE_FRAME);
    }

    #[gpui_kit::test]
    fn rasters_no_tree_draws_make_room_and_one_that_lands_unseen_takes_none(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut cache = Cache::of(room_for(2, 2 * ONE_FRAME), cx);
        cache.draws(&[1], &[]);
        cache.decodes(1, Ok(a_picture(64)));
        cache.decodes(3, Ok(a_picture(64)));
        assert_eq!(cache.bytes_of(3), ONE_FRAME, "a closed view's raster stays");
        let landed = cache.decodes(4, Ok(a_picture(128)));
        assert!(landed.let_go.is_empty() && cache.held(4).is_none());
        cache.draws(&[1, 2], &[]);
        let landed = cache.decodes(2, Ok(a_picture(64)));
        assert_eq!(landed.let_go.len(), 1, "it went for a picture a tree draws");
        assert!(cache.held(3).is_none());
        assert_eq!(cache.rasters.bytes(), 2 * ONE_FRAME);
    }

    #[gpui_kit::test]
    fn a_failure_is_kept_while_a_tree_draws_it_and_forgotten_once_none_does(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut cache = Cache::of(u64::MAX, cx);
        cache.draws(&[5], &[]);
        cache.decodes(5, Err("no such blob".into()));
        assert!(matches!(cache.rasters.show(5), Shown::Failed));
        cache.draws(&[], &[]);
        assert!(matches!(cache.rasters.show(5), Shown::Undecoded));
    }

    #[gpui_kit::test]
    fn a_picture_that_does_not_decode_again_stays_as_it_is(cx: &mut gpui_kit::TestAppContext) {
        let mut cache = Cache::of(room_for(2, ONE_FRAME), cx);
        cache.draws(&[1], &[2]);
        cache.decodes(1, Ok(a_picture(64)));
        cache.decodes(2, Ok(a_picture(64)));
        let held = cache.held(2);
        assert_eq!(cache.draws(&[2], &[]), [2]);
        cache.decodes(2, Err("the node went away".into()));
        assert_eq!(cache.held(2), held);
        assert!(matches!(cache.rasters.show(2), Shown::Drawn(_)));
    }

    #[gpui_kit::test]
    fn an_animation_with_no_room_beside_the_others_is_its_first_frame_until_there_is(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let whole = animation(3).bytes();
        let mut cache = Cache::of(room_for(2, whole), cx);
        cache.draws(&[1, 2], &[]);
        cache.decodes(1, Ok(a_picture(64)));
        cache.decodes(2, Ok(animation(3)));
        let still = cache.held(2).expect("its first frame is held");
        assert_eq!(still.as_bytes(), animation(1).as_bytes());
        assert_eq!(cache.rasters.bytes(), 2 * ONE_FRAME);

        assert_eq!(cache.draws(&[2], &[]), [2]);
        let landed = cache.decodes(2, Ok(animation(3)));
        assert!(cache.held(2).expect("held").moves());
        assert!(landed.let_go.contains(&still));
        assert_eq!(cache.rasters.bytes(), whole);
    }
}
