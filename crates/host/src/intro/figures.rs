//! The figure on the page, a view of its own so that it moves with nothing around it drawn. Its pictures are made away from the thread
//! that draws the page, one at a time, and whoever makes one has the studio with them: what a hand does and what time goes by
//! meanwhile waits here for the next.

use std::mem;
use std::time::Duration;

use ducktape_gpu_canvas::{Canvas, FORMAT, Picture};
use ducktape_intro::wgpu::TextureFormat;
use ducktape_intro::{
    Art, Figure, Gpu, Hand, Made, Maker, Moment, PICTURE, PICTURES_A_SECOND, Room, Setting, Touch,
};
use gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, Moves, Pixels, Render, Size, Styled as _,
    Window, canvas, px, size,
};
use rt::time::Instant;

use super::says;
use super::story::{PAGES, Shows};
use crate::locale::Tongue;

/// The figures are painted in what a canvas holds.
const _: () = assert!(matches!(
    (FORMAT, PICTURE),
    (TextureFormat::Bgra8Unorm, TextureFormat::Bgra8Unorm)
));

/// How many pictures a second.
const BEATS: f32 = 12.;
/// As many while a hand has it, or it still goes where one threw it.
const QUICK: f32 = 24.;
/// The most one look at the clock runs it on, in seconds, however long nobody looked.
const LONGEST: f32 = 0.1;
/// What a second leaves of how fast it was thrown, and of how fast a touch made it run.
const COASTS: f32 = 0.10;
const RUNS_OUT: f32 = 0.22;
/// Points a second.
const FASTEST: f32 = 1600.;
const STANDS_STILL: f32 = 3.;
const RUN_OUT: f32 = 0.05;
const TOUCHED: f32 = 9.;
/// The most that touches make it run: beyond, it would flash.
const RUNS: f32 = 27.;

/// What every picture depends on: where this is another, all of them are made anew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitting {
    pub room: Room,
    pub dark: bool,
    pub tongue: Tongue,
    /// Whether nothing moves but what a hand moves.
    pub quiet: bool,
}

impl Fitting {
    fn setting(self) -> Setting {
        let bytes = |color: u32| {
            let [_, red, green, blue] = color.to_be_bytes();
            [red, green, blue]
        };
        let colors = says::colors(self.dark);
        let tongue = says::in_print(self.tongue);
        Setting {
            room: self.room,
            dark: self.dark,
            page: bytes(colors.page),
            ink: bytes(colors.ink),
            faces: crate::fonts::INTRO,
            words: says::printed(tongue),
            korean: tongue == Tongue::brought("ko"),
            quiet: self.quiet,
        }
    }
}

/// What draws.
enum Device {
    Sought,
    Found(Gpu),
    /// Nothing here can: the page goes on without figures.
    None,
}

/// What makes the pictures.
struct Studio {
    gpu: Gpu,
    art: Art,
    canvas: Canvas,
    size: Size<Pixels>,
    /// Whether a picture of it was shown.
    known: bool,
}

impl Studio {
    fn new(gpu: Gpu, maker: Maker, scale: f32) -> Option<Self> {
        let art = Art::new(maker);
        let canvas = Canvas::new(&gpu.device, art.size())?;
        let [wide, high] = art.size().map(|side| px(side as f32 / scale));
        Some(Self {
            gpu,
            art,
            canvas,
            size: size(wide, high),
            known: false,
        })
    }

    fn picture(&mut self, moment: &Moment) -> Option<Picture> {
        let Self {
            gpu, art, canvas, ..
        } = self;
        canvas.paint(&gpu.device, |into| art.picture(moment, into))
    }
}

/// Where the studio is.
enum Work {
    /// Being fitted out, or with whoever makes a picture.
    Out,
    Home(Box<Studio>),
}

/// The figures as they are made for one fitting.
struct Making {
    of: Fitting,
    maker: Maker,
    has: [bool; PAGES],
    /// Those the studio has not taken in yet.
    made: Vec<Made>,
    busy: bool,
    work: Work,
}

