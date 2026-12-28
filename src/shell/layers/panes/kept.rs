//! What stood in a pane's place, kept over the pane until that has come (`Seat::has_come`): nothing white or half
//! drawn is seen between them. The strip turns with the screen, or ahead of it once that is a wait. What is kept is
//! the last frame's drawing, which no press, key or reader meets: on the strip they meet the pane that came.
use super::{PaneView, Strip};
use crate::ui::layout::Frame;
use ducktape_host::motion::{self, Tween};
use ducktape_host::render::passed_by_tab;
use gpui_kit::*;
use std::collections::HashMap;

const BARE: &str = "bare";
const STANDS_BARE: &str = "stands-bare";

fn over_the_page() -> Div {
    div().absolute().inset_0()
}

pub(super) fn meets_the_press() -> Div {
    over_the_page().occlude()
}

pub(super) fn unseen_over_what_stood(strip: AnyElement, stood: Entity<Strip>) -> AnyElement {
    let picture = crate::a11y::leaving(over_the_page().id("stood"))
        .overflow_hidden()
        .child(AnyView::from(stood).cached(StyleRefinement::default().size_full()));
    div()
        .relative()
        .flex_shrink_0()
        .child(passed_by_tab(
            crate::a11y::never_inspected(picture).into_any_element(),
        ))
        .child(div().occlude().opacity(0.).child(strip))
        .into_any_element()
}

pub(super) fn bare_desk(desk: impl IntoElement) -> Stateful<Div> {
    over_the_page()
        .id(STANDS_BARE)
        .child(div().id(BARE).size_full().child(desk))
}

/// A pane, and where a frame draws it.
#[derive(Clone)]
pub(super) struct Place {
    pub(super) instance: u64,
    pub(super) frame: Option<Frame>,
    pub(super) view: Entity<PaneView>,
}

impl Place {
    fn id(&self) -> ElementId {
        ("stands", self.instance).into()
    }

    pub(super) fn element(&self) -> AnyElement {
        over_the_page()
            .id(self.id())
            .child(self.view.clone())
            .into_any_element()
    }
}

/// What may stand in a place before a pane comes there.
#[derive(Clone)]
enum Stood {
    BareDesk,
    Pane(Place),
}

impl Stood {
    fn stands_elsewhere(&self, panes: &[Place], cx: &App) -> bool {
        match self {
            Self::BareDesk => false,
            Self::Pane(stood) => {
                panes.iter().any(|pane| pane.instance == stood.instance)
                    || stood.view.read(cx).went_to_another_window(cx)
            }
        }
    }
}

/// What stood in a place, for as long as it stays there and as its strip does.
struct Keeps {
    stood: Stood,
    strip_stays: Tween,
    stays: Tween,
    clock: AnimationClock,
}

impl Keeps {
    fn asked(stood: Stood, window: &Window, cx: &App) -> Self {
        let stays_for = |motion| Tween::start(motion, cx).as_asked(window, cx);
        let stays = stays_for(motion::LONGEST_KEPT);
        Self {
            stood,
            strip_stays: stays_for(motion::UNTIL_A_WAIT),
            stays,
            clock: AnimationClock::begun(stays.started),
        }
    }

    fn passes_to_the_next(self, window: &Window, cx: &App) -> Self {
        Self {
            strip_stays: self.strip_stays,
            ..Self::asked(self.stood, window, cx)
        }
    }

    fn strip_stands(&self, cx: &App) -> bool {
        !self.strip_stays.done(motion::now(cx))
    }

    // At the ids it stood at, by which gpui has its drawing still: at others its views would render again.
    fn element(&self, id_it_stood_at: impl Into<ElementId>, drawn: impl IntoElement) -> AnyElement {
        let its_strip_turns = self.strip_stays.started + self.strip_stays.motion.duration;
        let its_strip = its_strip_turns.saturating_duration_since(self.stays.started);
        let the_rest = self.stays.motion.duration.saturating_sub(its_strip);
        let legs = [its_strip, the_rest]
            .into_iter()
            .filter(|leg| !leg.is_zero());
        let draws_again_after = |leg| Animation::new(leg).with_steps(1).essential();
        let drawn = over_the_page()
            .child(drawn)
            .with_animations(
                id_it_stood_at,
                legs.map(draws_again_after).collect(),
                |drawn, _, _| drawn,
            )
            .on_clock(&self.clock);
        passed_by_tab(drawn.into_any_element())
    }
}

