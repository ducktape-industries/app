//! What whoever opens the app for the first time meets, once and in both shells: five pages about what it is, which the reader turns by
//! hand, and a way past them on each. `Prefs` owns whether it waits: it is made while it does, and tells `Prefs` once its reader is past
//! it. It knows nothing of the shell it stands in: that asks for one with its first screen (`Intro::waiting`), draws it over that screen,
//! leaves the screen out until it can be seen (`Intro::covers`, `Step::Uncovered`) and lets go of it at the end (`Step::Gone`).
//!
//! `story` is which page is up and what of it shows at a moment, `layout` where that stands, `says` its words and `set` how they are
//! painted, `hands` what a finger means, and `figures` the figure beside them, which `ducktape-intro` draws.

mod figures;
mod hands;
mod layout;
mod says;
mod set;
mod story;

use std::borrow::Cow;

use gpui_kit::accesskit::{AriaCurrent, Live};
use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Bounds, Context, CursorStyle, DispatchPhase, Div,
    Entity, EventEmitter, FocusHandle, Hitbox, HitboxBehavior, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, Role, ScrollEvent, SharedString, Stateful,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, Subscription, TouchDragEvent,
    TouchPhase, Window, div, fill, point, px, rgb,
};
use rt::time::Instant;

use crate::a11y::{self, Control as _, Patch};
use crate::haptics::Pressed as _;
use crate::locale::{Languages, Tongue, Words};
use crate::motion;
use crate::session::{Prefs, Screen, Slice};
use figures::{Figures, Fitting};
use hands::{Did, Drag, Scrolled};
use layout::{Given, Hand, Layout, Setter, rect};
use set::{Line, Set};
use story::{LAST, PAGES, Story, part, slowing};

/// The most one look at the clock runs a turn on, in seconds: a window that was not drawn for longer goes on where it was.
const LONGEST: f32 = 0.1;
/// How large what comes down of the wall is, on a narrow page and on a wide one.
const TILES: [f32; 2] = [48., 64.];

/// How far past the intro the reader is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The screen under it begins to show.
    Uncovered,
    Gone,
}

pub struct Intro {
    prefs: Entity<Slice<Prefs>>,
    title: Pixels,
    story: Story,
    /// What it was laid out for. Every drawing looks whether that holds: a safe area that is another now asks for one, and no more.
    given: Given,
    layout: Layout,
    dark: bool,
    focus: FocusHandle,
    figures: Entity<Figures>,
    drag: Option<Drag>,
    scrolled: Scrolled,
    seen: Option<Instant>,
    /// Whether the next frame runs the story on.
    runs: bool,
    /// What the wall grows from.
    leaves_from: Bounds<Pixels>,
    _subscriptions: [Subscription; 6],
}

impl EventEmitter<Step> for Intro {}

fn given(window: &Window, cx: &App) -> Given {
    Given {
        size: window.viewport_size(),
        safe: crate::contract::os().insets(window).safe_area,
        touched: crate::contract::os().facts().touch_first,
        letters: crate::session::text_scale(None, cx).unwrap_or(1.),
        tongue: Tongue::of(cx),
    }
}

impl Intro {
    /// The intro for whoever has it still to see, before the first step onto a network. A press no further than `title` from the top
    /// moves the window, whose own title bar lies there.
    pub fn waiting(
        prefs: &Entity<Slice<Prefs>>,
        screen: &Entity<Slice<Screen>>,
        title: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let first = *screen.read(cx).get() == Screen::Connect;
        let waits = prefs.read(cx).get().intro_waits & first;
        waits.then(|| cx.new(|cx| Self::new(prefs.clone(), screen, title, window, cx)))
    }

