//! A view's page change, moved as the phone moves a screen: a frame whose first marked container
//! (`wire::Interactivity::page`) is at another depth slides over the page before it, or off it.
//! iOS's swipe back, routed here by the shell, drags the page on top off the one Back shows.
//! A press moves the screen once: a page is put in place, and does not slide, where nothing of the
//! one before it is on the screen (the shell brings the whole view in, or has a stand-in over it)
//! and where the sheet the press was made in goes down off it.
use super::moving::Flight;
use super::*;
use crate::motion::{self, Motion, Slide, Tween};
use crate::perf::draws;
use std::collections::HashSet;
use std::rc::Rc;

/// The page a frame shows: its path, and how far over its stack's root.
pub(super) type Shown = (AuthoredPath, u32);
type Names = Rc<HashSet<String>>;

/// A page change under way.
pub(super) struct PageMotion {
    /// The page that was on top, in its own tree: drawn, never heard.
    /// Sliding back from a finger, the page kept under the one on top.
    pub(super) leaving: Entity<ViewTree>,
    /// Whether the new page is shallower: the old slides off it.
    pop: bool,
    motion: Motion,
    /// Where it starts, 0 to 1: where a finger let the page go, else 0.
    from: f32,
    /// How fast it starts, its whole way per second: the finger's speed as
    /// it let go, else 0.
    velocity: f32,
    /// Made by the first drawing, and begun when that was asked for.
    tween: Option<Tween>,
    slide: Slide,
    carries: Names,
    pressed_at: Option<rt::time::Instant>,
}

/// The page a view shows after Back, which a swipe back uncovers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uncovers {
    /// The page the one on top was pushed over: the view pops it.
    Parent,
    /// The view's root page: the window's history leads there.
    Root,
    /// Another place of the view, which no tree holds until the view shows it.
    Unseen,
}

/// A Back the page under a finger was let go as, held where it is until the view answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LetGo {
    /// The view hears it: it pops a page, or stays.
    Heard,
    /// The window's history takes it: the view shows the place it is handed, at whatever depth.
    Returned,
}

/// iOS's swipe back on the page on top.
pub(super) struct Finger {
    /// How far the page is dragged off, a share of the width.
    progress: f32,
    /// How fast it moves off, shares of the width per second.
    speed: f32,
    uncovered: Entity<ViewTree>,
    let_go: Option<LetGo>,
}

/// A page turned: where the one now shown stands, where the one before it stood, and the tree a
/// page uncovered again was laid out from, with what stood above it.
pub(super) struct Turned {
    page: AuthoredPath,
    pub(super) slid_off: AuthoredPath,
    uncovered: Option<(Arc<wire::Held>, AuthoredPath)>,
}

impl Turned {
    pub(super) fn page(&self) -> &AuthoredPath {
        &self.page
    }

    pub(super) fn holds(&self, path: &AuthoredPath) -> bool {
        path.starts_with(&self.page)
    }

    /// The node at `path` as it was when what stands there was last laid out.
    pub(super) fn laid(&self, path: &AuthoredPath) -> Option<&wire::Node> {
        let (tree, above) = self.uncovered.as_ref()?;
        tree.find(path.strip_prefix(above.as_slice())?)
    }
}

/// The page `tree` shows: its first marked container.
pub(super) fn shown(tree: &wire::Held, index: &index::Index) -> Option<Shown> {
    let page = index.all(tree, index::Kind::Page).into_iter().next()?;
    let depth = page_depth(tree.node_at(&page.at)?)?;
    Some((page.path, depth))
}

/// The depth a node says it is a page at.
pub(super) fn page_depth(node: &wire::Node) -> Option<u32> {
    match node {
        wire::Node::Container(view_wire::ContainerNode {
            interactivity: Some(interactivity),
            ..
        }) => interactivity.page,
        _ => None,
    }
}

