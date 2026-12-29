//! A figure in characters (`figure.rs`), held: it moves on its own and becomes each figure its owner gives it in turn, a drag turns
//! it by hand and a release flings it on, and a frame of it draws nothing of the screen it stands in (`Window::moves`). With motion
//! off, by the switch or the system, it stands as the last of them and only turns by hand; under a dialog it stands where it was.

use rt::time::Instant;
use std::time::Duration;

use ducktape_host::motion::Curve;
use ducktape_host::render::tape_colour;
use gpui_kit::*;

use super::WindowKey;
use super::figure::{self, Cell, Figure, Stance};

/// A drag's turn, radians a pixel.
const DRAG: f32 = 0.012;
/// A fling slows to a third in this long, seconds.
const COAST: f32 = 0.9;
/// After the pointer lets go, its own tumble comes back over these
/// seconds (from, to).
const RESUME: (f32, f32) = (0.8, 2.2);
/// The fastest a fling spins, radians a second.
const FLING_MAX: f32 = 8.;
/// The most one tick moves it: a wake later than this (a window hidden,
/// never drawn) picks up where it was instead of jumping on.
const LONGEST_TICK: Duration = Duration::from_millis(100);
const BECOMES: Duration = Duration::from_millis(750);
const ON_ITS_WAY: Curve = Curve::Bezier([0.55, 0., 0.2, 1.]);
const STANDS: Duration = Duration::from_millis(1050);

/// It went on to another of its figures ([`Spin::at`]).
pub(super) struct WentOn;

impl EventEmitter<WentOn> for Spin {}

pub(super) struct Spin {
    figures: Vec<Figure>,
    at: usize,
    now: Stance,
    came_from: Option<Stance>,
    /// The app's motion switch.
    switch: bool,
    moving: bool,
    covered: bool,
    window: Option<WindowKey>,
    ink: Hsla,
    /// The spin a release gave it, radians a second about x and y.
    fling: [f32; 2],
    /// Where the pointer held it last, and when.
    drag: Option<(Point<Pixels>, Instant)>,
    /// When the pointer last let go: its own tumble waits a moment.
    touched: Option<Instant>,
    /// Frames drawn since it began.
    ticks: u64,
    /// When its last tick ran, while it keeps moving.
    last_tick: Option<Instant>,
    /// The ramp, shaped on the first render.
    glyphs: Option<Glyphs>,
    /// When it last drew, for `figure.interval`; kept only with perf on.
    last_drawn: Option<Instant>,
    /// The figure its last render drew: a test tells a write the frame
    /// showed from one it did not (a cached figure written mid-draw).
    #[cfg(test)]
    drawn: Option<Figure>,
}

