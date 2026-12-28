//! What the figures are held to on whatever draws here, Mesa's own renderer where there is no graphics processor.

use std::pin::pin;
use std::task::{Context, Poll, Waker};

use wgpu::{
    BackendOptions, Backends, BufferDescriptor, Color, DeviceDescriptor, Extent3d, Instance,
    InstanceDescriptor, InstanceFlags, Limits, LoadOp, MapMode, MemoryBudgetThresholds,
    RequestAdapterOptions, TexelCopyBufferInfo, TexelCopyBufferLayout, Texture, TextureDescriptor,
    TextureDimension, TextureUsages,
};

use super::*;

const FACES: Faces = Faces {
    sans: include_bytes!("../../../assets/fonts/Geist-Regular.ttf"),
    mono: include_bytes!("../../../assets/fonts/GeistMono-Regular.ttf"),
    korean: include_bytes!("../../../assets/fonts/Pretendard-Regular.otf"),
    korean_bold: include_bytes!("../../../assets/fonts/Pretendard-Bold.otf"),
};
fn words() -> Words {
    let print = |words: &[&str]| words.iter().map(|&word| word.to_owned()).collect();
    Words {
        names: print(&["HUMAN", "AGENT"]),
        talk: print(&["which page?", "the second one", "on it"]),
        loads: print(&["chat", "pages", "code"]),
        code: print(&["- retry(3)", "merge ask", "}"]),
    }
}
/// Two pictures that are to be one may differ in this share of their points: letters shift by a cell's edge as a block lands.
const SAME: f32 = 0.01;
const OTHER: f32 = 0.03;
/// How long the last roll's tape takes to run out once the page let go of it, up to a beat on which nothing hangs.
const RUNS_OUT: f32 = 3.2;

/// What the app's first window, which fills a 16 inch display, gives a page.
const LARGE: Room = Room {
    size: [1200., 1005.],
    scale: 1.,
    wide: true,
    tape: [300., 36.],
};
/// What a window of 960 by 640 points gives a page.
const SMALL: Room = Room {
    size: [488., 566.],
    ..LARGE
};
const PHONE: Room = Room {
    size: [402., 420.],
    scale: 2.,
    wide: false,
    tape: [360., 36.],
};
const MAC: Room = Room {
    size: [488., 600.],
    scale: 2.,
    wide: true,
    tape: [300., 36.],
};