/// How a hand left it going.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Thrown {
    /// Points a second.
    along: [f32; 2],
    /// How fast a touched machine runs on.
    on: f32,
}

pub struct Figures {
    device: Device,
    fitting: Fitting,
    making: Option<Making>,
    shows: Shows,
    /// Where the page has the end of the last roll's tape.
    hand: Option<Hand>,
    /// Whether the next picture is another one even if no time goes by.
    changed: bool,
    held: bool,
    touch: Touch,
    thrown: Thrown,
    /// For how long the picture that was asked for last has stood, in seconds.
    stood: f32,
    seen: Option<Instant>,
    picture: Option<(Picture, Size<Pixels>)>,
    /// What the renderer keeps of the pictures that are shown, and of those that are not any more.
    kept: Vec<Picture>,
    ended: Vec<Picture>,
}

/// The pages a moment needs the figures of, the one it goes to first.
fn needs(shows: Shows) -> [usize; 2] {
    match shows {
        Shows::Stacks(_) => [0, 0],
        Shows::Stands(page) => [page, page],
        Shows::Turns { from, to, .. } => [to, from],
    }
}

impl Figures {
    pub fn new(fitting: Fitting, shows: Shows, cx: &mut Context<Self>) -> Self {
        let sought = ducktape_gpu_canvas::device(cx);
        cx.spawn(async move |this, cx| {
            let found = sought.await;
            let _ = this.update(cx, |this, cx| {
                let found = found.map(|(device, queue)| Gpu { device, queue });
                this.device = found.map_or(Device::None, Device::Found);
                this.goes_on(cx);
                cx.notify();
            });
        })
        .detach();
        Self {
            device: Device::Sought,
            fitting,
            making: None,
            shows,
            hand: None,
            changed: true,
            held: false,
            touch: Touch::default(),
            thrown: Thrown::default(),
            stood: 0.,
            seen: None,
            picture: None,
            kept: Vec::new(),
            ended: Vec::new(),
        }
    }

    /// Whether every figure of a moment is here, or none ever will be: a clock that runs before would run past what it moves.
    pub fn can_show(&self, shows: Shows) -> bool {
        match (&self.device, &self.making) {
            (Device::None, _) => true,
            (Device::Found(_), Some(making)) => {
                needs(shows).into_iter().all(|page| making.has[page])
            }
            _ => false,
        }
    }

    pub fn fit(&mut self, fitting: Fitting, cx: &mut Context<Self>) {
        if self.fitting != fitting {
            self.fitting = fitting;
            self.goes_on(cx);
        }
    }

    pub fn show(&mut self, shows: Shows, hand: Option<Hand>, cx: &mut Context<Self>) {
        if (self.shows, self.hand) == (shows, hand) {
            return;
        }
        if needs(self.shows) != needs(shows) {
            self.thrown = Thrown::default();
        }
        (self.shows, self.hand, self.changed) = (shows, hand, true);
        self.goes_on(cx);
        cx.notify();
    }

    /// A hand takes it.
    pub fn hold(&mut self, cx: &mut Context<Self>) {
        self.held = true;
        self.thrown.along = [0.; 2];
        cx.notify();
    }

    pub fn pull(&mut self, by: [f32; 2], cx: &mut Context<Self>) {
        self.touch.moved = add(self.touch.moved, by);
        cx.notify();
    }

    /// The hand is gone and it goes on at this speed, in points a second.
    pub fn throw(&mut self, along: [f32; 2], cx: &mut Context<Self>) {
        self.held = false;
        self.thrown.along = along.map(|speed| speed.clamp(-FASTEST, FASTEST));
        cx.notify();
    }