fn smoothstep((from, to): (f32, f32), x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The switch on, and the system not asking for less motion. Never written
/// back into `reduce_motion`: gpui-base stops following the OS once the
/// app has set it.
fn moving(switch: bool, cx: &App) -> bool {
    switch && !cx.reduce_motion()
}

impl Spin {
    pub(super) fn new(figure: Figure, switch: bool, ink: Hsla, cx: &App) -> Self {
        Self {
            figures: vec![figure],
            at: 0,
            now: Stance::of(figure),
            came_from: None,
            switch,
            moving: moving(switch, cx),
            covered: false,
            window: None,
            ink,
            fling: [0., 0.],
            drag: None,
            touched: None,
            ticks: 0,
            last_tick: None,
            glyphs: None,
            last_drawn: None,
            #[cfg(test)]
            drawn: None,
        }
    }

    pub(super) fn in_window(mut self, window: WindowKey, covered: bool) -> Self {
        self.window = Some(window);
        self.covered = covered;
        self
    }

    /// What it shows, as its owner has it: the figure, the motion switch,
    /// whether a dialog covers it and the ink. Written from the owner's observers, never from a draw
    /// (a write there reaches a cached figure only on its next frame), and
    /// compared: an equal write draws nothing.
    pub(super) fn set(
        &mut self,
        figures: Vec<Figure>,
        switch: bool,
        covered: bool,
        ink: Hsla,
        cx: &mut Context<Self>,
    ) {
        let was = (self.switch, self.moving, self.covered, self.ink);
        let now = (switch, moving(switch, cx), covered, ink);
        if (was, &self.figures) == (now, &figures) {
            return;
        }
        (self.switch, self.moving, self.covered, self.ink) = now;
        let stood = self.at;
        let same = self.figures.iter().zip(&figures);
        let same = same.take_while(|(was, now)| was == now).count();
        self.figures = figures;
        self.stand_as(self.at.min(same.saturating_sub(1)));
        self.said(stood, cx);
        cx.notify();
    }

    pub(super) fn figures(&self) -> &[Figure] {
        &self.figures
    }

    pub(super) fn at(&self) -> usize {
        self.at
    }

    fn stand_as(&mut self, at: usize) {
        self.at = match self.moving {
            true => at,
            false => self.figures.len() - 1,
        };
        let figure = self.figures[self.at];
        if self.now.figure != figure {
            self.become_next(figure);
        }
        if !self.moving {
            self.came_from = None;
        }
    }

    fn become_next(&mut self, figure: Figure) {
        self.came_from = Some(std::mem::replace(&mut self.now, Stance::of(figure)));
        self.fling = [0., 0.];
        self.touched = None;
    }

    fn said(&self, stood: usize, cx: &mut Context<Self>) {
        if self.at != stood {
            cx.emit(WentOn);
        }
    }

    /// The figure its last render drew.
    #[cfg(test)]
    pub(super) fn drawn(&self) -> Option<Figure> {
        self.drawn
    }

    /// Where its own motion is, in seconds.
    #[cfg(test)]
    fn t(&self) -> f32 {
        self.now.clock.as_secs_f32()
    }

    /// Something still moves it: its own tumble, or a fling coasting.
    fn alive(&self) -> bool {
        let turning = self.moving || self.fling.iter().any(|v| v.abs() > 0.02);
        turning && self.drag.is_none() && !self.covered
    }

    /// `step` on: its own tumble (faded in after a release) and what is
    /// left of a fling.
    fn tick(&mut self, step: Duration) {
        let dt = step.as_secs_f32();
        self.ticks += 1;
        let own = match self.moving {
            true => self.touched.map_or(1., |touched| {
                smoothstep(RESUME, touched.elapsed().as_secs_f32())
            }),
            false => 0.,
        };
        if self.moving {
            self.now.clock += step;
        }
        self.now.turns_on(dt, self.fling, own);
        if let Some(was) = &mut self.came_from {
            was.clock += step;
            was.turns_on(dt, [0., 0.], 1.);
        }
        let keep = (-dt / COAST).exp();
        self.fling = self.fling.map(|v| v * keep);
        if self.now.clock >= BECOMES {
            self.came_from = None;
        }
        let next = self.figures.get(self.at + 1).copied();
        if let Some(next) = next.filter(|_| self.now.clock >= STANDS) {
            self.at += 1;
            self.become_next(next);
        }
    }

    fn wake(&mut self, now: Instant) {
        if let Some(last) = self.last_tick.replace(now) {
            self.tick((now - last).min(LONGEST_TICK));
        }
    }

    /// The pointer took hold of it at `at`.
    fn press(&mut self, at: Point<Pixels>, now: Instant) {
        self.drag = Some((at, now));
        self.fling = [0., 0.];
    }

    /// The pointer, held, moved to `at`: the side it pulls comes with it.
    fn pull(&mut self, at: Point<Pixels>, now: Instant) {
        let Some((from, then)) = self.drag else {
            return;
        };
        let (dx, dy) = (f32::from(at.x - from.x), f32::from(at.y - from.y));
        let (about_x, about_y) = (dy * DRAG, -dx * DRAG);
        let by_hand = figure::rotation(about_x, about_y, 0.);
        self.now.turn = self.now.turn.then(by_hand);
        // how fast it was turning, for the fling a release gives
        let dt = now.duration_since(then).as_secs_f32().max(0.004);
        let fresh = [about_x / dt, about_y / dt];
        self.fling = [0, 1].map(|i| 0.5 * self.fling[i] + 0.5 * fresh[i]);
        self.drag = Some((at, now));
    }

    /// The pointer let go: it flies on with the drag's last speed, unless
    /// it had stopped moving before the release.
    fn release(&mut self, now: Instant) {
        if let Some((_, then)) = self.drag.take() {
            if now.duration_since(then).as_secs_f32() > 0.1 {
                self.fling = [0., 0.];
            }
            self.fling = self.fling.map(|v| v.clamp(-FLING_MAX, FLING_MAX));
            self.touched = Some(now);
        }
    }

    fn goes_on(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        self.moving = moving(self.switch, cx);
        let stood = self.at;
        self.stand_as(stood);
        let goes_on = window.is_window_active() && self.alive();
        match goes_on {
            true => self.wake(cx.background_executor().now()),
            false => self.last_tick = None,
        }
        self.said(stood, cx);
        goes_on
    }

    fn cells(&self) -> Vec<Cell> {
        let Some(was) = &self.came_from else {
            return self.now.cells();
        };
        let on = self.now.clock.div_duration_f32(BECOMES);
        self.now.cells_out_of(was, ON_ITS_WAY.at(on, BECOMES))
    }

    pub(super) fn shown(spin: &Entity<Self>) -> impl IntoElement + use<> {
        let room = StyleRefinement::default()
            .size_full()
            .max_w(px(DRAWN_WIDTH))
            .max_h(px(DRAWN_HEIGHT));
        AnyView::from(spin.clone()).cached(room)
    }
}

/// The ramp's glyphs, shaped once: nothing is shaped per frame.
#[derive(Clone, Copy)]
struct Glyphs {
    size: Pixels,
    /// Each ramp step's face (a fallback, if the mono face lacks it) and glyph.
    ids: [(FontId, GlyphId); figure::RAMP.len()],
    /// From a cell's top to the baseline, as a line of text puts it.
    baseline: Pixels,
}

impl Glyphs {
    fn shape(window: &Window) -> Self {
        // "===" is one glyph in the mono face; a drawing wants three
        let font = Font {
            features: FontFeatures::disable_ligatures(),
            ..font(super::theme::FAMILY_MONO)
        };
        let size = px(figure::GLYPH);
        let shaped = figure::RAMP.map(|glyph| {
            let text = SharedString::from(glyph.to_string());
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(text, size, &[run], None)
        });
        let at = &shaped[figure::RAMP.len() - 1];
        Self {
            ids: shaped.each_ref().map(|line| {
                line.runs
                    .first()
                    .and_then(|run| Some((run.font_id, run.glyphs.first()?.id)))
                    .unwrap_or((at.runs[0].font_id, GlyphId(0)))
            }),
            size,
            baseline: (px(figure::SIZE) - at.ascent - at.descent) / 2. + at.ascent,
        }
    }
}

const DRAWN_WIDTH: f32 = figure::COLS as f32 * figure::ADVANCE;
const DRAWN_HEIGHT: f32 = figure::ROWS as f32 * figure::SIZE;

/// The drawing in a room: scaled to fit it whole, in its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fitted {
    offset: Point<Pixels>,
    scale: f32,
}

