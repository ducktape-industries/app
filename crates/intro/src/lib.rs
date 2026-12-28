//! The figures of the app's first opening, drawn on the graphics processor: five things that are never still, printed in small words,
//! and the way one falls apart into the next. It knows nothing of windows: it is given a device, asked for a moment, and paints it into
//! a texture.

mod gpu;
mod kinds;
mod paint;
mod print;
mod seen;
mod space;
mod stage;
#[cfg(test)]
mod tests;
mod things;
mod turn;

pub use gpu::Gpu;
pub use paint::PICTURE;
pub use print::{Faces, Words};
pub use space::chance;
pub use things::{Figure, Hand, Room};
pub use turn::{GOES_BACK, HELD_GOES, HELD_UNTIL, HURRIES, PICTURES_A_SECOND, STACKS, TURNS};
pub use wgpu;

use wgpu::{BufferUsages, CommandEncoder, CommandEncoderDescriptor, SubmissionIndex, TextureView};

use gpu::view;
use kinds::{Block, Press, cut};
use paint::{Flight, Paper};
use print::sheets;
use seen::Seen;
use stage::Stage;
use things::{Grid, Play, Thing, thing};
use turn::{stacked, turned, unseen};

/// Where a thing's own time starts: far enough in for all of it to be under way.
const STARTS: f32 = 3.;
const BEATS_A_SECOND: f32 = 12.;
/// In a room this wide or high, in points, a figure turns as far as a hand goes. A larger one turns less by as much, or what is printed
/// on it would run away from the hand.
const GOES_ALONG: f32 = 488.;
/// The room up to which a figure moves as fast as it was made to. In a larger one everything it does is slower by as much: as fast, what
/// is larger passes the same place of the page more often, and the place flashes. The last roll is as large in any room, and so what it
/// lets fall falls as fast in any.
const AS_MADE: f32 = 1000.;
/// How fast a figure follows a hand at most, in points a second, and how heavy it is: the seconds in which it takes on most of a hand's
/// speed. One that went along with every shake would flash.
const FOLLOWS: f32 = 300.;
const HEAVY: f32 = 0.25;

/// How everything is drawn.
#[derive(Clone, Copy)]
pub struct Setting {
    pub room: Room,
    pub dark: bool,
    pub page: [u8; 3],
    pub ink: [u8; 3],
    pub faces: Faces,
    pub words: Words,
    pub korean: bool,
    /// Whether its owner asked for less motion: then nothing moves but what a hand moves.
    pub quiet: bool,
}

/// What a hand did since the last picture, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    /// How far, and in how many seconds.
    pub moved: [f32; 2],
    pub within: f32,
    pub touched: Option<[f32; 2]>,
    /// How far a touch ran a machine on.
    pub pushed: f32,
}

/// The moment a picture is asked of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    /// A figure stacked up for the first time.
    Stacks { figure: Figure, at: f32 },
    /// A figure so many seconds after it was last seen, and what a hand has of it.
    Stands {
        figure: Figure,
        after: f32,
        touch: Touch,
        hand: Option<Hand>,
    },
    /// The figure that comes is stacked up as the page's hand has it from then on.
    Turns {
        from: Figure,
        to: Figure,
        at: f32,
        hand: Option<Hand>,
    },
}

/// Makes the figures, which takes longer than a picture may: many can be made at once, away from what draws them.
#[derive(Clone)]
pub struct Maker {
    gpu: Gpu,
    setting: Setting,
}

/// A figure that has not been drawn yet.
pub struct Made {
    figure: Figure,
    thing: Box<dyn Thing>,
    sheets: TextureView,
}

impl Maker {
    pub fn new(gpu: Gpu, setting: Setting) -> Self {
        Self { gpu, setting }
    }

    pub fn make(&self, figure: Figure) -> Made {
        let Self { gpu, setting } = self;
        let thing = thing(gpu, figure, setting.room.grid(), setting.dark);
        let sheets = sheets(gpu, setting, figure, thing.look().kinds());
        Made {
            figure,
            thing,
            sheets,
        }
    }
}