    /// Someone put a finger on it here: a duck starts, a machine runs up.
    pub fn touch(&mut self, at: [f32; 2], cx: &mut Context<Self>) {
        match self.shows {
            Shows::Stands(page) if Figure::ALL[page] == Figure::Pond => {
                self.touch.touched = Some(at);
            }
            _ => self.thrown.on = (self.thrown.on + TOUCHED).min(RUNS),
        }
        cx.notify();
    }

    /// The renderer keeps nothing of it any more.
    pub fn end(&mut self, window: &mut Window) {
        self.picture = None;
        for picture in self.kept.drain(..).chain(self.ended.drain(..)) {
            picture.let_go(window);
        }
    }

    /// Whether it moves by itself where it stands.
    fn moves(&self) -> bool {
        let stands = matches!(self.shows, Shows::Stands(_));
        let goes = !self.fitting.quiet | self.held | (self.thrown != Thrown::default());
        stands & (goes | (self.touch != Touch::default()))
    }

    fn beats(&self) -> f32 {
        let taken = self.held | self.hand.is_some() | (self.thrown.along != [0.; 2]);
        match (self.changed, taken) {
            (true, _) => PICTURES_A_SECOND,
            (false, true) => QUICK,
            (false, false) => BEATS,
        }
    }

    /// For how long the next picture is not due yet, in seconds.
    fn rests(&self) -> f32 {
        (1. / self.beats() - self.stood).max(0.)
    }

    /// Takes in what time went by since it was last drawn, and lets what was thrown fly on.
    fn gathers(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(last) = self.seen.replace(now) else {
            return;
        };
        let seconds = now.duration_since(last).as_secs_f32().min(LONGEST);
        self.stood += seconds;
        if self.held {
            return;
        }
        let Thrown { along, on } = &mut self.thrown;
        self.touch.moved = add(self.touch.moved, along.map(|speed| speed * seconds));
        self.touch.pushed += *on * seconds;
        *along = along.map(|speed| speed * COASTS.powf(seconds));
        *on *= RUNS_OUT.powf(seconds);
        if along[0].hypot(along[1]) < STANDS_STILL {
            *along = [0.; 2];
        }
        if *on < RUN_OUT {
            *on = 0.;
        }
    }

    /// Starts whatever can be started now. For another fitting that is nothing before all who work for the last one are home.
    fn goes_on(&mut self, cx: &mut Context<Self>) {
        let Device::Found(gpu) = &self.device else {
            return;
        };
        let Some(making) = &self.making else {
            let gpu = gpu.clone();
            return self.starts(gpu, cx);
        };
        if making.of == self.fitting {
            self.makes(cx);
            return self.draws(cx);
        }
        let at_home = !making.busy & matches!(making.work, Work::Home(_));
        if at_home {
            let gpu = gpu.clone();
            self.starts(gpu, cx);
        }
    }

    fn starts(&mut self, gpu: Gpu, cx: &mut Context<Self>) {
        let of = self.fitting;
        let maker = Maker::new(gpu.clone(), of.setting());
        self.making = Some(Making {
            of,
            maker: maker.clone(),
            has: [false; PAGES],
            made: Vec::new(),
            busy: false,
            work: Work::Out,
        });
        self.changed = true;
        self.makes(cx);
        let scale = of.room.scale;
        let fits = move || Studio::new(gpu, maker, scale).map(Box::new);
        self.works(fits, cx, |this, studio| match studio {
            Some(studio) => this.comes_home(studio, None),
            None => this.gives_up(),
        });
    }