fn fitted_into(room: Size<Pixels>) -> Fitted {
    let (width, height) = (f32::from(room.width), f32::from(room.height));
    let scale = (width / DRAWN_WIDTH).min(height / DRAWN_HEIGHT);
    Fitted {
        offset: point(
            px((width - DRAWN_WIDTH * scale) / 2.),
            px((height - DRAWN_HEIGHT * scale) / 2.),
        ),
        scale,
    }
}

fn stamps(cells: &[Cell], fitted: Fitted) -> Vec<(Point<Pixels>, Cell)> {
    cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.step > 0)
        .map(|(nth, &cell)| {
            let (col, row) = (nth % figure::COLS, nth / figure::COLS);
            (
                fitted.offset
                    + point(
                        px(col as f32 * figure::ADVANCE * fitted.scale),
                        px(row as f32 * figure::SIZE * fitted.scale),
                    ),
                cell,
            )
        })
        .collect()
}

impl Render for Spin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(window) = self.window {
            crate::perf::count(crate::perf::Key::Window(window), "renders.figure", 1);
        }
        let goes_on = self.goes_on(window, cx);
        let glyphs = *self.glyphs.get_or_insert_with(|| Glyphs::shape(window));
        let timed = crate::perf::time(crate::perf::Key::Shell, "figure.frame");
        if let Some(timed) = &timed {
            if let Some(last) = self.last_drawn {
                let between = timed.started().duration_since(last).as_micros() as u64;
                crate::perf::record(crate::perf::Key::Shell, "figure.interval", between);
            }
            self.last_drawn = Some(timed.started());
        }
        let cells = self.cells();
        #[cfg(test)]
        {
            self.drawn = Some(self.now.figure);
        }
        drop(timed);
        let (ink, tape) = (self.ink, tape_colour());
        let spin = cx.entity();
        let holding = self.drag.is_some();
        div()
            .relative()
            .size_full()
            .child(
                canvas(
                    |_, _, _| {},
                    // one layer, as a line of text paints: a thousand glyphs
                    // take one draw order, not one bounds-tree insert each
                    move |bounds, _, window, _| {
                        if goes_on {
                            window.moves(bounds, Moves::Smoothly);
                        }
                        let fitted = fitted_into(bounds.size);
                        let size = px(f32::from(glyphs.size) * fitted.scale);
                        let baseline = px(f32::from(glyphs.baseline) * fitted.scale);
                        window.paint_layer(|window| {
                            for (at, cell) in stamps(&cells, fitted) {
                                let (face, glyph) = glyphs.ids[cell.step as usize];
                                let ink = if cell.tape { tape } else { ink };
                                let origin = bounds.origin + at + point(px(0.), baseline);
                                // a glyph the atlas can't take is left out, not fatal
                                let _ = window.paint_glyph(origin, face, glyph, size, ink);
                            }
                        })
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .id("figure-grab")
                    .absolute()
                    .inset_0()
                    .cursor(match holding {
                        true => CursorStyle::ClosedHand,
                        false => CursorStyle::OpenHand,
                    })
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| listen(spin, bounds, window),
                        )
                        .size_full(),
                    ),
            )
    }
}