/// A figure, and what is kept of it from one moment to the next.
struct Own {
    thing: Box<dyn Thing>,
    sheets: TextureView,
    seen: Seen,
    play: Play,
    /// How fast it follows a hand, in points a second.
    goes: [f32; 2],
    time: f32,
}

/// How much of itself is left to what goes by as much less as a room is larger than this.
fn less(room: Room, than: f32) -> f32 {
    (than / room.size[0].min(room.size[1])).min(1.)
}

impl Own {
    /// `along` is how far it goes for each point.
    fn follows(&mut self, touch: &Touch, along: f32) {
        let Touch { moved, within, .. } = *touch;
        if within == 0. {
            return;
        }
        let speed = moved.map(|far| far / within);
        let most = (FOLLOWS / speed[0].hypot(speed[1])).min(1.);
        let keeps = (-within / HEAVY).exp();
        for (goes, speed) in self.goes.iter_mut().zip(speed) {
            *goes = speed * most + (*goes - speed * most) * keeps;
        }
        let by = self.goes.map(|speed| speed * within * along);
        self.thing.moved(&mut self.play, by);
    }
}

/// Draws the figures, and keeps what each has of its own.
pub struct Art {
    gpu: Gpu,
    setting: Setting,
    grid: Grid,
    stage: Stage,
    press: Press,
    paper: Paper,
    own: [Option<Own>; Figure::ALL.len()],
    /// The blocks on their way, and out of which figure into which; the first figure comes out of nowhere.
    flight: Option<(Option<Figure>, Figure, Flight)>,
}

impl Art {
    pub fn new(maker: Maker) -> Self {
        let Maker { gpu, setting } = maker;
        let grid = setting.room.grid();
        let size = [grid.cols, grid.rows].map(|side| side as u32);
        Self {
            stage: Stage::new(&gpu, size),
            press: Press::new(&gpu, size),
            paper: Paper::new(&gpu, &grid, setting.page, setting.ink),
            own: Default::default(),
            flight: None,
            gpu,
            setting,
            grid,
        }
    }

    /// How many points of the screen a picture has each way.
    pub fn size(&self) -> [u32; 2] {
        [self.grid.cols, self.grid.rows].map(|side| (side * self.grid.dots) as u32)
    }

    fn encoder(&self) -> CommandEncoder {
        let of = CommandEncoderDescriptor::default();
        self.gpu.device.create_command_encoder(&of)
    }

    fn send(&self, encoder: CommandEncoder) -> Option<SubmissionIndex> {
        self.gpu.queue.submit([encoder.finish()])
    }

    fn lay(&self, encoder: &mut CommandEncoder, own: &mut Own) {
        let beat = (own.time * BEATS_A_SECOND).round() as i64;
        let scene = own.thing.scene(&mut own.play, own.time);
        self.stage.light(encoder, &scene);
        drop(scene);
        let (light, look) = (self.stage.lit(), own.thing.look());
        (self.press).lay(encoder, light, (&self.grid, look), &mut own.seen, beat);
    }

    fn unseen(&self) -> Seen {
        let size = [self.grid.cols, self.grid.rows].map(|side| side as u32);
        Seen::new(&self.gpu, size)
    }

    /// Takes a figure in, and draws it once where nobody sees: a turn starts from what was drawn last.
    pub fn take(&mut self, made: Made) {
        let Made {
            figure,
            thing,
            sheets,
        } = made;
        let mut own = Own {
            thing,
            sheets,
            seen: self.unseen(),
            play: Play::default(),
            goes: [0.; 2],
            time: STARTS,
        };
        let mut encoder = self.encoder();
        self.lay(&mut encoder, &mut own);
        self.send(encoder);
        self.own[figure as usize] = Some(own);
    }

    fn blocks(&self, figure: Figure) -> Option<Vec<Block>> {
        let own = self.own[figure as usize].as_ref()?;
        let kinds = self.gpu.read(&own.seen.laid);
        Some(cut(&kinds, self.grid.cols, self.grid.fine))
    }