/// What the last frame drew.
#[derive(Default)]
enum Last {
    #[default]
    Nothing,
    BareDesk,
    Panes(Vec<Place>),
}

/// What is kept in a window, by the pane it is kept over.
#[derive(Default)]
pub(super) struct Kept {
    last: Last,
    over: HashMap<u64, Keeps>,
}

impl Kept {
    pub(super) fn draws_the_bare_desk(&mut self) {
        self.last = Last::BareDesk;
        self.over.clear();
    }

    pub(super) fn draws(
        &mut self,
        panes: &[Place],
        desk_stood_bare: bool,
        window: &Window,
        cx: &App,
    ) {
        let now = motion::now(cx);
        let mut kept = std::mem::take(&mut self.over);
        kept.retain(|_, keeps| !keeps.stays.done(now));
        let last = std::mem::replace(&mut self.last, Last::Panes(panes.to_vec()));
        for pane in panes {
            if pane.view.read(cx).has_come(cx) {
                continue;
            }
            let keeps = match &last {
                Last::Nothing => None,
                Last::BareDesk => (desk_stood_bare && panes.len() == 1)
                    .then(|| Keeps::asked(Stood::BareDesk, window, cx)),
                Last::Panes(last) => {
                    let there = last.iter().find(|there| there.frame == pane.frame);
                    there.and_then(|there| {
                        let over_it = kept.remove(&there.instance);
                        if there.instance == pane.instance {
                            return over_it;
                        }
                        Some(match over_it {
                            Some(over_one_passed_by) => {
                                over_one_passed_by.passes_to_the_next(window, cx)
                            }
                            None => Keeps::asked(Stood::Pane(there.clone()), window, cx),
                        })
                    })
                }
            };
            let keeps = keeps.filter(|keeps| !keeps.stood.stands_elsewhere(panes, cx));
            self.over.extend(keeps.map(|keeps| (pane.instance, keeps)));
        }
    }

    pub(super) fn pane_that_stood(&self, where_comes: u64) -> Option<AnyElement> {
        let keeps = self.over.get(&where_comes)?;
        match &keeps.stood {
            Stood::Pane(place) => Some(keeps.element(place.id(), place.view.clone())),
            Stood::BareDesk => None,
        }
    }

    pub(super) fn strip_that_stood(&self, where_comes: u64, cx: &App) -> Option<Entity<Strip>> {
        let keeps = self.over.get(&where_comes)?;
        match &keeps.stood {
            Stood::Pane(place) if keeps.strip_stands(cx) => Some(place.view.read(cx).strip.clone()),
            Stood::Pane(_) | Stood::BareDesk => None,
        }
    }

    pub(super) fn desk_that_stood(
        &self,
        desk: impl IntoElement,
        strip_that_comes: f32,
        ground: Hsla,
        cx: &App,
    ) -> Option<AnyElement> {
        let mut kept = self.over.values();
        let keeps = kept.find(|keeps| matches!(keeps.stood, Stood::BareDesk))?;
        let above = match keeps.strip_stands(cx) {
            true => 0.,
            false => strip_that_comes,
        };
        let desk = crate::a11y::leaving(div().id(BARE)).size_full().child(desk);
        let where_it_stood = over_the_page()
            .top(px(-above))
            .child(keeps.element(STANDS_BARE, desk));
        let what_is_kept = over_the_page()
            .top(px(above))
            .overflow_hidden()
            .bg(ground)
            .child(where_it_stood)
            .child(meets_the_press().top(px(strip_that_comes - above)));
        Some(what_is_kept.into_any_element())
    }
}

#[cfg(test)]
mod tests;