    /// Its own two faces are taken in here and not with the app's, since hardly any opening needs them; without them it is set in what
    /// the system has.
    fn new(
        prefs: Entity<Slice<Prefs>>,
        screen: &Entity<Slice<Screen>>,
        title: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let faces = [crate::fonts::INTRO.sans, crate::fonts::INTRO.mono];
        let _ = (cx.text_system()).add_fonts(faces.map(Cow::Borrowed).to_vec());
        let mut story = Story::new();
        if motion::reduced(cx) {
            story.settle();
        }
        let given = given(window, cx);
        let layout = Layout::of(given, Setter(window.text_system()));
        let dark = Theme::global(cx).is_dark();
        let fitting = Self::fitting(&layout, dark, given.tongue, window, cx);
        let shows = story.shows();
        let figures = cx.new(|cx| Figures::new(fitting, shows, cx));
        let subscriptions = [
            cx.observe_in(&prefs, window, |this, _, window, cx| {
                this.prefs_moved(window, cx)
            }),
            cx.observe(screen, |this, screen, cx| {
                if *screen.read(cx).get() != Screen::Connect {
                    this.pass(cx);
                }
            }),
            cx.observe_window_bounds(window, Self::lay),
            cx.observe_global_in::<Theme>(window, Self::lay),
            cx.observe_global_in::<Languages>(window, Self::lay),
            cx.observe_in(&figures, window, |this, _, window, cx| {
                let waited = this.story.moves() & !this.runs;
                if waited {
                    this.runs_on(window, cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.on_next_frame(window, Self::runs_on);
        Self {
            prefs,
            title,
            story,
            given,
            layout,
            dark,
            focus,
            figures,
            drag: None,
            scrolled: Scrolled::default(),
            seen: None,
            runs: false,
            leaves_from: Bounds::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Whether nothing under it can be seen yet.
    pub fn covers(&self) -> bool {
        self.story.covers()
    }

    fn fitting(layout: &Layout, dark: bool, tongue: Tongue, window: &Window, cx: &App) -> Fitting {
        Fitting {
            room: layout.room(window.scale_factor()),
            dark,
            tongue,
            quiet: motion::reduced(cx),
        }
    }

    fn lay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.given = given(window, cx);
        self.layout = Layout::of(self.given, Setter(window.text_system()));
        self.dark = Theme::global(cx).is_dark();
        let fitting = Self::fitting(&self.layout, self.dark, self.given.tongue, window, cx);
        self.figures
            .update(cx, |figures, cx| figures.fit(fitting, cx));
        cx.notify();
    }

    /// Shows what the story says now, and has it go on with the next frame if something is on its way. It waits for a figure that is
    /// not made yet, but not to be left.
    fn runs_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if motion::reduced(cx) {
            self.story.settle();
        }
        let shows = self.story.shows();
        let hand = self.story.tape().map(|(paid, torn)| {
            let (long, _) = self.layout.tape(paid, torn);
            ducktape_intro::Hand { long, torn }
        });
        let here = self.figures.update(cx, |figures, cx| {
            figures.show(shows, hand, cx);
            figures.can_show(shows)
        });
        cx.notify();
        if !(self.story.moves() & (here | self.story.left())) {
            self.seen = None;
            return;
        }
        if !std::mem::replace(&mut self.runs, true) {
            cx.on_next_frame(window, Self::ticks);
        }
    }

    fn ticks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.runs = false;
        let now = motion::now(cx);
        let last = self.seen.replace(now).unwrap_or(now);
        let seconds = now.duration_since(last).as_secs_f32().min(LONGEST);
        let covered = self.story.covers();
        let gone = self.story.tick(seconds);
        if covered & !self.story.covers() {
            cx.emit(Step::Uncovered);
        }
        match gone {
            true => self.goes(window, cx),
            false => self.runs_on(window, cx),
        }
    }

    fn goes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.figures.update(cx, |figures, _| figures.end(window));
        cx.emit(Step::Gone);
    }

    fn pass(&self, cx: &mut Context<Self>) {
        self.prefs.update(cx, |prefs, cx| prefs.pass_intro(cx));
    }

    /// Letters of another size lay the page anew. Somebody past it by another way, an invite they opened, sees no more of it.
    fn prefs_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.prefs.read(cx).get().intro_waits {
            true => self.lay(window, cx),
            false if self.story.left() => {}
            false => self.goes(window, cx),
        }
    }

    fn begone(&mut self, from: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.story.left() {
            return;
        }
        self.leaves_from = from;
        self.story.leave();
        self.pass(cx);
        if motion::reduced(cx) {
            cx.emit(Step::Uncovered);
            return self.goes(window, cx);
        }
        self.runs_on(window, cx);
    }

    fn goes_to(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        let starts = (page == LAST) & (self.story.page() == LAST) & self.story.rests();
        if starts {
            return self.begone(self.layout.row(LAST), window, cx);
        }
        self.story.go(page);
        self.runs_on(window, cx);
    }

    fn steps(&mut self, ahead: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.story.step(ahead);
        self.runs_on(window, cx);
    }

    fn keyed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let ours = !(self.story.left() | keystroke.modifiers.modified());
        let on_a_button = !self.focus.is_focused(window);
        match keystroke.key.as_str() {
            _ if !ours => return,
            "enter" | "space" if on_a_button => return,
            "enter" | "space" if self.story.page() == LAST => self.goes_to(LAST, window, cx),
            "right" | "down" | "pagedown" | "enter" | "space" => self.steps(true, window, cx),
            "left" | "up" | "pageup" => self.steps(false, window, cx),
            "escape" => self.begone(self.skip(window), window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn over_figure(&self, at: Point<Pixels>) -> bool {
        self.layout.figure.is_some_and(|room| room.contains(&at))
    }

    /// Whether a finger or the pointer has the page from here on, and none of its buttons.
    fn pressed(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let on_a_row = (0..PAGES).any(|nth| self.layout.row(nth).contains(&at));
        let on_skip = self.story.skips() & self.skip(window).contains(&at);
        if self.story.left() | on_a_row | on_skip {
            return false;
        }
        self.drag = Some(Drag::new(at, motion::now(cx)));
        true
    }

    fn dragged(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag else {
            return;
        };
        let plays = self.over_figure(drag.from) & !self.story.turns();
        let did = drag.moved(at, motion::now(cx), plays);
        self.drag = Some(drag);
        self.does(did, window, cx);
    }

    fn released(&mut self, taken: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.take() {
            self.does(drag.left(motion::now(cx), taken), window, cx);
        }
    }

    fn does(&mut self, did: Did, window: &mut Window, cx: &mut Context<Self>) {
        let figures = self.figures.clone();
        match did {
            Did::Nothing => {}
            Did::Took(by) => {
                self.story.settle();
                self.runs_on(window, cx);
                figures.update(cx, |figures, cx| {
                    figures.hold(cx);
                    figures.pull(by, cx);
                });
            }
            Did::Pulled(by) => figures.update(cx, |figures, cx| figures.pull(by, cx)),
            Did::Threw(along) => {
                figures.update(cx, |figures, cx| figures.throw(along, cx));
                cx.notify();
            }
            Did::Holds { .. } if motion::reduced(cx) => {}
            Did::Holds { ahead, far } => {
                self.story.hold(ahead, far);
                self.runs_on(window, cx);
            }
            Did::LetGo { ahead, goes_on } => {
                self.story.let_go(ahead, goes_on);
                self.runs_on(window, cx);
            }
            Did::Touched(at) if self.layout.say.contains(&at) => self.steps(true, window, cx),
            Did::Touched(at) => {
                let room = self.layout.figure.filter(|room| room.contains(&at));
                if let Some(room) = room.filter(|_| self.story.rests()) {
                    let at = [at.x - room.origin.x, at.y - room.origin.y].map(f32::from);
                    figures.update(cx, |figures, cx| figures.touch(at, cx));
                }
            }
        }
    }

    fn scrolls(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let turns = self.scrolled.moved(event, self.story.rests());
        if let Some(ahead) = turns {
            self.steps(ahead, window, cx);
        }
    }

    fn skip(&self, window: &Window) -> Bounds<Pixels> {
        let words = says::SKIP.of(self.given.tongue);
        let set = Setter(window.text_system()).set(words, 0, self.small(14., self.ink()));
        self.layout.skip(f32::from(set.width()))
    }

    fn ink(&self) -> Hsla {
        rgb(says::colors(self.dark).ink).into()
    }

    fn page(&self) -> Hsla {
        rgb(says::colors(self.dark).page).into()
    }

    fn small(&self, size: f32, color: Hsla) -> Hand {
        Hand {
            family: says::SANS,
            size,
            color,
        }
    }
}

fn placed(id: impl Into<gpui_kit::ElementId>, at: Bounds<Pixels>) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .left(at.origin.x)
        .top(at.origin.y)
        .w(at.size.width)
        .h(at.size.height)
}

/// Words painted from the top left of whatever holds them.
fn painted(set: Set) -> impl IntoElement {
    let paint = move |at: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
        set.paint(at.origin, window, cx);
    };
    gpui_kit::canvas(|_, _, _| {}, paint).size_full()
}

impl Intro {
    fn caption(&self, setter: Setter<'_>) -> Option<AnyElement> {
        let page = (self.story.says()).filter(|_| self.layout.figure.is_some())?;
        let (at, said) = (self.layout.caption, says::PAGES[page].caption);
        let wide = f32::from(at.size.width);
        let high = f32::from(at.size.height);
        let quiet = rgb(says::colors(self.dark).quiet).into();
        let number = Hand {
            family: says::MONO,
            size: 11.5,
            color: quiet,
        };
        let line = |x: f32, words| Line {
            at: point(px(x), px(0.)),
            high,
            words,
        };
        let name = setter.set(said.of(self.given.tongue), 0, self.small(12., quiet));
        let from = wide - f32::from(name.width());
        let mut lines = vec![
            line(0., setter.set(&format!("FIG. 0{page}"), 0, number)),
            line(from, name),
        ];
        let asks = if self.layout.wide {
            says::GRAB
        } else {
            says::DRAG
        };
        let mut said = said.said(self.given.tongue);
        if page == 0 {
            let words = setter.set(asks.of(self.given.tongue), 0, self.small(12., self.ink()));
            lines.push(line(from - f32::from(words.width()) - 4., words));
            said = Words::joined([asks.said(self.given.tongue), said], " ");
        }
        let set = Set { lines, mark: None };
        let caption = a11y::read_as(placed("intro-caption", at), said);
        Some(caption.child(painted(set)).into_any_element())
    }

    fn paragraph(&self, setter: Setter<'_>) -> Option<AnyElement> {
        let page = self.story.says()?;
        let (at, letters) = (self.layout.say, self.layout.letters);
        let paragraph = &self.layout.paragraphs[page];
        let lines = paragraph.lines.iter().zip(0u8..).map(|(range, nth)| {
            let claimed = paragraph.claim.clamp(range.start, range.end) - range.start;
            let hand = self.small(letters.say, self.ink());
            Line {
                at: point(px(0.), px(f32::from(nth) * letters.line)),
                high: letters.line,
                words: setter.set(&paragraph.text[range.clone()], claimed, hand),
            }
        });
        let set = Set {
            lines: lines.collect(),
            mark: None,
        };
        let page = &says::PAGES[page];
        let said = [page.claim, page.rest].map(|said| said.said(self.given.tongue));
        let place = placed("intro-says", at).cursor_pointer();
        let said = a11y::live(
            place,
            Role::Paragraph,
            Live::Polite,
            Words::joined(said, " "),
        );
        Some(said.child(painted(set)).into_any_element())
    }

    fn row(&self, nth: usize, setter: Setter<'_>, cx: &Context<Self>) -> AnyElement {
        let up = self.story.says();
        let here = up == Some(nth);
        let next = up.map_or(LAST, |page| (page + 1).min(LAST));
        let (paper, ink) = (self.page(), self.ink());
        let color = if here { paper } else { ink };
        let at = self.layout.row(nth);
        let [wide, high] = [at.size.width, at.size.height].map(f32::from);
        let mono = |size| Hand {
            family: says::MONO,
            size,
            color,
        };
        let line = |x: f32, words| Line {
            at: point(px(x), px(0.)),
            high,
            words,
        };
        let label = says::PAGES[nth].row;
        let words = self.small(self.layout.letters.label, color);
        let mut lines = vec![
            line(8., setter.set(&format!("0{nth}"), 0, mono(12.5))),
            line(52., setter.set(label.of(self.given.tongue), 0, words)),
        ];
        if nth == next {
            let arrow = setter.set("→", 0, mono(16.));
            lines.push(line(wide - 8. - f32::from(arrow.width()), arrow));
        }
        let marked = here & (nth != LAST);
        let set = Set {
            lines,
            mark: marked.then(|| (point(px(wide - 12.), px(high / 2.)), color)),
        };
        let current = Patch {
            current: here.then_some(AriaCurrent::Step),
            ..Patch::default()
        };
        let id = SharedString::from(format!("intro-row/{nth}"));
        let row = placed(id, at).control(Role::Button, label.said(self.given.tongue));
        a11y::keyboard(current.on(row), color)
            .border_t_1()
            .border_color(ink)
            .when(here, |row| row.bg(ink))
            .cursor_pointer()
            .active(|style| style.opacity(0.6))
            .on_press(cx.listener(move |this, _, window, cx| this.goes_to(nth, window, cx)))
            .child(painted(set))
            .into_any_element()
    }

    fn skipping(&self, window: &Window, setter: Setter<'_>, cx: &Context<Self>) -> AnyElement {
        let at = self.skip(window);
        let words = setter.set(
            says::SKIP.of(self.given.tongue),
            0,
            self.small(14., self.ink()),
        );
        let under = rect(20., 34., f32::from(words.width()), 1.);
        let line = fill(under, self.ink());
        let paint = move |at: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
            let from = at.origin + point(px(20.), px(14.));
            let set = Set {
                lines: vec![Line {
                    at: Point::default(),
                    high: 20.,
                    words: words.clone(),
                }],
                mark: None,
            };
            set.paint(from, window, cx);
            let mut line = line.clone();
            line.bounds.origin += at.origin;
            window.paint_quad(line);
        };
        let skip =
            placed("intro-skip", at).control(Role::Button, says::SKIP.said(self.given.tongue));
        a11y::keyboard(skip, self.ink())
            .debug_selector(|| "intro-skip".to_owned())
            .cursor_pointer()
            .on_press(cx.listener(|this, _, window, cx| {
                this.begone(this.skip(window), window, cx);
            }))
            .child(gpui_kit::canvas(|_, _, _| {}, paint).size_full())
            .into_any_element()
    }

    /// The last page's tape where it lies over the page.
    fn tape(&self) -> impl Iterator<Item = AnyElement> + use<> {
        let ink = self.ink();
        let paid = self.story.tape().filter(|_| self.layout.figure.is_some());
        let pieces = paid.map(|(paid, torn)| self.layout.tape(paid, torn).1);
        let pieces = pieces.into_iter().flatten().zip(0usize..);
        pieces.map(move |(at, nth)| placed(("intro-tape", nth), at).bg(ink).into_any_element())
    }

    fn figure(&self) -> Option<AnyElement> {
        let at = self.layout.figure?;
        let held = self.drag.is_some_and(|drag| drag.plays());
        let cursor = match held {
            true => CursorStyle::ClosedHand,
            false => CursorStyle::OpenHand,
        };
        let figures = AnyView::from(self.figures.clone());
        let whole = StyleRefinement::default().size_full();
        let place = placed("intro-figure", at).cursor(cursor);
        Some(place.child(figures.cached(whole)).into_any_element())
    }

    /// The wall that grows over the page and comes down in tiles.
    fn wall(&self) -> Option<impl IntoElement + use<>> {
        let (grown, down) = self.story.wall()?;
        let [w, h] = self.layout.size;
        let from = self.leaves_from;
        let (ink, tile) = (self.ink(), TILES[usize::from(self.layout.wide)]);
        let paint = move |_: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            let Some(down) = down else {
                let [across, high] =
                    [grown * 2., grown * 2. - 1.].map(|part| slowing(part.clamp(0., 1.)));
                let mix = |from: f32, to: f32, by: f32| from + (to - from) * by;
                let [x, y] = [from.origin.x, from.origin.y].map(f32::from);
                let [wide, tall] = [from.size.width, from.size.height].map(f32::from);
                let wall = rect(
                    mix(x, 0., across),
                    mix(y, 0., high),
                    mix(wide, w, across),
                    mix(tall, h, high),
                );
                if grown > 0. {
                    window.paint_quad(fill(wall, ink));
                }
                return;
            };
            let [columns, rows] = [w, h].map(|side| (side / tile).ceil() as i32);
            for (row, column) in (0..rows).flat_map(|row| (0..columns).map(move |c| (row, c))) {
                let y = row as f32 * tile;
                let begins = 0.10 + 0.40 * y / h + 0.16 * ducktape_intro::chance(row, column);
                let fallen = part(down, begins, begins + 0.34);
                if fallen < 1. {
                    let y = y + fallen * fallen * h * 1.05;
                    let at = rect(column as f32 * tile, y, tile + 0.5, tile + 0.5);
                    window.paint_quad(fill(at, ink));
                }
            }
        };
        let paint = gpui_kit::canvas(|_, _, _| {}, paint);
        Some(paint.absolute().inset_0())
    }