impl ViewTree {
    pub(super) fn turn_page(
        &mut self,
        page: Option<Shown>,
        before: &wire::Held,
        styled: &DrawnStyles,
        typed: &super::copies::Typed,
        cx: &mut Context<Self>,
    ) -> Option<Turned> {
        let pressed_at = self.answers_press.take();
        let was = std::mem::replace(&mut self.page, page);
        let (Some((from, depth)), Some((_, to))) = (was, &self.page) else {
            self.page_motion = None;
            self.kept.clear();
            self.finger = None;
            return None;
        };
        let to = *to;
        let returned = self.returns_with_this_frame();
        let put_in_place = depth == to && !returned;
        if put_in_place {
            return None;
        }
        let pop = to < depth || returned;
        let uncovered = pop.then(|| self.take_back_uncovered(to, cx)).flatten();
        self.kept.retain(|kept, _| *kept < to.min(depth));
        let led = self.finger.is_some();
        let (start, velocity) = match (pop, self.finger.take()) {
            (true, Some(finger)) => (finger.progress, finger.speed),
            _ => (0., 0.),
        };
        let mut leaving = None;
        before.each_own(&from, &mut |_, node| {
            let is_first = leaving.is_none() && page_depth(node).is_some();
            if is_first {
                leaving = Some(node.clone());
            }
        });
        let root = leaving?;
        // the old tree is rooted at the page: its paths start at the page's
        // own id
        let under = from.len().saturating_sub(1);
        let theirs = |path: &AuthoredPath| path.starts_with(&from);
        let scrolls = self
            .scrolls
            .iter()
            .filter(|(path, _)| theirs(path))
            .map(|(path, handle)| (path[under..].to_vec(), handle.clone()))
            .collect();
        let stands_again = &self.stands_again;
        self.scrolls
            .retain(|path, _| !(theirs(path) && stands_again.contains_key(path)));
        // a list is kept at the path its node carries, which the old tree
        // keeps: its state moves as it is (the new frame drops it anyway),
        // and a page pushed over itself starts its own list fresh
        let uniform_lists: HashMap<_, _> =
            self.uniform_lists.extract_if(|p, _| theirs(p)).collect();
        let variable_lists: HashMap<_, _> =
            self.variable_lists.extract_if(|p, _| theirs(p)).collect();
        let tree = Tree::of(root, styled.wire().clone());
        let (ends, bar) = (self.title_row.ends.clone(), self.title_row.bar);
        let home_bar = self.own_home_bar();
        let is_put_in_place = !led && (!self.motions.has_drawn() || self.shuts_a_sheet());
        if is_put_in_place {
            self.motions.starts_anew();
        }
        let still = led || is_put_in_place || motion::reduced(cx);
        let (page, _) = self.page.clone()?;
        let flight = match still {
            true => Flight::default(),
            false => Flight::between(tree.held.root(), self.tree.root(), &page),
        };
        let carries = Rc::new(flight.names);
        let gone_on = Rc::downgrade(&carries);
        let mut tree = self.beside(tree);
        let frames = super::embedded::Frames::of_the_page(from.clone());
        let typed = typed.of_the_page(&from, under);
        let leaving = cx.new(|cx| {
            tree.placed = Default::default();
            tree.typed = typed;
            tree.scrolls = scrolls;
            tree.uniform_lists = uniform_lists;
            tree.variable_lists = variable_lists;
            tree.frames = frames;
            tree.set_row_ends(ends, cx);
            tree.set_bar(bar, cx);
            tree.set_home_bar(home_bar, cx);
            tree.motions.gone_on = gone_on;
            tree
        });
        if !pop {
            self.kept.insert(depth, leaving.clone());
        }
        let (motion, slide) = match carries.is_empty() {
            true => motion::stack(pop, cx),
            false => motion::fades_while_a_name_flies(flight.lasts, pop),
        };
        let pressed_at = pressed_at.filter(|_| !pop);
        if let Some(at) = pressed_at {
            draws::since(at, "page.came");
        }
        self.page_motion = (!is_put_in_place).then(|| PageMotion {
            pressed_at,
            leaving,
            pop,
            motion,
            from: start,
            velocity,
            tween: None,
            slide,
            carries,
        });
        Some(Turned {
            page,
            slid_off: from,
            uncovered,
        })
    }