    /// Draws a figure where nobody sees, as the page's hand has it and with nothing of how it stood before.
    fn give(&mut self, figure: Figure, hand: Hand) -> Option<()> {
        let mut own = self.own[figure as usize].take()?;
        own.seen = self.unseen();
        own.play.hand = Some(hand);
        let mut encoder = self.encoder();
        self.lay(&mut encoder, &mut own);
        self.send(encoder);
        self.own[figure as usize] = Some(own);
        Some(())
    }

    fn fly(&mut self, from: Option<Figure>, to: Figure, hand: Option<Hand>) -> Option<()> {
        let flies = (self.flight.as_ref()).is_some_and(|(a, b, _)| (*a, *b) == (from, to));
        if flies {
            return Some(());
        }
        for own in self.own.iter_mut().flatten() {
            own.goes = [0.; 2];
        }
        if let Some(hand) = hand {
            self.give(to, hand)?;
        }
        let blocks = match from {
            None => stacked(&self.blocks(to)?),
            Some(from) => {
                let seed = to as i32 * 5 + from as i32;
                let (from, to) = (self.blocks(from)?, self.blocks(to)?);
                turned(&from, &to, &self.grid, seed)
            }
        };
        let bytes = bytemuck::cast_slice(&blocks);
        let flight = Flight {
            blocks: self.gpu.buffer("blocks", bytes, BufferUsages::VERTEX),
            many: blocks.len() as u32,
            unseen: unseen(&blocks, &self.grid),
        };
        self.flight = Some((from, to, flight));
        Some(())
    }

    fn sheets(&self, figure: Figure) -> Option<&TextureView> {
        Some(&self.own[figure as usize].as_ref()?.sheets)
    }

    /// Paints a moment into a texture of `PICTURE`'s format and `size`, and answers the work to wait for. Nothing is painted
    /// before every figure of the moment is here.
    pub fn picture(&mut self, moment: &Moment, into: &TextureView) -> Option<SubmissionIndex> {
        let (from, to, at, hand) = match *moment {
            Moment::Stacks { figure, at } => (None, figure, at, None),
            Moment::Turns { from, to, at, hand } => (Some(from), to, at, hand),
            Moment::Stands {
                figure,
                after,
                touch,
                hand,
            } => {
                self.flight = None;
                return self.stands(figure, after, &touch, hand, into);
            }
        };
        self.fly(from, to, hand)?;
        let (_, _, flight) = self.flight.as_ref()?;
        let after = self.sheets(to)?;
        let sheets = from.map_or(Some(after), |from| self.sheets(from))?;
        let mut encoder = self.encoder();
        let when = (from.is_none(), at);
        (self.paper).flying(&mut encoder, into, flight, [sheets, after], when);
        self.send(encoder)
    }

    fn stands(
        &mut self,
        figure: Figure,
        after: f32,
        touch: &Touch,
        hand: Option<Hand>,
        into: &TextureView,
    ) -> Option<SubmissionIndex> {
        let mut own = self.own[figure as usize].take()?;
        let room = self.setting.room;
        let slower = match figure {
            Figure::Pay => 1.,
            _ => less(room, AS_MADE),
        };
        own.time += after * slower;
        own.play.push += touch.pushed * slower;
        own.play.hand = hand;
        own.follows(touch, less(room, GOES_ALONG) * slower);
        if let Some(at) = touch.touched {
            own.thing.touched(&mut own.play, at, own.time);
        }
        let beat = (own.time * BEATS_A_SECOND) as i64;
        let beat = (!self.setting.quiet).then_some(beat);
        let mut encoder = self.encoder();
        self.lay(&mut encoder, &mut own);
        let kinds = view(&own.seen.laid);
        (self.paper).standing(&mut encoder, into, &kinds, &own.sheets, beat);
        self.own[figure as usize] = Some(own);
        self.send(encoder)
    }
}