    fn whole_page(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let setter = Setter(window.text_system());
        let ink = self.ink();
        let [x, wide] = self.layout.column;
        let name = placed("intro-name", rect(x, self.layout.top, 120., 22.))
            .font_family(says::SANS)
            .text_size(px(17.))
            .line_height(px(22.))
            .text_color(ink);
        let name = a11y::heading(name, 1, Words::as_is(says::NAME));
        let rule = rect(x, self.layout.rule, wide, 2.);
        let floor = self.layout.row(PAGES).origin.y;
        let floor = rect(x, f32::from(floor), wide, 1.);
        let rows: Vec<AnyElement> = (0..PAGES).map(|nth| self.row(nth, setter, cx)).collect();
        let skips = self.story.skips() & !self.story.left();
        div()
            .id("intro")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .bg(self.page())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::keyed))
            .child(listens(cx.entity()))
            .children(self.figure())
            .child(name)
            .children(skips.then(|| self.skipping(window, setter, cx)))
            .children(self.caption(setter))
            .child(placed("intro-rule", rule).bg(ink))
            .children(self.paragraph(setter))
            .children(rows)
            .child(placed("intro-floor", floor).bg(ink))
            .children(self.tape())
    }
}

impl Render for Intro {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.given != given(window, cx) {
            cx.defer_in(window, Self::lay);
        }
        let page = self.covers().then(|| self.whole_page(window, cx));
        div()
            .absolute()
            .inset_0()
            .children(page)
            .children(self.wall())
    }
}

