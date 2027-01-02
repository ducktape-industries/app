//! What plays along a line of time and its view steers: a video (`video.rs`), and a picture that moves
//! (`wire::Plays`). What a view asks of one waits here until it is drawn; where a picture is goes to its view
//! as it begins, at each second of it and as it stands; and what goes along with one
//! (`wire::Follows::plays`) learns here how far it is. A picture itself is at one moment wherever it is
//! drawn, which the app's cache of them sees to (`pictures/rasters.rs`).

use super::pictures::{self, RasterKey};
use super::*;
use crate::runtime::revised::{Revised, asked_of_what_plays};
use gpui_kit::{Moves, WeakEntity};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Weak;
use std::time::Duration;

const A_SECOND: Duration = Duration::from_secs(1);
/// The least time to the next word on a picture, however near its next second is.
const TOLD_APART: Duration = Duration::from_millis(100);
/// How long what moves smoothly looks the same.
const SMOOTH: Duration = Duration::from_millis(33);

/// What was asked of a tree's videos and pictures and not done yet, and its pictures that are drawn.
#[derive(Default)]
pub(super) struct Plays {
    pub(super) asked: Revised<wire::PlayCommand>,
    pictures: HashMap<AuthoredPath, Picture>,
}

struct Picture {
    key: RasterKey,
    image: Weak<RenderImage>,
    told: Rc<Cell<Option<Told>>>,
}

/// What a view heard last of a picture that moves.
#[derive(Clone, Copy, PartialEq)]
struct Told {
    goes: bool,
    second: u64,
    lasts: Duration,
}

/// How far something has played, and whether it goes on by itself.
pub(super) struct Reached {
    pub(super) at: Duration,
    pub(super) lasts: Duration,
    pub(super) goes: bool,
}

impl Reached {
    pub(super) fn share(&self) -> f32 {
        match self.lasts.is_zero() {
            true => 0.,
            false => self.at.div_duration_f32(self.lasts).clamp(0., 1.),
        }
    }

    /// When a line as wide as the window next looks otherwise, a pixel on; under Reduce Motion no oftener
    /// than its time is told.
    pub(super) fn moves(&self, window: &Window, cx: &App) -> Option<Moves> {
        let across = f32::from(window.viewport_size().width) * window.scale_factor();
        let a_pixel = self.lasts.div_f32(across.max(1.));
        let moves = match (cx.reduce_motion(), a_pixel > SMOOTH) {
            (true, _) => Moves::After(a_pixel.max(A_SECOND)),
            (false, true) => Moves::After(a_pixel),
            (false, false) => Moves::Smoothly,
        };
        self.goes.then_some(moves)
    }
}

/// How far a picture is, and whether it goes on wherever its window is the active one; none for one
/// that does not move.
fn reached_by(image: &RenderImage, key: RasterKey, clock: Duration, cx: &App) -> Option<Reached> {
    let now = image.played_to(clock)?;
    let may_move = !cx.reduce_motion() || pictures::was_asked_to_move(key, cx);
    Some(Reached {
        at: now.at,
        lasts: now.lasts,
        goes: !now.is_held && may_move,
    })
}

fn millis(time: Duration) -> u64 {
    time.as_millis().try_into().unwrap_or(u64::MAX)
}

fn says(reached: Option<Reached>) -> wire::MediaState {
    let state = wire::MediaState {
        status: wire::MediaStatus::Live,
        ..Default::default()
    };
    let Some(reached) = reached else {
        return state;
    };
    wire::MediaState {
        playback: match reached.goes {
            true => wire::Playback::Playing,
            false => wire::Playback::Idle,
        },
        at_ms: millis(reached.at),
        length_ms: millis(reached.lasts),
        ..state
    }
}

impl Plays {
    /// Holds what `node`'s frame asks of it until it is drawn.
    pub(super) fn hears(&mut self, node: &wire::Node, path: &AuthoredPath, given: &Given) {
        if let Some((revision, commands)) = asked_of_what_plays(node) {
            let commands = given.to_what_plays(path, commands);
            self.asked.heard(path, revision, commands);
        }
    }

    pub(super) fn take(&mut self, path: &AuthoredPath) -> Vec<wire::PlayCommand> {
        self.asked.take(path)
    }

    /// Forgets what its pictures were and what was told of them: drawn again, they are new.
    pub(super) fn pictures_go(&mut self) {
        self.pictures.clear();
    }
}