    /// Has something done with the device away from this thread, takes in what came of it, and goes on. What it refused once it would
    /// refuse with every picture, so there are no figures from then on.
    fn works<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T) + 'static,
    ) {
        let Device::Found(gpu) = &self.device else {
            return;
        };
        let gpu = gpu.clone();
        let done = cx.background_spawn(async move { gpu.tries(work) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                if matches!(this.device, Device::None) {
                    return;
                }
                match done {
                    Ok(done) => then(this, done),
                    Err(error) => {
                        tracing::warn!(target: "ducktape::app", %error, "intro_figures_refused");
                        this.gives_up();
                    }
                }
                this.goes_on(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn gives_up(&mut self) {
        self.device = Device::None;
        (self.making, self.picture) = (None, None);
    }

    /// Has the next figure made: what the page needs, then the pages after it.
    fn makes(&mut self, cx: &mut Context<Self>) {
        let [first, then] = needs(self.shows);
        let Some(making) = &mut self.making else {
            return;
        };
        let after = (1..PAGES).map(|on| (first + on) % PAGES);
        let next = [first, then].into_iter().chain(after);
        let next = next
            .filter(|_| !making.busy)
            .find(|page| !making.has[*page]);
        let Some(page) = next else {
            return;
        };
        making.busy = true;
        let maker = making.maker.clone();
        let makes = move || maker.make(Figure::ALL[page]);
        self.works(makes, cx, move |this, made| {
            if let Some(making) = &mut this.making {
                making.busy = false;
                making.has[page] = true;
                making.made.push(made);
            }
        });
    }

    fn moment(&mut self) -> Moment {
        let stood = mem::take(&mut self.stood);
        self.changed = false;
        match self.shows {
            Shows::Stacks(at) => Moment::Stacks {
                figure: Figure::ALL[0],
                at,
            },
            Shows::Turns { from, to, at } => Moment::Turns {
                from: Figure::ALL[from],
                to: Figure::ALL[to],
                at,
                hand: self.hand,
            },
            Shows::Stands(page) => Moment::Stands {
                figure: Figure::ALL[page],
                after: if self.fitting.quiet { 0. } else { stood },
                touch: Touch {
                    within: stood,
                    ..mem::take(&mut self.touch)
                },
                hand: self.hand,
            },
        }
    }

    /// Asks for a picture if one is due and there is somebody to make it.
    fn draws(&mut self, cx: &mut Context<Self>) {
        let due = (self.changed | self.moves()) & (self.rests() <= 0.);
        if !(due & self.can_show(self.shows)) {
            return;
        }
        let Some(making) = &mut self.making else {
            return;
        };
        let Work::Home(mut studio) = mem::replace(&mut making.work, Work::Out) else {
            return;
        };
        let made = mem::take(&mut making.made);
        let moment = self.moment();
        let draws = move || {
            for made in made {
                studio.art.take(made);
            }
            let picture = studio.picture(&moment);
            (studio, picture)
        };
        self.works(draws, cx, |this, (studio, picture)| {
            this.comes_home(studio, picture);
        });
    }

    fn comes_home(&mut self, mut studio: Box<Studio>, picture: Option<Picture>) {
        if let Some(picture) = picture {
            self.picture = Some((picture, studio.size));
            if !mem::replace(&mut studio.known, true) {
                let before = mem::replace(&mut self.kept, studio.canvas.pictures());
                self.ended.extend(before);
            }
        }
        if let Some(making) = &mut self.making {
            making.work = Work::Home(studio);
        }
    }
}

fn add([x, y]: [f32; 2], [dx, dy]: [f32; 2]) -> [f32; 2] {
    [x + dx, y + dy]
}

impl Render for Figures {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.gathers(cx);
        self.goes_on(cx);
        for picture in self.ended.drain(..) {
            picture.let_go(window);
        }
        let at_home = (self.making.as_ref()).is_some_and(|by| matches!(by.work, Work::Home(_)));
        let waits = at_home & self.can_show(self.shows);
        let waits = waits & (self.changed | (self.moves() & window.is_window_active()));
        let rests = waits.then(|| Duration::from_secs_f32(self.rests()));
        let picture = self.picture.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if let Some(rests) = rests {
                    window.moves(bounds, Moves::After(rests));
                }
                if let Some((picture, size)) = &picture {
                    picture.lay(Bounds::new(bounds.origin, *size), window);
                }
            },
        )
        .size_full()
    }
}
