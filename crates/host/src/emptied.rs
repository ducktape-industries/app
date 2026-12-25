//! The notification list as a person empties it, in both shells: its rows go from the top down,
//! the network's duck comes up in their place with two lines after it, and nods once. The times,
//! curves and distances are the approved drawing's (task 1947).

use crate::a11y;
use crate::locale::{Tongue, Words};
use crate::motion::{self, Curve, Motion, Part, Tween};
use crate::runtime::notify::Entry;
use crate::session::Cleared;
use design::duck::{self, Look, Nod};
use gpui_kit::{
    App, Corners, Div, Hsla, InteractiveElement as _, IntoElement, ListState, PaintPose,
    ParentElement as _, Pixels, RenderImage, Stateful, Styled, Window, canvas, div, list, point,
    px,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

const EVENLY: [f32; 4] = [0., 0., 1., 1.];
const WORDS_RISE: [f32; 4] = [0.05, 0.7, 0.1, 1.];
const NODS: [f32; 4] = [0.3, 0., 0.2, 1.];

const WHOLE: Motion = Motion {
    duration: ms(1700),
    curve: Curve::Bezier(EVENLY),
    slides: true,
};
const ROW: Part = Part::of(0, 180, EVENLY);
const ROW_AFTER_ROW: Duration = ms(40);
const LAST_ROW: usize = 8;
const ROWS_GONE: Duration = ms(40 * LAST_ROW as u64 + 180);
const ROW_LIFTS: f32 = 10.;
const DUCK: Part = Part::of(120, 420, [0.05, 0.8, 0.1, 1.]);
const DUCK_FROM: f32 = 18.;
const LINES: [Part; 2] = [
    Part::of(260, 250, WORDS_RISE),
    Part::of(370, 250, WORDS_RISE),
];
const LINE_FROM: f32 = 6.;
const DOWN: Part = Part::of(900, 260, NODS);
const UP: Part = Part::of(1360, 340, NODS);

const LOWEST: Nod = Nod {
    turns: 7. / 360.,
    neck: [0.5, 0.94],
    sinks: 0.04,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment(Duration);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    below: f32,
    shown: f32,
}

impl Step {
    fn arriving(from: f32, arrived: f32) -> Self {
        Self {
            below: from * (1. - arrived),
            shown: arrived,
        }
    }

    fn on<E: Styled>(self, element: E) -> E {
        element.relative().top(px(self.below)).opacity(self.shown)
    }
}

impl Moment {
    pub const STILL: Self = Self(WHOLE.duration);

    fn row(self, nth: usize) -> Step {
        let after = ROW_AFTER_ROW * nth.min(LAST_ROW) as u32;
        let gone = Part { after, ..ROW }.at(self.0);
        Step {
            below: -ROW_LIFTS * gone,
            shown: 1. - gone,
        }
    }

    fn duck(self) -> Step {
        Step::arriving(DUCK_FROM, DUCK.at(self.0))
    }

    fn lines(self) -> [Step; 2] {
        LINES.map(|line| Step::arriving(LINE_FROM, line.at(self.0)))
    }

    fn nod(self) -> f32 {
        DOWN.at(self.0) - UP.at(self.0)
    }
}

#[derive(Clone)]
pub struct Emptied {
    rows: Rc<[Arc<Entry>]>,
    list: ListState,
    height: Pixels,
    playing: Option<Tween>,
}

impl Emptied {
    pub fn of(
        Cleared(rows): &Cleared,
        shown: impl Iterator<Item = u64>,
        list: &ListState,
        animations: bool,
        cx: &App,
    ) -> Option<Self> {
        let all = !rows.is_empty() && rows.iter().map(|row| row.id).eq(shown);
        let plays = animations && !motion::reduced(cx);
        all.then(|| Self {
            rows: rows.as_slice().into(),
            list: list.clone(),
            height: list.viewport_bounds().size.height,
            playing: plays.then(|| Tween::start(WHOLE, cx)),
        })
    }

    pub fn height(&self) -> Pixels {
        self.height
    }

    pub fn moment(&self, window: &Window, cx: &App) -> Moment {
        let whole = self.playing.map_or(1., |playing| playing.frame(window, cx));
        Moment(WHOLE.duration.mul_f64(whole.into()))
    }

    pub fn leaving(
        &self,
        moment: Moment,
        row: impl Fn(&[Arc<Entry>], usize, &mut App) -> Div + 'static,
    ) -> Option<Stateful<Div>> {
        if moment.0 >= ROWS_GONE {
            return None;
        }
        let rows = self.rows.clone();
        let first = self.list.logical_scroll_top().item_ix;
        let leaving = list(self.list.clone(), move |ix, _, cx| {
            let step = moment.row(ix.saturating_sub(first));
            step.on(row(&rows, ix, cx)).into_any_element()
        });
        let over = div().id("emptied/leaving").absolute().inset_0();
        Some(a11y::leaving(over).child(leaving.size_full()))
    }
}

pub fn words(t: Tongue) -> [Words; 2] {
    [
        t.says("No new notifications", "새 알림이 없어요"),
        t.says("I\u{2019}ll be here.", "전 여기 있을게요."),
    ]
}

pub fn quiet(across: Pixels, ground: Hsla, lines: [Div; 2], moment: Moment) -> Div {
    let duck = div()
        .size(across)
        .flex_none()
        .rounded_full()
        .bg(ground)
        .child(duck(across, moment.nod()));
    let words = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .text_center()
        .children((moment.lines().into_iter().zip(lines)).map(|(step, line)| step.on(line)));
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .child(moment.duck().on(duck))
        .child(words)
}

fn look(nod: f32) -> Look {
    match nod < 0.5 {
        true => Look::Awake,
        false => Look::Shut,
    }
}

fn duck(across: Pixels, nod: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let Some(picture) = picture(look(nod), across, window, cx) else {
                return;
            };
            let scale = window.scale_factor();
            let [right, down] = LOWEST.neck.map(|at| across * at);
            let neck = (bounds.origin + point(right, down)).scale(scale);
            let sinks = f32::from(across) * scale * LOWEST.sinks * nod;
            let nodding = PaintPose::about(neck, [0., sinks], 1., LOWEST.turns * nod);
            window.with_element_transform(nodding.transformation, |window| {
                let _ = window.paint_image(bounds, bounds, Corners::default(), picture, false);
            });
        },
    )
    .size(across)
}