impl ViewTree {
    /// Lets go of what a frame took from the tree.
    pub(super) fn plays_what_is_placed(&mut self) {
        let is_picture = |path: &AuthoredPath| self.placed.has(path, &placed::Opens::Picture);
        let is_video = |path: &AuthoredPath| self.placed.has(path, &placed::Opens::Video);
        (self.plays.asked).retain(|path| is_picture(path) || is_video(path));
        (self.plays.pictures).retain(|path, _| is_picture(path));
    }

    /// Has the picture being drawn, whose raster is `image`, do what its view asks of it, and answers what
    /// tells the view where it is.
    pub(super) fn steers(
        &mut self,
        node: &wire::Node,
        key: RasterKey,
        image: &Arc<RenderImage>,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let wire::Node::Image {
            plays: Some(plays), ..
        } = node
        else {
            return None;
        };
        if !self.places(node) {
            return None;
        }
        let path = self.authored_path.clone();
        for command in self.plays.take(&path) {
            match command {
                wire::PlayCommand::GoTo { at_ms } => {
                    pictures::go_to(key, Duration::from_millis(at_ms), cx)
                }
                wire::PlayCommand::Hold => pictures::asks(key, true, cx),
                wire::PlayCommand::GoOn => pictures::asks(key, false, cx),
            }
        }
        let was = self.plays.pictures.remove(&path);
        let was = was.filter(|was| was.key.is_of_the_same_picture(key));
        let drawn = Arc::downgrade(image);
        let is_as_it_was = was.as_ref().is_some_and(|was| was.image.ptr_eq(&drawn));
        if !is_as_it_was {
            let tree = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = tree.update(cx, |tree, cx| tree.touch_followers(cx));
            });
        }
        let told = was.map(|was| was.told).unwrap_or_default();
        let picture = Picture {
            key,
            image: drawn,
            told: told.clone(),
        };
        self.plays.pictures.insert(path, picture);
        let hears = Hears {
            view: cx.entity().downgrade(),
            handler: plays.on_state?,
            key,
            image: image.clone(),
            told,
        };
        Some(hears.tells())
    }

    /// How far the video or the picture under `id` that is nearest the node being drawn has played.
    pub(super) fn reached(
        &self,
        id: &wire::ElementIdWire,
        window: &Window,
        cx: &App,
    ) -> Option<Reached> {
        let playing = self.plays.pictures.keys().chain(self.videos.playing());
        let path = layout::nearest(id, &self.authored_path, playing)?;
        let Some(picture) = self.plays.pictures.get(path) else {
            return self.videos.reached(path, cx);
        };
        let image = picture.image.upgrade()?;
        let reached = reached_by(&image, picture.key, window.draw_clock(), cx)?;
        Some(Reached {
            goes: reached.goes && window.is_window_active(),
            ..reached
        })
    }
}

/// The view that hears of a picture, as that is drawn.
#[derive(Clone)]
struct Hears {
    view: WeakEntity<ViewTree>,
    handler: u32,
    key: RasterKey,
    image: Arc<RenderImage>,
    told: Rc<Cell<Option<Told>>>,
}

impl Hears {
    /// A part of its own, drawn again at each second of the picture.
    fn tells(self) -> impl IntoElement + use<> {
        let part = gpui_kit::part(move |_, _| {
            let hears = self.clone();
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    if let Some(rests) = hears.of_now(window, cx) {
                        window.moves(bounds, Moves::After(rests));
                    }
                },
            )
            .size_full()
            .showing(gpui_kit::Shows::Nothing)
        });
        div().absolute().inset_0().child(part)
    }

    /// Tells what the view has not heard, and answers how long that then holds. Behind another window a
    /// picture stands for a moment and by nobody's word, so nothing is told of it there.
    fn of_now(&self, window: &Window, cx: &mut App) -> Option<Duration> {
        let reached = reached_by(&self.image, self.key, window.draw_clock(), cx);
        let goes = reached.as_ref().is_some_and(|reached| reached.goes);
        if goes && !window.is_window_active() {
            return None;
        }
        let now = reached.as_ref().map(|reached| Told {
            goes,
            second: reached.at.as_secs(),
            lasts: reached.lasts,
        });
        let rests = (reached.as_ref())
            .filter(|reached| goes && reached.lasts > A_SECOND)
            .map(|reached| {
                let second = Duration::from_secs(reached.at.as_secs() + 1);
                let next = second.min(reached.lasts);
                next.saturating_sub(reached.at).max(TOLD_APART)
            });
        if self.told.replace(now) != now {
            let (handler, state) = (self.handler, says(reached));
            let _ = (self.view).update(cx, |_, cx| {
                cx.emit(wire::Event::Media { handler, state });
            });
        }
        rests
    }
}
