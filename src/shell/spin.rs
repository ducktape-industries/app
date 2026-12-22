//! A figure (`figure.rs`: a small 3D shape in characters), held: it tumbles
//! on its own at `figure::FPS`; a drag turns it by hand and a release lets
//! it fly on, slowing, until it eases back into its own tumble. Each tick
//! draws a frame live, painted as one layer of glyphs. With motion off (the
//! Settings switch), or the system asking for less motion
//! (`App::reduce_motion`, which the kit reads from the OS), it only turns
//! by hand; under a dialog it stands where it was.
//! A `FigureStage` is where a screen has it: the screen lays out an empty well,
//! and whoever draws the screen draws the figure over it as its sibling,
//! so a frame of the figure draws no screen.

use rt::time::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;

use super::WindowKey;
use super::figure::{self, Figure, Rotation};

/// A drag's turn, radians a pixel.
const DRAG: f32 = 0.012;
/// A fling slows to a third in this long, seconds.
const COAST: f32 = 0.9;
/// After the pointer lets go, its own tumble comes back over these
/// seconds (from, to).
const RESUME: (f32, f32) = (0.8, 2.2);
/// The fastest a fling spins, radians a second.
const FLING_MAX: f32 = 8.;
/// One frame of `figure::FPS`: the first tick after a rest moves this far.
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / figure::FPS);
/// The most one tick moves it: a wake later than this (a window hidden,
/// never drawn) picks up where it was instead of jumping on.
const LONGEST_TICK: Duration = Duration::from_millis(100);