#[derive(Default)]
struct Pictures(HashMap<(Look, u32), Option<Arc<RenderImage>>>);

impl gpui_kit::Global for Pictures {}

fn picture(look: Look, across: Pixels, window: &Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    let side = (f32::from(across) * window.scale_factor()).ceil() as u32;
    let Pictures(kept) = cx.default_global();
    kept.entry((look, side))
        .or_insert_with(|| crate::render::decode_square(duck::picture(look), side).map(Arc::new))
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> Moment {
        Moment(ms(millis))
    }

    #[test]
    fn it_nods_once_and_opens_its_eyes_again() {
        let nods: Vec<f32> = (0..=170).map(|tenth| at(tenth * 10).nod()).collect();
        let lowest = nods.iter().position(|nod| *nod == 1.).expect("it nods");
        assert!(nods[..=lowest].is_sorted(), "{nods:?}");
        assert!(nods[lowest..].is_sorted_by(|a, b| a >= b), "{nods:?}");
        let mut looks: Vec<Look> = nods.into_iter().map(look).collect();
        looks.dedup();
        assert_eq!(looks, [Look::Awake, Look::Shut, Look::Awake]);
    }

    #[test]
    fn it_ends_on_what_an_empty_list_always_shows() {
        let placed = Step {
            below: 0.,
            shown: 1.,
        };
        assert_eq!(Moment::STILL.nod(), 0.);
        assert_eq!(Moment::STILL.duck(), placed);
        assert_eq!(Moment::STILL.lines(), [placed; 2]);
    }

    #[test]
    fn the_rows_go_from_the_top_and_are_gone_before_the_duck_stands() {
        let going = at(200);
        let shown = [0, 2, 4, 6].map(|row| going.row(row).shown);
        assert!(shown.is_sorted(), "{shown:?}");
        assert_eq!((shown[0], shown[3]), (0., 1.), "{shown:?}");
        assert_eq!(Moment(ROWS_GONE).row(400).shown, 0.);
        assert!(ROWS_GONE < DUCK.over());
    }
}