/// The pointer, window-wide: a press on the figure takes hold of it, a
/// move while held turns it, a release lets it fly. Window-wide so a fast
/// drag can't slip off it.
fn listen(spin: Entity<Spin>, bounds: Bounds<Pixels>, window: &mut Window) {
    let press = spin.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && bounds.contains(&event.position)
        {
            press.update(cx, |spin, cx| {
                spin.press(event.position, Instant::now());
                // the cursor closes its hand
                cx.notify();
            });
        }
    });
    let pull = spin.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            pull.update(cx, |spin, cx| {
                if spin.drag.is_some() {
                    spin.pull(event.position, Instant::now());
                    cx.notify();
                }
            });
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
            spin.update(cx, |spin, cx| {
                if spin.drag.is_some() {
                    spin.release(Instant::now());
                    cx.notify();
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Cell, DRAWN_HEIGHT, DRAWN_WIDTH, Figure, Fitted, LONGEST_TICK, STANDS, Spin, figure,
        fitted_into, stamps,
    };
    use gpui_kit::{AppContext as _, Hsla, point, px, size};
    use std::time::Duration;

    const FRAME: Duration = Duration::from_nanos(33_333_334);

    /// A figure with the motion switch `moving` in a window, the system
    /// asking for less motion when `reduce` (as the kit sets it from the
    /// OS), drawn `frames` times a tick apart: how many ticks it counted.
    fn play(moving: bool, reduce: bool, frames: u64, cx: &mut gpui_kit::TestAppContext) -> u64 {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_reduce_motion(reduce));
        let window = cx.open_window(size(px(400.), px(400.)), move |_, cx| {
            Spin::new(Figure::Roll, moving, Hsla::default(), cx)
        });
        let spin = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.update(ducktape_host::render::draw_frame);
        let ticks =
            |native: &mut gpui_kit::VisualTestContext| native.update(|_, cx| spin.read(cx).ticks);
        let drawn = ticks(&mut native);
        frame(&mut native, frames);
        ticks(&mut native) - drawn
    }

    fn frame(native: &mut gpui_kit::VisualTestContext, frames: u64) {
        for _ in 0..frames {
            after(native, FRAME);
        }
    }

    fn after(native: &mut gpui_kit::VisualTestContext, step: Duration) {
        native.executor().advance_clock(step);
        native.run_until_parked();
        native.update(|window, cx| window.simulate_motion(cx));
    }

    /// A moving figure in a window, woken `step` apart (a box that wakes
    /// on time, or a slow one) for `seconds`: where its own motion is
    /// (`t`) at the end of each second.
    fn timed(step: Duration, seconds: u32, cx: &mut gpui_kit::TestAppContext) -> Vec<f32> {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_reduce_motion(false));
        let window = cx.open_window(size(px(400.), px(400.)), |_, cx| {
            Spin::new(Figure::Roll, true, Hsla::default(), cx)
        });
        let spin = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.update(ducktape_host::render::draw_frame);
        let per_second = Duration::from_secs(1).div_duration_f32(step).round() as u32;
        (0..seconds)
            .map(|_| {
                for _ in 0..per_second {
                    after(&mut native, step);
                }
                native.update(|_, cx| spin.read(cx).t())
            })
            .collect()
    }

    fn at(x: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
        point(px(x), px(0.))
    }

    /// A drag turns it, and a release while still moving flings it on,
    /// slowing until it rests.
    #[gpui_kit::test]
    fn a_drag_turns_it_and_a_release_flings_it(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let mut spin = Spin::new(Figure::Roll, false, Hsla::default(), cx);
            let (before, now) = (spin.now.turn, rt::time::Instant::now());
            let ms = |n| now + std::time::Duration::from_millis(n);
            spin.press(at(0.), ms(0));
            spin.pull(at(40.), ms(40));
            assert_ne!(spin.now.turn, before, "the drag turned it");
            let held = spin.now.turn;
            spin.release(ms(50));
            assert!(
                spin.fling[1] < -1.,
                "a rightward drag flings it on: {:?}",
                spin.fling
            );
            assert!(spin.alive());
            spin.tick(FRAME);
            assert_ne!(spin.now.turn, held, "it flies on after the release");
            for _ in 0..300 {
                spin.tick(FRAME);
            }
            assert!(!spin.alive(), "with motion off, a fling comes to rest");
        });
    }

    fn given(figures: &[Figure], spin: &mut Spin, cx: &mut gpui_kit::Context<Spin>) {
        let switch = spin.switch;
        spin.set(figures.to_vec(), switch, false, Hsla::default(), cx);
    }

    #[gpui_kit::test]
    fn it_becomes_each_of_its_figures_in_turn(cx: &mut gpui_kit::TestAppContext) {
        use Figure::{Computer, Duck, Pond, Ring, Roll, Room};
        cx.update(|cx| cx.set_reduce_motion(false));
        let spin = cx.new(|cx| Spin::new(Roll, true, Hsla::default(), cx));
        let stands = |spin: &mut Spin| {
            let mut seen = vec![spin.now.figure];
            for _ in 0..(STANDS.div_duration_f32(FRAME).ceil() as usize) {
                spin.tick(FRAME);
                let came = spin.came_from.is_some() & spin.now.clock.is_zero();
                if came {
                    seen.push(spin.now.figure);
                }
            }
            (seen, spin.at(), spin.came_from.is_some())
        };
        spin.update(cx, |spin, cx| {
            given(&[Roll, Computer, Pond, Room, Room], spin, cx);
            assert_eq!(stands(spin), (vec![Roll, Computer], 1, true));
            assert_eq!(stands(spin), (vec![Computer, Pond], 2, true));
            given(&[Roll, Computer, Pond, Room, Room, Duck], spin, cx);
            assert_eq!(spin.at(), 2, "what came later moved it");
            assert_eq!(stands(spin), (vec![Pond, Room], 3, true));
            assert_eq!(stands(spin), (vec![Room, Room], 4, true));
            assert_eq!(stands(spin), (vec![Room, Duck], 5, true));
            assert_eq!(stands(spin), (vec![Duck], 5, false));
            given(&[Roll, Computer], spin, cx);
            assert_eq!((spin.at(), spin.now.figure), (1, Computer));
            given(&[Ring], spin, cx);
            assert_eq!((spin.at(), spin.now.figure), (0, Ring));
            assert!(spin.came_from.is_some(), "the last one was gone at once");
        });
    }

    #[gpui_kit::test]
    fn a_still_figure_is_the_last_at_once(cx: &mut gpui_kit::TestAppContext) {
        let founding = [Figure::Roll, Figure::Computer, Figure::Pond];
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_reduce_motion(false));
        let still = cx.new(|cx| Spin::new(Figure::Roll, false, Hsla::default(), cx));
        still.update(cx, |spin, cx| {
            given(&founding, spin, cx);
            assert_eq!((spin.at(), spin.now.figure), (2, Figure::Pond));
            assert!(spin.came_from.is_none() && !spin.alive());
        });
        let window = cx.open_window(size(px(400.), px(400.)), |_, cx| {
            Spin::new(Figure::Roll, true, Hsla::default(), cx)
        });
        let spin = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        native.update(|_, cx| spin.update(cx, |spin, cx| given(&founding, spin, cx)));
        native.run_until_parked();
        native.update(ducktape_host::render::draw_frame);
        frame(&mut native, 3);
        assert_eq!(native.update(|_, cx| spin.read(cx).at()), 0);
        native.update(|_, cx| cx.set_reduce_motion(true));
        frame(&mut native, 2);
        native.update(ducktape_host::render::draw_frame);
        let stands = native.update(|_, cx| (spin.read(cx).at(), spin.read(cx).drawn()));
        assert_eq!(stands, (2, Some(Figure::Pond)));
    }

    /// Held still before the release, it stays where it was put.
    #[gpui_kit::test]
    fn a_release_after_holding_still_does_not_fling(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let mut spin = Spin::new(Figure::Roll, false, Hsla::default(), cx);
            let now = rt::time::Instant::now();
            let ms = |n| now + std::time::Duration::from_millis(n);
            spin.press(at(0.), ms(0));
            spin.pull(at(30.), ms(20));
            spin.release(ms(500));
            assert_eq!(spin.fling, [0., 0.]);
            assert!(!spin.alive());
        });
    }

    /// It plays on for good: every tick is a frame, long past any loop.
    #[gpui_kit::test]
    fn a_moving_figure_never_stops(cx: &mut gpui_kit::TestAppContext) {
        assert_eq!(play(true, false, 600, cx), 600);
    }

    #[gpui_kit::test]
    fn a_figure_behind_another_window_holds_still(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_reduce_motion(false));
        let window = cx.open_window(size(px(400.), px(400.)), |_, cx| {
            Spin::new(Figure::Roll, true, Hsla::default(), cx)
        });
        let spin = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.update(ducktape_host::render::draw_frame);
        let ticks =
            |native: &mut gpui_kit::VisualTestContext| native.update(|_, cx| spin.read(cx).ticks);
        frame(&mut native, 10);
        native.deactivate_window();
        frame(&mut native, 1);
        let behind = ticks(&mut native);
        assert!(
            behind >= 10,
            "in front it ticked {behind} times in ten frames"
        );
        frame(&mut native, 30);
        assert_eq!(
            ticks(&mut native),
            behind,
            "behind another window it ticked"
        );
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        frame(&mut native, 30);
        let again = ticks(&mut native) - behind;
        assert!(
            again >= 29,
            "in front again it ticked {again} times in thirty frames"
        );
    }

    /// With motion off it holds still and asks for no frames.
    #[gpui_kit::test]
    fn a_still_figure_asks_for_no_frames(cx: &mut gpui_kit::TestAppContext) {
        assert_eq!(play(false, false, 30, cx), 0);
    }

    /// The system asking for less motion holds it still whatever the
    /// switch says (AX-122), from its first frame or from the tick after
    /// the system asks.
    #[gpui_kit::test]
    fn a_figure_holds_still_when_the_system_asks_for_less_motion(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        assert_eq!(play(true, true, 30, cx), 0);
        cx.update(|cx| cx.set_reduce_motion(false));
        let window = cx.open_window(size(px(400.), px(400.)), |_, cx| {
            Spin::new(Figure::Roll, true, Hsla::default(), cx)
        });
        let spin = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        native.update(ducktape_host::render::draw_frame);
        frame(&mut native, 10);
        native.update(|_, cx| cx.set_reduce_motion(true));
        let asked = native.update(|_, cx| spin.read(cx).ticks);
        frame(&mut native, 30);
        let ticks = native.update(|_, cx| spin.read(cx).ticks);
        assert!(asked >= 10 && ticks <= asked + 1, "{asked} then {ticks}");
    }

    /// Its own motion keeps time, not count: woken on time, at 1 s and
    /// 2 s it is where a frame a tick put it (30 and 60 frames); woken
    /// late (a slow box, every 50 ms) it is there too, not behind.
    #[gpui_kit::test]
    fn its_motion_keeps_time_however_late_it_wakes(cx: &mut gpui_kit::TestAppContext) {
        let on_time = timed(FRAME, 2, cx);
        for (second, t) in on_time.into_iter().enumerate() {
            let drawn = second as f32 + 1.;
            assert!((t - drawn).abs() < 1e-4, "on time, at {drawn} s: {t}");
        }
        cx.update(|cx| {
            let mut spin = Spin::new(Figure::Roll, true, Hsla::default(), cx);
            let now = rt::time::Instant::now();
            for wake in 0..=40 {
                spin.wake(now + Duration::from_millis(50 * wake));
            }
            let t = spin.t();
            assert!(
                (t - 2.).abs() <= FRAME.as_secs_f32(),
                "woken every 50 ms for 2 s, it was at {t}"
            );
        });
    }

    /// A wake long after the last (a window hidden, never drawn, shown
    /// again) moves it on at most `LONGEST_TICK`: it picks up where it
    /// was.
    #[gpui_kit::test]
    fn a_late_wake_picks_up_where_it_was(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let mut spin = Spin::new(Figure::Roll, true, Hsla::default(), cx);
            let now = rt::time::Instant::now();
            for wake in 1..=30 {
                spin.wake(now + FRAME * wake);
            }
            let was = spin.t();
            spin.wake(now + FRAME * 30 + Duration::from_secs(5));
            let t = spin.t();
            assert!(
                (t - was - LONGEST_TICK.as_secs_f32()).abs() < 1e-4,
                "{was} then {t}, 5 s later"
            );
        });
    }

    #[test]
    fn stamps_put_each_inked_cell_at_its_column_and_row() {
        let mut cells = vec![Cell::default(); figure::COLS * figure::ROWS];
        let [first, taped, last] =
            [(1, false), (10, true), (5, false)].map(|(step, tape)| Cell { step, tape });
        cells[0] = first;
        cells[figure::COLS + 2] = taped;
        cells[figure::COLS * figure::ROWS - 1] = last;
        let as_drawn = Fitted {
            offset: point(px(0.), px(0.)),
            scale: 1.,
        };
        assert_eq!(
            stamps(&cells, as_drawn),
            [
                (point(px(0.), px(0.)), first),
                (point(px(2. * figure::ADVANCE), px(figure::SIZE)), taped),
                (
                    point(
                        px((figure::COLS - 1) as f32 * figure::ADVANCE),
                        px((figure::ROWS - 1) as f32 * figure::SIZE)
                    ),
                    last
                ),
            ]
        );
    }

    #[test]
    fn a_room_its_own_size_draws_it_as_designed() {
        assert_eq!(
            fitted_into(size(px(DRAWN_WIDTH), px(DRAWN_HEIGHT))),
            Fitted {
                offset: point(px(0.), px(0.)),
                scale: 1.,
            }
        );
    }

    #[test]
    fn a_narrower_room_shrinks_it_to_its_width_in_its_middle() {
        let room = size(px(260.), px(400.));
        let fitted = fitted_into(room);
        let drawn = size(DRAWN_WIDTH * fitted.scale, DRAWN_HEIGHT * fitted.scale);
        assert!((drawn.width - 260.).abs() < 1e-3);
        assert!(f32::from(fitted.offset.x).abs() < 1e-3);
        assert!((f32::from(fitted.offset.y) - (400. - drawn.height) / 2.).abs() < 1e-3);
    }

    #[test]
    fn a_shorter_room_shrinks_it_to_its_height_in_its_middle() {
        let room = size(px(400.), px(200.));
        let fitted = fitted_into(room);
        let drawn = size(DRAWN_WIDTH * fitted.scale, DRAWN_HEIGHT * fitted.scale);
        assert!((drawn.height - 200.).abs() < 1e-3);
        assert!(f32::from(fitted.offset.y).abs() < 1e-3);
        assert!((f32::from(fitted.offset.x) - (400. - drawn.width) / 2.).abs() < 1e-3);
    }

    #[test]
    fn every_stamp_lands_inside_a_room_narrower_than_the_drawing() {
        let room = size(px(260.), px(520.));
        let fitted = fitted_into(room);
        let inked = Cell {
            step: 1,
            tape: false,
        };
        let cells = vec![inked; figure::COLS * figure::ROWS];
        for (at, _) in stamps(&cells, fitted) {
            let right = f32::from(at.x) + figure::ADVANCE * fitted.scale;
            let bottom = f32::from(at.y) + figure::SIZE * fitted.scale;
            assert!(f32::from(at.x) >= 0.);
            assert!(f32::from(at.y) >= 0.);
            assert!(right <= 260. + 1e-3);
            assert!(bottom <= 520. + 1e-3);
        }
    }
}