pub(super) struct Spin {
    figure: Figure,
    /// The app's motion switch.
    switch: bool,
    /// It tumbles on its own: the switch is on and the system does not ask
    /// for less motion. Read at `new`, on every tick and on every `run`.
    moving: bool,
    covered: bool,
    window: Option<WindowKey>,
    ink: Hsla,
    /// How it is held now.
    turn: Rotation,
    /// The spin a release gave it, radians a second about x and y.
    fling: [f32; 2],
    /// Where the pointer held it last, and when.
    drag: Option<(Point<Pixels>, Instant)>,
    /// When the pointer last let go: its own tumble waits a moment.
    touched: Option<Instant>,
    /// Frames drawn since it began.
    ticks: u64,
    /// How long it has moved on its own: the moon's clock.
    clock: Duration,
    /// When its last tick ran, while it keeps moving.
    last_tick: Option<Instant>,
    /// The ramp, shaped on the first render.
    glyphs: Option<Glyphs>,
    /// Waiting for the next frame.
    ticking: bool,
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
            figure,
            switch,
            moving: moving(switch, cx),
            covered: false,
            window: None,
            ink,
            turn: figure::start(),
            fling: [0., 0.],
            drag: None,
            touched: None,
            ticks: 0,
            clock: Duration::ZERO,
            last_tick: None,
            glyphs: None,
            ticking: false,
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
        figure: Figure,
        switch: bool,
        covered: bool,
        ink: Hsla,
        cx: &mut Context<Self>,
    ) {
        let was = (
            self.figure,
            self.switch,
            self.moving,
            self.covered,
            self.ink,
        );
        let now = (figure, switch, moving(switch, cx), covered, ink);
        if was != now {
            (
                self.figure,
                self.switch,
                self.moving,
                self.covered,
                self.ink,
            ) = now;
            cx.notify();
        }
    }

    /// The figure its owner last set.
    pub(super) fn figure(&self) -> Figure {
        self.figure
    }

    /// The figure its last render drew.
    #[cfg(test)]
    pub(super) fn drawn(&self) -> Option<Figure> {
        self.drawn
    }

    /// Where its own motion is, in seconds.
    fn t(&self) -> f32 {
        match self.moving {
            true => self.clock.as_secs_f32(),
            false => 0.,
        }
    }

    /// Something still moves it: its own tumble, or a fling coasting.
    fn alive(&self) -> bool {
        let turning = self.moving || self.fling.iter().any(|v| v.abs() > 0.02);
        turning && self.drag.is_none() && !self.covered
    }

    /// `step` on: its own tumble (faded in after a release) and what is
    /// left of a fling.
    fn tick(&mut self, step: Duration, cx: &App) {
        self.moving = moving(self.switch, cx);
        let dt = step.as_secs_f32();
        self.ticks += 1;
        self.clock += step;
        if self.drag.is_some() {
            return;
        }
        let own = match self.moving {
            true => self.touched.map_or(1., |touched| {
                smoothstep(RESUME, touched.elapsed().as_secs_f32())
            }),
            false => 0.,
        };
        let [x, y, z] = figure::TUMBLE.map(|rate| rate * own * dt);
        let step = figure::rotation(x + self.fling[0] * dt, y + self.fling[1] * dt, z);
        self.turn = self.turn.then(step);
        let keep = (-dt / COAST).exp();
        self.fling = self.fling.map(|v| v * keep);
    }

    /// The frame it waited for came at `now`: on by the time since its
    /// last tick, at most `LONGEST_TICK`, or by one frame after a rest.
    fn wake(&mut self, now: Instant, cx: &App) {
        let step = self
            .last_tick
            .map_or(FRAME, |last| (now - last).min(LONGEST_TICK));
        self.last_tick = Some(now);
        self.tick(step, cx);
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
        self.turn = self.turn.then(figure::rotation(about_x, about_y, 0.));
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

    fn run(&mut self, window: &Window, cx: &mut Context<Self>) {
        // the system's ask may have moved since the last tick: a window
        // drawn again after it stops asking moves again
        self.moving = moving(self.switch, cx);
        if !window.is_window_active() || !self.alive() {
            self.last_tick = None;
            return;
        }
        if self.ticking {
            return;
        }
        self.ticking = true;
        let spin = cx.entity().downgrade();
        ducktape_host::frames::then(figure::FPS as u32, window, cx, move |window, cx| {
            let active = window.is_window_active();
            let _ = spin.update(cx, |spin, cx| {
                spin.ticking = false;
                if !active || !spin.alive() {
                    spin.last_tick = None;
                    return;
                }
                spin.wake(cx.background_executor().now(), cx);
                cx.notify();
            });
        });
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

fn stamps(cells: &[u8], fitted: Fitted) -> Vec<(Point<Pixels>, usize)> {
    cells
        .iter()
        .enumerate()
        .filter(|(_, step)| **step > 0)
        .map(|(cell, &step)| {
            let (col, row) = (cell % figure::COLS, cell / figure::COLS);
            (
                fitted.offset
                    + point(
                        px(col as f32 * figure::ADVANCE * fitted.scale),
                        px(row as f32 * figure::SIZE * fitted.scale),
                    ),
                step as usize,
            )
        })
        .collect()
}

impl Render for Spin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(window) = self.window {
            crate::perf::count(crate::perf::Key::Window(window), "renders.figure", 1);
        }
        self.run(window, cx);
        let glyphs = *self.glyphs.get_or_insert_with(|| Glyphs::shape(window));
        let timed = crate::perf::time(crate::perf::Key::Shell, "figure.frame");
        if let Some(timed) = &timed {
            if let Some(last) = self.last_drawn {
                let between = timed.started().duration_since(last).as_micros() as u64;
                crate::perf::record(crate::perf::Key::Shell, "figure.interval", between);
            }
            self.last_drawn = Some(timed.started());
        }
        let cells = self.figure.frame(self.turn, self.t());
        #[cfg(test)]
        {
            self.drawn = Some(self.figure);
        }
        drop(timed);
        let ink = self.ink;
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
                        let fitted = fitted_into(bounds.size);
                        let size = px(f32::from(glyphs.size) * fitted.scale);
                        let baseline = px(f32::from(glyphs.baseline) * fitted.scale);
                        window.paint_layer(bounds, |window| {
                            for (at, step) in stamps(&cells, fitted) {
                                let (face, glyph) = glyphs.ids[step];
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
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
            spin.update(cx, |spin, cx| {
                if spin.drag.is_some() {
                    spin.release(Instant::now());
                    spin.run(window, cx);
                    cx.notify();
                }
            });
        }
    });
}

#[derive(Clone)]
pub(super) struct FigureStage {
    pub(super) spin: Entity<Spin>,
    at: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl FigureStage {
    pub(super) fn new(spin: Entity<Spin>) -> Self {
        Self {
            spin,
            at: Rc::default(),
        }
    }

    pub(super) fn cleared(&self) {
        self.at.set(None);
    }

    pub(super) fn well(&self) -> AnyElement {
        let at = self.at.clone();
        canvas(move |bounds, _, _| at.set(Some(bounds)), |_, _, _, _| {})
            .size_full()
            .max_w(px(DRAWN_WIDTH))
            .max_h(px(DRAWN_HEIGHT))
            .into_any_element()
    }

    pub(super) fn figure(&self) -> AnyElement {
        let Self { spin, at } = self.clone();
        canvas(
            move |_, window, cx| {
                let at = at.get()?;
                let room = StyleRefinement::default()
                    .w(at.size.width)
                    .h(at.size.height);
                let mut figure = AnyView::from(spin).cached(room).into_any_element();
                let space = at.size.map(AvailableSpace::Definite);
                figure.prepaint_as_root(at.origin, space, window, cx);
                Some(figure)
            },
            |_, figure: Option<AnyElement>, window, cx| {
                if let Some(mut figure) = figure {
                    figure.paint(window, cx);
                }
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DRAWN_HEIGHT, DRAWN_WIDTH, FRAME, Figure, Fitted, LONGEST_TICK, Spin, figure, fitted_into,
        stamps,
    };
    use gpui_kit::{Hsla, point, px, size};
    use std::time::Duration;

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
        frame(&mut native, frames);
        native.update(|_, cx| spin.read(cx).ticks)
    }

    fn frame(native: &mut gpui_kit::VisualTestContext, frames: u64) {
        for _ in 0..frames {
            after(native, FRAME);
        }
    }

    fn after(native: &mut gpui_kit::VisualTestContext, step: Duration) {
        native.executor().advance_clock(step);
        native.run_until_parked();
        native.update(|window, cx| {
            let stride =
                ducktape_host::frames::stride(window.refresh_interval(cx), figure::FPS as u32);
            for _ in 0..stride {
                window.simulate_next_frame(cx);
            }
            ducktape_host::render::draw_frame(window, cx)
        });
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
        let per_second = (Duration::from_secs(1).as_nanos() / step.as_nanos()) as u32;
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
            let (before, now) = (spin.turn, rt::time::Instant::now());
            let ms = |n| now + std::time::Duration::from_millis(n);
            spin.press(at(0.), ms(0));
            spin.pull(at(40.), ms(40));
            assert_ne!(spin.turn, before, "the drag turned it");
            let held = spin.turn;
            spin.release(ms(50));
            assert!(
                spin.fling[1] < -1.,
                "a rightward drag flings it on: {:?}",
                spin.fling
            );
            assert!(spin.alive());
            spin.tick(FRAME, cx);
            assert_ne!(spin.turn, held, "it flies on after the release");
            for _ in 0..10 * figure::FPS {
                spin.tick(FRAME, cx);
            }
            assert!(!spin.alive(), "with motion off, a fling comes to rest");
        });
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
            let frames = (second as u64 + 1) * figure::FPS;
            let drawn = frames as f32 / figure::FPS as f32;
            assert!((t - drawn).abs() < 1e-4, "on time, {frames} frames: {t}");
        }
        cx.update(|cx| {
            let mut spin = Spin::new(Figure::Roll, true, Hsla::default(), cx);
            let now = rt::time::Instant::now();
            for wake in 1..=40 {
                spin.wake(now + Duration::from_millis(50 * wake), cx);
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
                spin.wake(now + FRAME * wake, cx);
            }
            let was = spin.t();
            spin.wake(now + FRAME * 30 + Duration::from_secs(5), cx);
            let t = spin.t();
            assert!(
                (t - was - LONGEST_TICK.as_secs_f32()).abs() < 1e-4,
                "{was} then {t}, 5 s later"
            );
        });
    }

    #[test]
    fn stamps_put_each_inked_cell_at_its_column_and_row() {
        let mut cells = vec![0u8; figure::COLS * figure::ROWS];
        cells[0] = 1;
        cells[figure::COLS + 2] = 11;
        cells[figure::COLS * figure::ROWS - 1] = 5;
        let as_drawn = Fitted {
            offset: point(px(0.), px(0.)),
            scale: 1.,
        };
        assert_eq!(
            stamps(&cells, as_drawn),
            [
                (point(px(0.), px(0.)), 1),
                (point(px(2. * figure::ADVANCE), px(figure::SIZE)), 11),
                (
                    point(
                        px((figure::COLS - 1) as f32 * figure::ADVANCE),
                        px((figure::ROWS - 1) as f32 * figure::SIZE)
                    ),
                    5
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
        let cells = vec![1u8; figure::COLS * figure::ROWS];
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