    /// Gives the page shown again its scrollers and lists back, and answers what they were laid out
    /// from: nothing, where the styles are named in another table now.
    fn take_back_uncovered(
        &mut self,
        depth: u32,
        cx: &mut Context<Self>,
    ) -> Option<(Arc<wire::Held>, AuthoredPath)> {
        let (page, _) = self.page.clone()?;
        let uncovered = self.kept.remove(&depth)?;
        let around = page[..page.len().saturating_sub(1)].to_vec();
        let kept = uncovered.read(cx);
        let styles_held = self.styles.wire().extends(kept.styles.wire());
        let laid = styles_held.then(|| (kept.tree.clone(), around.clone()));
        uncovered.update(cx, |kept, _| {
            for (path, handle) in kept.scrolls.drain() {
                self.scrolls
                    .insert([around.as_slice(), path.as_slice()].concat(), handle);
            }
            self.uniform_lists.extend(kept.uniform_lists.drain());
            self.variable_lists.extend(kept.variable_lists.drain());
        });
        laid
    }

    pub(super) fn page_yet_to_move(&self) -> Option<AuthoredPath> {
        let undrawn = (self.page_motion.as_ref()).is_some_and(|moving| moving.tween.is_none());
        let (path, _) = self.page.as_ref().filter(|_| undrawn)?;
        Some(path.clone())
    }

    pub(crate) fn set_answers_press(&mut self, pressed_at: Option<rt::time::Instant>) {
        self.answers_press = pressed_at;
    }

    fn returns_with_this_frame(&self) -> bool {
        let returns = |finger: &Finger| finger.let_go == Some(LetGo::Returned);
        self.finger.as_ref().is_some_and(returns) && !self.back_queued
    }

    pub(crate) fn set_back_queued(&mut self, queued: bool) {
        self.back_queued = queued;
    }

    pub fn page_rests(&self, cx: &App) -> bool {
        let now = motion::now(cx);
        let still = self
            .page_motion
            .as_ref()
            .is_none_or(|moving| moving.tween.is_some_and(|tween| tween.done(now)));
        still && !self.index.is_covered() && self.finger.is_none()
    }

    pub fn hold_page(&mut self, uncovers: Uncovers, cx: &mut Context<Self>) -> bool {
        let Some((_, depth)) = self.page else {
            return false;
        };
        let pops_off_the_root = uncovers == Uncovers::Parent && depth == 0;
        let follows = !pops_off_the_root && self.page_rests(cx) && !motion::reduced(cx);
        if !follows {
            return false;
        }
        self.page_motion = None;
        let kept = match uncovers {
            Uncovers::Parent => self.kept.get(&(depth - 1)),
            Uncovers::Root => self.kept.get(&0),
            Uncovers::Unseen => None,
        };
        let uncovered = match kept {
            Some(kept) => kept.clone(),
            None => {
                let blank = Tree::of(wire::Node::empty(), wire::Styles::default());
                cx.new(|_| ViewTree::new(blank))
            }
        };
        self.finger = Some(Finger {
            progress: 0.,
            speed: 0.,
            uncovered,
            let_go: None,
        });
        self.frames_go_with_the_page_beside(cx);
        true
    }

    pub fn drag_page(&mut self, progress: f32, speed: f32, cx: &mut Context<Self>) -> bool {
        let held = self.finger.as_mut().filter(|held| held.let_go.is_none());
        let Some(finger) = held else {
            return false;
        };
        finger.progress = progress.clamp(0., 1.);
        finger.speed = speed;
        self.touch_page(cx);
        true
    }

    pub fn drag_page_cancelled(&mut self, cx: &mut Context<Self>) {
        let held = (self.finger.as_ref()).is_some_and(|finger| finger.let_go.is_none());
        if held {
            self.slide_back(cx);
        }
    }

