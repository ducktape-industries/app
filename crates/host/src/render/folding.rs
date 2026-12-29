//! A node whose height eases when what it holds changes (`wire::Motion::height`): it stands in a
//! frame of the height reached so far, which cuts what is past it, and one that empties shows
//! what it held until it has closed, or nothing at once where its height takes no time.
use super::boundary::Lowering;
use super::moving::{along_after, easing};
use super::*;
use gpui_kit::{
    AnyElement, Bounds, Display, DrawnBounds, LayoutId, Length, Pixels, Refineable as _, Style,
    StyleRefinement, Window, px,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

type Heights = Rc<RefCell<HashMap<AuthoredPath, Height>>>;

const ALIKE: Pixels = px(0.5);

/// The heights of one tree, each by its node, how many were found on their way, and the moments, by
/// the clock of the draws, one goes on from: the last that is past, and each still to come.
#[derive(Clone, Default)]
pub(super) struct Folds {
    pub(super) heights: Heights,
    under_way: Rc<Cell<u64>>,
    goes_on: Rc<RefCell<BTreeSet<Duration>>>,
    /// The last draw, by its clock, that had one at another height than the draw before.
    stepped: Rc<Cell<Option<Duration>>>,
}

#[derive(Clone, Copy)]
pub(super) struct Height {
    /// The frame it was drawn in, which tells how wide the last one had it.
    frame: DrawnBounds,
    from: Pixels,
    rests: Pixels,
    since: Duration,
    drawn: Pixels,
    carried: bool,
}

pub(super) struct Former {
    pub(super) copied: super::copies::Copied,
    styles: super::DrawnStyles,
    closed: Rc<Cell<bool>>,
}

pub(super) struct Fold {
    at: AuthoredPath,
    folds: Folds,
    timing: wire::Timing,
    pub(super) opens: bool,
    pub(super) empty: bool,
    pub(super) closes: Option<Rc<Cell<bool>>>,
    pub(super) is_first_drawn: bool,
    pub(super) over: Option<AnyElement>,
    asked: Option<Pixels>,
    frame: Style,
    held: Option<LayoutId>,
    before: u64,
    carried: bool,
}

fn apart(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() > ALIKE
}

impl Folds {
    /// Whether a height took a step in this draw, which moves what stands round it along with it.
    pub(super) fn step_in(&self, window: &Window) -> bool {
        self.stepped.get() == Some(window.draw_clock())
    }

    fn one_goes_on_from(&self, moment: Duration, now: Duration) {
        let mut moments = self.goes_on.borrow_mut();
        let last = moments.range(..now).next_back().copied();
        *moments = moments.split_off(&last.unwrap_or_default());
        moments.insert(moment);
    }

    pub(super) fn went_on_since(&self, then: Duration, now: Duration) -> bool {
        let moments = self.goes_on.borrow();
        let next = moments.range(then..).next();
        next.is_some_and(|moment| *moment < now)
    }
}

impl Former {
    pub(super) fn new(
        node: &wire::Node,
        path: &AuthoredPath,
        styles: super::DrawnStyles,
        typed: &super::copies::Typed,
        goes_on: &impl Fn(&String) -> bool,
    ) -> Self {
        let mut node = node.clone();
        (node.children_mut().iter_mut()).for_each(|child| super::moving::inert(child, goes_on));
        Self {
            copied: super::copies::Copied::of(node, path, typed),
            styles,
            closed: Rc::default(),
        }
    }

    pub(super) fn closing(&self) -> Rc<Cell<bool>> {
        self.closed.clone()
    }

    pub(super) fn has_closed(&self) -> bool {
        self.closed.get()
    }
}

impl Height {
    fn rested(frame: DrawnBounds, rests: Pixels, now: Duration) -> Self {
        Self {
            frame,
            from: rests,
            rests,
            since: now,
            drawn: rests,
            carried: false,
        }
    }

    fn at(&self, now: Duration, timing: &wire::Timing) -> Pixels {
        let t = along_after(timing, now.saturating_sub(self.since));
        let reached = self.from + (self.rests - self.from) * easing(&timing.curve)(t);
        match t >= 1. {
            true => self.rests,
            false => reached.max(px(0.)),
        }
    }
}

impl Fold {
    pub(super) fn new(at: AuthoredPath, folds: Folds, timing: wire::Timing) -> Self {
        Self {
            at,
            folds,
            timing,
            opens: false,
            empty: false,
            closes: None,
            is_first_drawn: false,
            over: None,
            asked: None,
            frame: Style::default(),
            held: None,
            before: 0,
            carried: false,
        }
    }

    pub(super) fn takes(&mut self, held: &mut StyleRefinement) {
        self.before = self.folds.under_way.get();
        let mut frame = StyleRefinement {
            display: held.display.filter(|display| *display == Display::None),
            position: held.position.take(),
            inset: std::mem::take(&mut held.inset),
            margin: std::mem::take(&mut held.margin),
            align_self: held.align_self.take(),
            flex_basis: held.flex_basis.take(),
            flex_grow: held.flex_grow.take(),
            flex_shrink: held.flex_shrink.take(),
            ..Default::default()
        };
        frame.size.width = held.size.width.take();
        frame.min_size.width = held.min_size.width.take();
        frame.max_size.width = held.max_size.width.take();
        self.frame.refine(&frame);
    }

    /// Whether its height eases to the one that what it holds has.
    pub(super) fn takes_time(&self) -> bool {
        self.timing.duration_ms > 0
    }

    fn goes_on(&self, height: &Height, now: Duration) {
        let waits = Duration::from_millis(self.timing.delay_ms.into());
        let sets_out = height.since + waits;
        self.folds.one_goes_on_from(sets_out.max(now), now);
    }

    pub(super) fn holds(&mut self, held: LayoutId, window: &Window) -> Style {
        self.held = Some(held);
        self.carried = self.folds.under_way.get() != self.before;
        let now = window.draw_clock();
        let height = self.folds.heights.borrow().get(&self.at).copied();
        let height = height.filter(|_| !self.is_first_drawn);
        let was_carried = height.is_some_and(|height| height.carried);
        let goes_along = self.carried || was_carried || !self.takes_time();
        let is_what_it_draws = goes_along && !self.empty;
        self.asked = match height {
            Some(_) if is_what_it_draws => None,
            Some(height) => Some(height.at(now, &self.timing)),
            None => (self.opens || self.empty).then_some(px(0.)),
        };
        let is_on_its_way = |height: &Height| self.asked.is_some_and(|asked| asked != height.rests);
        if let Some(height) = height.filter(is_on_its_way) {
            self.goes_on(&height, now);
        }
        let rests = height.map(|height| height.rests);
        let rests = rests.or(self.empty.then_some(px(0.)));
        let moves = |asked: Pixels| rests != Some(asked);
        if self.asked.is_some_and(moves) {
            let under_way = &self.folds.under_way;
            under_way.set(under_way.get() + 1);
        }
        let drawn = height.map(|height| height.drawn);
        let is_another = |asked: Pixels| drawn.is_some_and(|drawn| drawn != asked);
        if self.asked.is_some_and(is_another) {
            self.folds.stepped.set(Some(now));
        }
        let mut frame = std::mem::take(&mut self.frame);
        frame.size.height = self.asked.map_or(Length::Auto, Into::into);
        frame
    }

    pub(super) fn cut(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) -> Option<Bounds<Pixels>> {
        let own = window.layout_bounds(self.held?).size.height;
        let rests = match self.empty {
            true => px(0.),
            false => own,
        };
        let now = window.draw_clock();
        let (frame, width) = (window.drawn_bounds(bounds), bounds.size.width);
        let rested = Height {
            carried: self.carried,
            ..Height::rested(frame, rests, now)
        };
        let was_shut = |was: &Height| was.rests == px(0.);
        let had_another_width = |was: &Height| was.frame.was(window).size.width != width;
        let is_laid_anew = |was: &Height| had_another_width(was) && !self.empty && !was_shut(was);
        let next = |was: Option<Height>| match was {
            None if self.opens => Height {
                from: px(0.),
                ..rested
            },
            None => rested,
            Some(_) if self.asked.is_none() => rested,
            Some(was) if !apart(was.rests, rests) => Height { frame, ..was },
            Some(was) if is_laid_anew(&was) => rested,
            Some(was) => Height {
                from: was.at(now, &self.timing),
                ..rested
            },
        };
        let mut heights = self.folds.heights.borrow_mut();
        let drawn = self.asked.unwrap_or(own);
        let height = Height {
            drawn,
            ..next(heights.get(&self.at).copied())
        };
        heights.insert(self.at.clone(), height);
        let arrived = drawn == height.rests;
        if !arrived {
            self.goes_on(&height, now);
        }
        let drops = |closed: &Rc<Cell<bool>>| !closed.replace(true);
        let draws_again = !arrived || self.closes.as_ref().is_some_and(drops);
        if draws_again {
            window.request_animation_frame();
        }
        apart(own, bounds.size.height).then_some(bounds)
    }
}

impl ViewTree {
    pub(super) fn held_before(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rests = self.lowering == Lowering::Measured || crate::motion::reduced(cx);
        if rests {
            return Vec::new();
        }
        let path = self.authored_path.clone();
        let former = self.motions.formers.remove(&path);
        let Some(mut former) = former.filter(|_| self.was_drawn(&path)) else {
            return Vec::new();
        };
        std::mem::swap(&mut self.styles, &mut former.styles);
        let draws_ghosts = std::mem::replace(&mut self.motions.draws_ghosts, true);
        let children = self.lowering(Lowering::Whole, |this| {
            this.drawing_a_copy(&former.copied, |this| {
                let held = former.copied.root().children().iter();
                held.map(|child| this.node(child, window, cx)).collect()
            })
        });
        self.motions.draws_ghosts = draws_ghosts;
        std::mem::swap(&mut self.styles, &mut former.styles);
        self.motions.formers.insert(path, former);
        children
    }
}