fn waited<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        match work.as_mut().poll(&mut cx) {
            Poll::Ready(done) => return done,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

fn gpu() -> Gpu {
    let instance = Instance::new(InstanceDescriptor {
        backends: Backends::all(),
        flags: InstanceFlags::empty(),
        memory_budget_thresholds: MemoryBudgetThresholds::default(),
        backend_options: BackendOptions::default(),
        display: None,
    });
    let asked = RequestAdapterOptions::default();
    let adapter = waited(instance.request_adapter(&asked)).unwrap();
    let limits = Limits::downlevel_webgl2_defaults();
    let asked = DeviceDescriptor {
        required_limits: limits.using_resolution(adapter.limits()),
        ..DeviceDescriptor::default()
    };
    let (device, queue) = waited(adapter.request_device(&asked)).unwrap();
    Gpu { device, queue }
}

/// A page's room with its figures, and the texture they are painted into.
struct Seen {
    art: Art,
    texture: Texture,
}

impl Seen {
    fn new(gpu: &Gpu, figures: &[Figure]) -> Self {
        Self::on(gpu, figures, PHONE, true)
    }

    fn on(gpu: &Gpu, figures: &[Figure], room: Room, dark: bool) -> Self {
        let (night, paper) = ([0x19, 0x19, 0x1A], [0xF9, 0xF8, 0xF5]);
        let [page, ink] = if dark { [night, paper] } else { [paper, night] };
        let maker = Maker::new(
            gpu.clone(),
            Setting {
                room,
                dark,
                page,
                ink,
                faces: FACES,
                words: words(),
                korean: false,
                quiet: true,
            },
        );
        let mut art = Art::new(maker.clone());
        for figure in figures {
            art.take(maker.make(*figure));
        }
        let [width, height] = art.size();
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: PICTURE,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self { art, texture }
    }

    /// How light every point of a moment is.
    fn at(&mut self, moment: Moment) -> Vec<u8> {
        let gpu = self.art.gpu.clone();
        let painted = self.art.picture(&moment, &view(&self.texture));
        assert!(painted.is_some(), "{moment:?} is not painted");
        let Extent3d { width, height, .. } = self.texture.size();
        let row = (width * 4).next_multiple_of(256);
        let buffer = gpu.device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(row * height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.art.encoder();
        let into = TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        };
        encoder.copy_texture_to_buffer(self.texture.as_image_copy(), into, self.texture.size());
        let work = self.art.send(encoder);
        buffer.map_async(MapMode::Read, .., |_| {});
        assert!(gpu.finishes(work), "the device is gone");
        let bytes = buffer.get_mapped_range(..).unwrap();
        let rows = bytes.chunks_exact(row as usize);
        rows.flat_map(|row| row[..width as usize * 4].chunks_exact(4))
            .map(|point| point[1])
            .collect()
    }
}

fn stands(figure: Figure) -> Moment {
    Moment::Stands {
        figure,
        after: 0.,
        touch: Touch::default(),
        hand: None,
    }
}

/// The share of points that are lighter or darker in one than in the other.
fn apart(one: &[u8], other: &[u8]) -> f32 {
    let differ = one.iter().zip(other);
    let differ = differ.filter(|(one, other)| one.abs_diff(**other) > 64);
    differ.count() as f32 / one.len() as f32
}

#[test]
fn a_turn_goes_from_what_stands_to_what_will_stand() {
    let gpu = gpu();
    for (from, to) in [
        (Figure::Roll, Figure::Pond),
        (Figure::Track, Figure::Engine),
    ] {
        let mut seen = Seen::new(&gpu, &[from, to]);
        let before = seen.at(stands(from));
        let [starts, midway, ends] = [0., 0.5, 1.].map(|part| {
            seen.at(Moment::Turns {
                from,
                to,
                at: part * TURNS,
                hand: None,
            })
        });
        let after = seen.at(stands(to));
        let [starts, ends] = [apart(&before, &starts), apart(&ends, &after)];
        assert!(
            starts < SAME,
            "{from:?} jumps as it begins to fall: {starts}"
        );
        assert!(ends < SAME, "{to:?} jumps as it comes to stand: {ends}");
        assert!(apart(&before, &midway) > OTHER, "{from:?} never fell");
        assert!(apart(&midway, &after) > OTHER, "{to:?} was there already");
    }
}

#[test]
fn the_last_roll_comes_with_its_tape_as_the_page_holds_it() {
    let (from, to) = (Figure::Engine, Figure::Pay);
    let mut seen = Seen::new(&gpu(), &[from, to]);
    let [_, left] = PHONE.tape_hangs();
    let hand = Some(Hand {
        long: left,
        torn: 0.,
    });
    let held = Moment::Stands {
        figure: to,
        after: 0.,
        touch: Touch::default(),
        hand,
    };
    let out = seen.at(stands(to));
    for again in [false, true] {
        let comes = seen.at(Moment::Turns {
            from,
            to,
            at: TURNS,
            hand,
        });
        let jumps = apart(&comes, &seen.at(held));
        assert!(jumps < SAME, "its tape jumps, again {again}: {jumps}");
        assert!(apart(&comes, &out) > SAME, "it comes with its tape out");
        for after in [0., RUNS_OUT] {
            seen.at(Moment::Stands {
                figure: to,
                after,
                touch: Touch::default(),
                hand: None,
            });
        }
    }
}

#[test]
fn the_first_figure_stacks_up_to_what_stands() {
    let mut seen = Seen::new(&gpu(), &[Figure::Roll]);
    let figure = Figure::Roll;
    let [nothing, all] = [0., STACKS].map(|at| seen.at(Moment::Stacks { figure, at }));
    let after = seen.at(stands(figure));
    let jumps = apart(&all, &after);
    assert!(jumps < SAME, "it jumps as the last block lands: {jumps}");
    assert!(apart(&nothing, &after) > OTHER, "it was there already");
}

#[test]
fn a_hand_moves_every_figure_it_can_take() {
    let gpu = gpu();
    for figure in Figure::ALL {
        let mut seen = Seen::new(&gpu, &[figure]);
        let before = seen.at(stands(figure));
        let pulled = Moment::Stands {
            figure,
            after: 0.,
            touch: Touch {
                moved: [90., 0.],
                within: 1.,
                ..Touch::default()
            },
            hand: None,
        };
        let moved = apart(&before, &seen.at(pulled));
        assert!(moved > OTHER, "{figure:?} does not follow: {moved}");
        let still = apart(&seen.at(stands(figure)), &seen.at(stands(figure)));
        assert!(still < SAME, "{figure:?} moves by itself: {still}");
    }
}

#[test]
fn what_the_device_refuses_is_told_and_ends_nothing() {
    let gpu = gpu();
    let refused = gpu.tries(|| gpu.texture("no size", [0, 4], PICTURE));
    assert!(refused.is_err(), "{refused:?}");
    let made = gpu.tries(|| gpu.texture("some size", [4, 4], PICTURE));
    assert!(made.is_ok(), "{made:?}");
    let module = gpu.module("kinds", include_str!("kinds.wgsl"));
    let refused = gpu.tries(|| {
        let numbers = ["everywhere", "told"];
        gpu.filler(&module, numbers, &[], PICTURE, false)
            .get_bind_group_layout(0)
    });
    assert!(refused.is_err(), "a pipeline it refused is used");
}

/// Light that flashes can bring on a seizure. WCAG 2.3.1 lets no more than a quarter of what an eye takes in at once, 341 by 256 points,
/// flash together more than three times in a second; it does not count what is finer than a place.
const MAY_FLASH: f32 = 0.25;
const AT_ONCE: [usize; 2] = [341, 256];
const TURNS_OF_THREE_FLASHES: usize = 6;
const PLACE: usize = 4;

fn across(room: Room) -> [usize; 2] {
    room.size.map(|side| side as usize / PLACE)
}

/// How light each place is, as light adds up.
fn places(seen: &[u8], room: Room) -> Vec<f32> {
    let light: Vec<f32> = (0..=u8::MAX)
        .map(|point| ((f32::from(point) / 255. + 0.055) / 1.055).powf(2.4))
        .collect();
    let (side, row) = (PLACE * room.scale as usize, room.size[0] * room.scale);
    let ([wide, tall], many) = (across(room), (side * side) as f32);
    let mut places = vec![0.; wide * tall];
    for (y, row) in seen
        .chunks_exact(row as usize)
        .take(tall * side)
        .enumerate()
    {
        for (x, point) in row[..wide * side].iter().enumerate() {
            places[y / side * wide + x / side] += light[usize::from(*point)] / many;
        }
    }
    places
}

/// Which way a place turns at each picture, by a tenth of all light or more: 1 as it goes lighter after it went darker, -1 as it goes
/// darker again.
fn swings(light: impl Iterator<Item = f32>) -> Vec<i8> {
    let (mut last, mut way) = (None, 0);
    let swing = |now: f32| {
        let from = *last.get_or_insert(now);
        let goes = (now - from).signum() as i8;
        let counts = ((now - from).abs() >= 0.1) & (now.min(from) < 0.8);
        let turns = counts & (goes == -way);
        if counts | (goes == way) {
            last = Some(now);
        }
        if counts {
            way = goes;
        }
        i8::from(turns) * goes
    };
    light.map(swing).collect()
}

/// The largest share of what an eye takes in that turns the same way in one picture, of what flashes too often around it, where a second
/// shows so many pictures.
fn flashes(pictures: &[Vec<f32>], room: Room, a_second: f32) -> f32 {
    let half = (a_second / 2.) as usize;
    let size = across(room);
    let all: Vec<Vec<i8>> = (0..size[0] * size[1])
        .map(|place| swings(pictures.iter().map(|picture| picture[place])))
        .collect();
    let often = |place: &[i8], at: usize| {
        let second = at.saturating_sub(half)..place.len().min(at + half);
        let turns = place[second].iter().filter(|swing| **swing != 0);
        turns.count() > TURNS_OF_THREE_FLASHES
    };
    let every = (0..pictures.len()).flat_map(|at| [(at, 1), (at, -1)]);
    let together = every.map(|(at, goes)| {
        let one = |place: &Vec<i8>| (place[at] == goes) && often(place, at);
        largest(&all.iter().map(one).collect::<Vec<bool>>(), size)
    });
    together.fold(0., f32::max)
}

/// The share that is set of the part of `AT_ONCE`'s size where most is.
fn largest(set: &[bool], [wide, tall]: [usize; 2]) -> f32 {
    let eye = AT_ONCE.map(|side| side / PLACE);
    let [over, down] = [eye[0].min(wide), eye[1].min(tall)];
    let line = wide + 1;
    let mut sums = vec![0_i32; line * (tall + 1)];
    for (i, one) in set.iter().enumerate() {
        let to = (i / wide + 1) * line + i % wide + 1;
        sums[to] = i32::from(*one) + sums[to - 1] + sums[to - line] - sums[to - line - 1];
    }
    let part = |(x, y): (usize, usize)| {
        let row = |y: usize| sums[y * line + x + over] - sums[y * line + x];
        row(y + down) - row(y)
    };
    let parts = (0..=tall - down).flat_map(|y| (0..=wide - over).map(move |x| (x, y)));
    parts.map(part).max().unwrap() as f32 / (eye[0] * eye[1]) as f32
}

#[test]
fn a_flash_is_told_from_what_changes_once() {
    let [wide, tall] = across(MAC);
    let film = |light: fn(usize) -> f32| {
        let pictures = (0..60).map(|at| vec![light(at); wide * tall]);
        flashes(&pictures.collect::<Vec<_>>(), MAC, 60.)
    };
    assert_eq!(film(|at| f32::from(at > 30)), 0.);
    assert_eq!(film(|at| 0.05 * (at % 2) as f32), 0.);
    assert_eq!(film(|at| (at / 5 % 2) as f32), 1.);
}

#[test]
fn no_turn_flashes_more_than_an_eye_can_bear() {
    let mut seen = Seen::on(&gpu(), &[Figure::Pond, Figure::Track], LARGE, false);
    let many = (TURNS / HURRIES * PICTURES_A_SECOND) as usize;
    let turns = [(Figure::Track, Figure::Pond), (Figure::Pond, Figure::Track)];
    let moments = turns.into_iter().flat_map(|(from, to)| {
        (0..many).map(move |i| Moment::Turns {
            from,
            to,
            at: i as f32 / PICTURES_A_SECOND * HURRIES,
            hand: None,
        })
    });
    let pictures: Vec<_> = moments
        .map(|moment| places(&seen.at(moment), LARGE))
        .collect();
    let flashes = flashes(&pictures, LARGE, PICTURES_A_SECOND);
    assert!(flashes < MAY_FLASH, "{flashes}");
}

/// A page that is taken this far into its turn, there and back without end.
fn rubbed(film: &[Vec<f32>], [from, to]: [f32; 2]) -> f32 {
    let (falls, stands) = ((to - from) / HELD_GOES, (to - from) / GOES_BACK);
    let pictures = (0..135).map(|i| {
        let after = i as f32 / PICTURES_A_SECOND % (falls + stands);
        let at = match after < falls {
            true => from + after * HELD_GOES,
            false => to - (after - falls) * GOES_BACK,
        };
        let nth = at / HELD_UNTIL * (film.len() - 1) as f32;
        film[nth.round() as usize].clone()
    });
    flashes(&pictures.collect::<Vec<_>>(), LARGE, PICTURES_A_SECOND)
}

#[test]
fn no_page_that_is_rubbed_flashes_more_than_an_eye_can_bear() {
    let (from, to) = (Figure::Pond, Figure::Track);
    let mut seen = Seen::on(&gpu(), &[from, to], LARGE, false);
    let film: Vec<_> = (0..=85)
        .map(|i| Moment::Turns {
            from,
            to,
            at: i as f32 / 85. * HELD_UNTIL,
            hand: None,
        })
        .map(|moment| places(&seen.at(moment), LARGE))
        .collect();
    for part in [[0., HELD_UNTIL], [0.24, HELD_UNTIL], [0.12, 0.16]] {
        let flashes = rubbed(&film, part);
        assert!(flashes < MAY_FLASH, "{part:?}: {flashes}");
    }
}

/// What flashes in a room as large as a 4K screen gives takes too long to look for here. A Mac showed that a figure there flashes over the
/// limit at the pace it was made for, and at this one does not.
#[test]
fn in_a_larger_room_a_figure_goes_slower_by_as_much() {
    let gpu = gpu();
    let figure = Figure::Track;
    let goes = |side: f32| {
        let room = Room {
            size: [side; 2],
            ..LARGE
        };
        let mut seen = Seen::on(&gpu, &[figure], room, false);
        seen.at(Moment::Stands {
            figure,
            after: 1.,
            touch: Touch {
                moved: [100., 0.],
                pushed: 1.,
                within: 1.,
                ..Touch::default()
            },
            hand: None,
        });
        let own = seen.art.own[figure as usize].as_ref().unwrap();
        [own.time - STARTS, own.play.push, own.play.yaw.abs()]
    };
    let [made, larger] = [AS_MADE, AS_MADE * 2.].map(goes);
    assert_eq!(made[..2], [1., 1.]);
    for (made, larger) in made.into_iter().zip(larger) {
        assert!(larger > 0.);
        assert!(larger * 2. < made * 1.001, "{larger} after {made}");
    }
}

/// A shade that lies at the step between two prints trembles while what it lies on turns, on the wound tape by this much.
const TREMBLES: f32 = 0.035;
/// The first of a few beats on which nothing hangs.
const NOTHING_HANGS: i64 = 4;

/// A few cells each way, the whole of them in one light.
struct Lit {
    gpu: Gpu,
    grid: Grid,
    press: Press,
    light: Texture,
}

impl Lit {
    const SIDE: usize = 64;
    const SIZE: [u32; 2] = [Self::SIDE as u32; 2];

    fn new() -> Self {
        let gpu = gpu();
        let room = Room {
            size: [Self::SIDE as f32; 2],
            ..LARGE
        };
        Self {
            grid: room.grid(),
            press: Press::new(&gpu, Self::SIZE),
            light: gpu.texture("light", Self::SIZE, stage::LIGHT),
            gpu,
        }
    }

    /// Which kind each of them is at a beat, as light as this.
    fn laid(&self, look: &seen::Look, own: &mut seen::Seen, beat: i64, shade: f32) -> Vec<u8> {
        let shade = Color {
            r: f64::from(shade),
            ..Color::WHITE
        };
        let (gpu, light) = (&self.gpu, view(&self.light));
        let mut encoder = (gpu.device).create_command_encoder(&CommandEncoderDescriptor::default());
        drop(gpu::filling(
            &mut encoder,
            &light,
            None,
            LoadOp::Clear(shade),
        ));
        (self.press).lay(&mut encoder, &light, (&self.grid, look), own, beat);
        gpu.queue.submit([encoder.finish()]);
        gpu.read(&own.laid)
    }
}

#[test]
fn a_shade_that_trembles_at_a_step_keeps_its_print() {
    let lit = Lit::new();
    for dark in [false, true] {
        let roll = thing(&lit.gpu, Figure::Roll, lit.grid, dark);
        let fit = roll.look().fit;
        for (step, _) in fit.steps {
            let mut own = seen::Seen::new(&lit.gpu, Lit::SIZE);
            let mut beat = NOTHING_HANGS;
            let mut printed = |ink: f32| {
                let spread = if dark { ink } else { 1. - ink };
                let shade = fit.range[0] + spread * (fit.range[1] - fit.range[0]);
                let kinds = lit.laid(roll.look(), &mut own, beat, shade);
                beat += 1;
                kinds[Lit::SIDE * Lit::SIDE / 2 + Lit::SIDE / 2]
            };
            let [stood, less, more, gone] =
                [1., -1., 1., -2.].map(|by| printed(step + by * TREMBLES));
            assert_eq!([less, more], [stood; 2], "dark {dark}, at {step}");
            assert_ne!(gone, stood, "dark {dark}, past {step}");
        }
    }
}

/// So many beats that runs of tiles have hung at either edge.
const BEATS: i64 = 70;

#[test]
fn what_hangs_at_the_edge_of_a_lit_pond_is_no_empty_box() {
    let lit = Lit::new();
    let pond = thing(&lit.gpu, Figure::Pond, lit.grid, false);
    let mut own = seen::Seen::new(&lit.gpu, Lit::SIZE);
    for beat in 0..BEATS {
        let kinds = lit.laid(pond.look(), &mut own, beat, 0.);
        assert!(!kinds.is_empty() && !kinds.contains(&0), "at {beat}");
    }
}

/// How many pictures a second a hand is followed in.
const FOLLOWED: f32 = 24.;

#[test]
fn no_hand_makes_a_figure_flash_more_than_an_eye_can_bear() {
    let mut seen = Seen::on(&gpu(), &[Figure::Engine], SMALL, false);
    let shaken = (0..54).map(|i| Moment::Stands {
        figure: Figure::Engine,
        after: 0.,
        touch: Touch {
            moved: [if i / 3 % 2 == 0 { 400. } else { -400. }, 0.],
            within: 1. / FOLLOWED,
            ..Touch::default()
        },
        hand: None,
    });
    let pictures: Vec<_> = shaken
        .map(|moment| places(&seen.at(moment), SMALL))
        .collect();
    let flashes = flashes(&pictures, SMALL, FOLLOWED);
    assert!(flashes < MAY_FLASH, "{flashes}");
}