    pub(crate) fn back_heard(&mut self) {
        self.let_page_go(LetGo::Heard);
    }

    pub(crate) fn back_returned(&mut self) {
        self.let_page_go(LetGo::Returned);
    }

    fn let_page_go(&mut self, as_a: LetGo) {
        if let Some(finger) = &mut self.finger {
            finger.let_go = Some(as_a);
        }
    }

    pub(crate) fn back_answered(&mut self, cx: &mut Context<Self>) {
        let waited = (self.finger.as_ref()).is_some_and(|finger| finger.let_go.is_some());
        if waited {
            self.slide_back(cx);
        }
    }

    fn slide_back(&mut self, cx: &mut Context<Self>) {
        let Some(finger) = self.finger.take() else {
            return;
        };
        self.touch_page(cx);
        let in_place_already = finger.progress <= 0.;
        if in_place_already {
            self.frames_go_with_the_page_beside(cx);
            return;
        }
        let (motion, slide) = motion::stack(false, cx);
        self.page_motion = Some(PageMotion {
            leaving: finger.uncovered,
            pop: false,
            motion,
            from: 1. - finger.progress,
            velocity: -finger.speed,
            tween: None,
            slide,
            carries: Names::default(),
            pressed_at: None,
        });
    }

    /// The page beside the one on top while one moves over the other, and how much of it shows:
    /// all of it at 1.
    pub(super) fn page_beside(&self, cx: &App) -> Option<(Entity<ViewTree>, f32)> {
        if let Some(moving) = &self.page_motion {
            let now = motion::now(cx);
            let gone = moving.tween.map_or(moving.from, |tween| tween.at(now));
            return Some((moving.leaving.clone(), (1. - gone).clamp(0., 1.)));
        }
        let finger = self.finger.as_ref()?;
        Some((finger.uncovered.clone(), finger.progress))
    }

    /// Where the screens are while the page being drawn is on its way, the
    /// other page, and whether that is the one on top.
    fn page_on_its_way(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(motion::Placed, Entity<ViewTree>, bool)> {
        let on_top = self
            .page
            .as_ref()
            .is_some_and(|(path, _)| *path == self.authored_path);
        if !on_top {
            return None;
        }
        if let Some(moving) = self.page_motion.as_mut() {
            let tween = *moving.tween.get_or_insert_with(|| {
                Tween::thrown(moving.from, 1., moving.velocity, moving.motion, cx)
                    .as_asked(window, cx)
            });
            let now = motion::now(cx);
            let progress = tween.at(now);
            let has_moved = progress != moving.from;
            if has_moved && let Some(at) = moving.pressed_at.take() {
                draws::since(at, "page.moves");
            }
            if tween.done(now) {
                return None;
            }
            // it is still moving at `now`: one clock read for the frame
            // asked for and the place drawn
            window.request_animation_frame();
            let placed = moving.slide.at(progress, tween.time(now), moving.pop);
            return Some((placed, moving.leaving.clone(), moving.pop));
        }
        let finger = self.finger.as_ref()?;
        let (_, slide) = motion::stack(true, cx);
        let placed = slide.at(finger.progress, finger.progress, true);
        Some((placed, finger.uncovered.clone(), false))
    }

    /// The page on top, `page` as drawn, moving over or under the page it
    /// replaced while that lasts, or off the page kept under it while a
    /// finger holds it; as drawn otherwise.
    pub(super) fn moving_page(
        &mut self,
        page: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((placed, other, over)) = self.page_on_its_way(window, cx) else {
            self.motions.stands_in_place(&self.authored_path);
            return page;
        };
        let below = self.below_the_page(&self.authored_path);
        other.update(cx, |other, cx| other.set_home_bar(below, cx));
        // a press on the other page is no one's: over a pop it would
        // otherwise reach the page under it, unseen
        let other = crate::a11y::leaving(div().id(host_id("page-beside")))
            .size_full()
            .occlude()
            .child(other)
            .into_any_element();
        let stands_on = self.motions.ground_mark(&self.authored_path, false);
        let (other, page) = ((None, other), (Some(stands_on), page));
        let (top, under) = match over {
            true => (other, page),
            false => (page, other),
        };
        let ground = crate::theme::hsla(crate::theme::palette(cx).background);
        let screen = |left: f32, (stands_on, content): (Option<AnyElement>, AnyElement)| {
            div()
                .absolute()
                .top_0()
                .bottom(-below)
                .left(gpui_kit::relative(left))
                .w_full()
                .pb(below)
                .bg(ground)
                .children(stands_on)
                .child(content)
        };
        let both = div()
            .relative()
            .size_full()
            .bg(ground)
            .child(screen(placed.under, under).opacity(placed.under_opacity))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bottom(-below)
                    .bg(rgb(0x000000))
                    .opacity(placed.dim),
            )
            .child(screen(placed.top, top).opacity(placed.opacity));
        super::screen::cut_below(both, below).into_any_element()
    }