/// The hands on a page. One takes hold of it only where nothing lies over it, and is then heard in all of the window, so that a quick
/// one cannot slip off what it holds.
fn listens(intro: Entity<Intro>) -> impl IntoElement {
    let takes = |at: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        window.insert_hitbox(at, HitboxBehavior::Normal)
    };
    let hears = move |_: Bounds<Pixels>, page: Hitbox, window: &mut Window, _: &mut App| {
        let (press, over) = (intro.clone(), page.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            let ours = (phase == DispatchPhase::Bubble) & (event.button == MouseButton::Left);
            if !(ours & over.is_hovered_at(event.position, window)) {
                return;
            }
            press.update(cx, |intro, cx| {
                let has_it = intro.pressed(event.position, window, cx);
                if has_it & (event.position.y < intro.title) {
                    intro.drag = None;
                    window.start_window_move();
                }
            });
        });
        let pull = intro.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            pull.update(cx, |intro, cx| match event.pressed_button {
                Some(MouseButton::Left) => intro.dragged(event.position, window, cx),
                _ => intro.released(false, window, cx),
            });
        });
        let release = intro.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                release.update(cx, |intro, cx| intro.released(false, window, cx));
            }
        });
        let (finger, over) = (intro.clone(), page.clone());
        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let ours = over.is_hovered_at(event.position, window);
            finger.update(cx, |intro, cx| match event.phase {
                TouchPhase::Started if !ours => {}
                TouchPhase::Started => {
                    if intro.pressed(event.position, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }
                TouchPhase::Moved => intro.dragged(event.position, window, cx),
                TouchPhase::Ended => intro.released(false, window, cx),
                TouchPhase::Cancelled => intro.released(true, window, cx),
            });
        });
        let scroll = intro.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            let ours = page.is_hovered_at(event.position, window);
            if ours & (phase == DispatchPhase::Bubble) {
                scroll.update(cx, |intro, cx| intro.scrolls(event, window, cx));
            }
        });
    };
    gpui_kit::canvas(takes, hears).absolute().size_full()
}