    /// Lets go of a page change that is over, and has what it carried over the pages drawn where it
    /// stands.
    pub(super) fn land_the_page(&mut self, cx: &mut Context<Self>) {
        let now = motion::now(cx);
        let is_over = |moving: &mut PageMotion| moving.tween.is_some_and(|tween| tween.done(now));
        let Some(landed) = self.page_motion.take_if(is_over) else {
            return;
        };
        self.frames_go_with_the_page_beside(cx);
        let names = landed.carries.iter();
        for path in names.filter_map(|name| self.motions.stands_at(name)) {
            self.touch_down_to(path, cx);
            cx.notify();
        }
    }

    /// Nothing of its last drawing is on the screen any more: what comes to it next is put in place,
    /// as what a tree draws first is, and no part of it goes there from where that drawing had it.
    pub(crate) fn goes_elsewhere(&mut self) {
        self.motions.starts_anew();
        for owned in self.holds() {
            owned.borrow_mut().played = Default::default();
        }
        self.sheets = Default::default();
        self.leaving = None;
        self.page_motion = None;
        self.finger = None;
    }

    /// Asked as it is drawn and as a frame lands in it. gpui lets go of the drawing of a tree it no
    /// longer draws, as of a pane behind another tab, and with it goes what its owners there knew
    /// they had played: what stood in the tree all along would seem to have just come and play its
    /// `enter` anew, so the next drawing is as the first one. What is still held stands, as a
    /// picture's fade does, and a covered window keeps all of its drawings.
    pub(super) fn forgets_what_went_with_its_drawing(&mut self) {
        let held = self.drawing.as_ref();
        if held.is_some_and(|held| !held.is_upgradable()) {
            self.motions.starts_anew();
        }
    }

    pub(super) fn carries(&self, name: &str) -> bool {
        let moving = self.page_motion.as_ref();
        moving.is_some_and(|moving| moving.carries.contains(name))
    }

    /// Whether a page change (or a page sliding back) is moving.
    #[cfg(any(test, feature = "test-support"))]
    pub fn page_moving(&self) -> bool {
        self.page_motion.is_some()
    }

    /// How fast the page change under way started, its whole way per
    /// second.
    #[cfg(test)]
    pub(super) fn page_velocity(&self) -> Option<f32> {
        self.page_motion.as_ref().map(|moving| moving.velocity)
    }

    /// The tree the page going is drawn in, while it moves.
    #[cfg(test)]
    pub(super) fn leaving_page(&self) -> Option<Entity<ViewTree>> {
        self.page_motion
            .as_ref()
            .map(|moving| moving.leaving.clone())
    }

    /// Where the edge swipe holds the page on top: how far off, and
    /// whether let go as a Back waiting for the view's answer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn page_finger(&self) -> Option<(f32, bool)> {
        (self.finger.as_ref()).map(|finger| (finger.progress, finger.let_go.is_some()))
    }
}
