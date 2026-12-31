//! The camera and microphone pieces (`wire::Node::Camera`,
//! `wire::Node::Microphone`) on this host, and every call the rest of the
//! app makes into the av feature. With feature `av` a camera piece is a
//! `ducktape_av::Camera` and a microphone piece a `ducktape_av::Meter`
//! (crates/av, where every device call and every OS's words live), one
//! per node, kept from the frame that first has the node to the frame that
//! no longer does, wherever a frame puts it (its device released then, at
//! once), and made again when its kind or device changes, but for a microphone
//! that publishes: the voice I/O holds its device, so another one is picked there
//! and the track goes on. A view opens a
//! device once, where it places the piece, drawn or not (`placed.rs`). Without it each
//! piece says the build has none, and the methods are unknown requests
//! (the kernel has no arm for them). A camera or microphone opens only for
//! a view the person allowed it, asked when the view first draws one
//! (`runtime::devices`); what a press commanded meanwhile waits for the
//! answer. A microphone that publishes is up without one, muted, so who is
//! in a call is heard of whatever they answer; one the view muted opens no
//! device, and so is not asked for. A screen takes a press to open and a choice for that
//! opening alone, from the system picker or, without one, the app's consent card.
//! - the tree: `ViewTree::run_camera`, `run_screen` and `run_microphone`
//!   open a piece and change it as its frame arrives, [`ViewTree::camera`]
//!   and [`ViewTree::microphone`] draw it, [`Media::retain`] keeps a frame's
//!   pieces, and [`ViewTree::release_media`] closes them all when the view stops;
//! - the methods: [`cameras`] and [`microphones`] answer `camera.devices`
//!   and `microphone.devices`, [`chime`] `microphone.chime`
//!   (`runtime/kernel.rs`); [`settings_page`] is the system's page
//!   `host.show` brings up for a refused device, which the shell opens.

use super::*;
#[cfg(not(feature = "av"))]
use crate::locale::Words;
use crate::runtime::Press;
#[cfg(feature = "av")]
use crate::runtime::devices::{self, Device};
#[cfg(feature = "av")]
use crate::runtime::revised::Revised;
#[cfg(feature = "av")]
use ducktape_locale::Phrase;
use ducktape_locale::Tongue;
#[cfg(feature = "av")]
use std::collections::BTreeSet;
#[cfg(feature = "av")]
use view_wire::methods::{self, refusal};

/// The system's page `host.show` brings up for a refused camera's or
/// microphone's settings place, where this host has one (macOS's privacy
/// panes, iOS's page of the app:
/// `ducktape_av::settings_page`), as a refused device's state says
/// (`MediaState::opens_settings`). The shell hands it to the system. The
/// reader's account is the shell's own place, no page of the system's.
pub fn settings_page(place: &view_wire::methods::Place) -> Option<&'static str> {
    #[cfg(feature = "av")]
    return match place {
        methods::Place::Account | methods::Place::AddDevice | methods::Place::Page(_) => None,
        methods::Place::CameraSettings => ducktape_av::settings_page(ducktape_av::Kind::Camera),
        methods::Place::MicrophoneSettings => {
            ducktape_av::settings_page(ducktape_av::Kind::Microphone)
        }
    };
    #[cfg(not(feature = "av"))]
    {
        let _ = place;
        None
    }
}

/// `camera.devices`: the cameras listed now, each with which way it
/// looks; listed on a blocking thread (each camera's node is opened to
/// ask what it is), never the window's.
#[cfg(feature = "av")]
pub async fn cameras(t: Tongue) -> Result<Vec<u8>, wire::Error> {
    #[cfg(not(feature = "browser"))]
    return blocking(move || listed_cameras(ducktape_av::cameras(), t)).await;
    #[cfg(feature = "browser")]
    listed_cameras(ducktape_av::cameras().await, t)
}

#[cfg(feature = "av")]
fn listed_cameras(
    found: Result<Vec<ducktape_av::CameraDevice>, String>,
    t: Tongue,
) -> Result<Vec<u8>, wire::Error> {
    let found = found.map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))?;
    let listed: Vec<methods::CameraDevice> = found
        .into_iter()
        .map(|camera| {
            let (id, name, default) = device(camera.device, t);
            let facing = match camera.facing {
                ducktape_av::Facing::Front => methods::Facing::Front,
                ducktape_av::Facing::Back => methods::Facing::Back,
                ducktape_av::Facing::External => methods::Facing::External,
            };
            methods::CameraDevice {
                id,
                name,
                default,
                facing,
            }
        })
        .collect();
    Ok(wire::encode(&listed))
}

/// `microphone.devices`: the microphones and speakers listed now, each
/// with what it is; listed on a blocking thread, never the window's.
#[cfg(feature = "av")]
pub async fn microphones(t: Tongue) -> Result<Vec<u8>, wire::Error> {
    #[cfg(not(feature = "browser"))]
    return blocking(move || listed_microphones(ducktape_av::audio_devices(), t)).await;
    #[cfg(feature = "browser")]
    listed_microphones(ducktape_av::audio_devices().await, t)
}

#[cfg(feature = "av")]
type AudioDevices = (Vec<ducktape_av::AudioDevice>, Vec<ducktape_av::AudioDevice>);

#[cfg(feature = "av")]
fn listed_microphones(
    found: Result<AudioDevices, String>,
    t: Tongue,
) -> Result<Vec<u8>, wire::Error> {
    let (inputs, outputs) = found.map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))?;
    let listed = |found: Vec<ducktape_av::AudioDevice>| {
        found
            .into_iter()
            .map(|audio| {
                let (id, name, default) = device(audio.device, t);
                let kind = match audio.kind {
                    ducktape_av::AudioKind::Speaker => methods::AudioKind::Speaker,
                    ducktape_av::AudioKind::Earpiece => methods::AudioKind::Earpiece,
                    ducktape_av::AudioKind::Headphones => methods::AudioKind::Headphones,
                    ducktape_av::AudioKind::Other => methods::AudioKind::Other,
                };
                methods::AudioDevice {
                    id,
                    name,
                    default,
                    kind,
                }
            })
            .collect()
    };
    Ok(wire::encode(&methods::AudioDevices {
        inputs: listed(inputs),
        outputs: listed(outputs),
    }))
}

/// `microphone.chime`: the test chime on `output` (the system's speaker
/// when `None`), answered once it has sounded; played on a blocking
/// thread, apart from any microphone piece.
#[cfg(feature = "av")]
pub async fn chime(output: Option<String>) -> Result<Vec<u8>, wire::Error> {
    #[cfg(not(feature = "browser"))]
    return blocking(move || {
        ducktape_av::play_chime(output.as_deref())
            .map(|()| Vec::new())
            .map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))
    })
    .await;
    #[cfg(feature = "browser")]
    ducktape_av::play_chime(output)
        .await
        .map(|()| Vec::new())
        .map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))
}

#[cfg(all(feature = "av", feature = "browser"))]
pub async fn sound(
    name: String,
    mut chunks: futures::channel::mpsc::Receiver<Vec<u8>>,
) -> Result<Vec<u8>, wire::Error> {
    use futures::StreamExt as _;
    let fault = |error| wire::Error::new(refusal::HOST_FAULT, error);
    let mut bytes = Vec::new();
    while let Some(chunk) = chunks.next().await {
        bytes.extend(chunk);
    }
    let unread = |why: Phrase| fault(why.english().to_string());
    let mut sound = ducktape_av::Sound::open(&name, std::io::Cursor::new(bytes)).map_err(unread)?;
    let mut samples = Vec::new();
    while let Some(more) = sound.next_samples().map_err(unread)? {
        samples.extend(more);
    }
    ducktape_av::play_sound(None, samples, sound.rate())
        .await
        .map(|()| Vec::new())
        .map_err(fault)
}

#[cfg(all(feature = "av", not(feature = "browser")))]
pub async fn sound(
    name: String,
    chunks: futures::channel::mpsc::Receiver<Vec<u8>>,
) -> Result<Vec<u8>, wire::Error> {
    let (_stops_the_sound_when_dropped, stopping) = ducktape_av::stopping();
    blocking(move || {
        let fault = |error| wire::Error::new(refusal::HOST_FAULT, error);
        let read = ChunksRead::of(futures::StreamExt::map(chunks, Ok));
        let sound = ducktape_av::Sound::open(&name, read)
            .map_err(|why| fault(why.english().to_string()))?;
        ducktape_av::play_sound_file(None, sound, stopping)
            .map(|()| Vec::new())
            .map_err(fault)
    })
    .await
}

/// A sound file's chunks as the decoder reads them, each taken from the
/// fetch as the one before it is used up; the end of the fetch is the end
/// of the file.
#[cfg(all(feature = "av", not(feature = "browser")))]
pub(super) struct ChunksRead {
    chunks: std::sync::Mutex<futures::stream::BoxStream<'static, Result<Vec<u8>, Phrase>>>,
    held: std::io::Cursor<Vec<u8>>,
}

#[cfg(all(feature = "av", not(feature = "browser")))]
impl ChunksRead {
    pub(super) fn of(
        chunks: impl futures::Stream<Item = Result<Vec<u8>, Phrase>> + Send + 'static,
    ) -> Self {
        Self {
            chunks: std::sync::Mutex::new(Box::pin(chunks)),
            held: std::io::Cursor::new(Vec::new()),
        }
    }
}

#[cfg(all(feature = "av", not(feature = "browser")))]
impl std::io::Read for ChunksRead {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        use futures::StreamExt as _;
        loop {
            let read = self.held.read(into)?;
            let answered = read > 0 || into.is_empty();
            if answered {
                return Ok(read);
            }
            let chunks = self.chunks.get_mut().expect("a sound's chunks");
            match futures::executor::block_on(chunks.next()) {
                Some(Ok(chunk)) => self.held = std::io::Cursor::new(chunk),
                Some(Err(why)) => return Err(std::io::Error::other(ducktape_locale::Told(why))),
                None => return Ok(0),
            }
        }
    }
}

#[cfg(all(feature = "av", not(feature = "browser")))]
async fn blocking(
    answer: impl FnOnce() -> Result<Vec<u8>, wire::Error> + Send + 'static,
) -> Result<Vec<u8>, wire::Error> {
    rt::task::blocking(answer)
        .await
        .unwrap_or_else(|error| Err(wire::Error::new(refusal::HOST_FAULT, error.to_string())))
}

#[cfg(feature = "av")]
pub(super) const READS_NO_FILES: Phrase = crate::sentences::this_window_reads_no_files;

#[cfg(feature = "av")]
fn device(found: ducktape_av::Device, t: Tongue) -> (String, String, bool) {
    (
        found.id,
        crate::runtime::shown_title(&found.name.said(t)),
        found.default,
    )
}

/// What of the person's is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnNow {
    pub camera: bool,
    pub microphone: bool,
    pub screen: bool,
}

impl OnNow {
    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            camera: self.camera | other.camera,
            microphone: self.microphone | other.microphone,
            screen: self.screen | other.screen,
        }
    }
}

/// A device a view opened has started, stopped or failed.
pub struct DeviceMoved;

impl EventEmitter<DeviceMoved> for ViewTree {}

#[derive(Default)]
pub(super) struct Media {
    #[cfg(feature = "av")]
    pieces: HashMap<AuthoredPath, Piece>,
    #[cfg(feature = "av")]
    commands: Revised<wire::MicCommand>,
    #[cfg(feature = "av")]
    press: Option<Press>,
    #[cfg(feature = "av")]
    asking: Option<gpui_kit::Task<()>>,
    #[cfg(feature = "av")]
    grants: Option<gpui_kit::Task<()>>,
}

#[cfg(feature = "av")]
impl supplies::Supplies {
    fn permits(&self, needs: Option<Device>) -> bool {
        needs.is_none_or(|device| {
            self.asker
                .as_ref()
                .is_some_and(|asker| asker.allows(device))
        })
    }
}

#[cfg(feature = "av")]
struct Source {
    kind: ducktape_av::Kind,
    needs: Option<Device>,
    device: Option<String>,
    publishing: bool,
}

#[cfg(feature = "av")]
impl Source {
    /// A microphone that publishes: its track is up whatever the person answers, muted until they
    /// let the view have the device, and whichever device they pick, so others hear of who is there.
    fn is_fed(&self) -> bool {
        self.publishing && self.kind == ducktape_av::Kind::Microphone
    }
}

/// What the person says of the device a piece needs; one that needs none has their leave.
#[cfg(feature = "av")]
#[derive(Clone, Copy, PartialEq)]
enum Leave {
    Given,
    Asking,
    Refused,
}

#[cfg(feature = "av")]
struct Piece {
    opened: Opened,
    leave: Leave,
    needs: Option<Device>,
    device: Option<String>,
    monitor: bool,
    publishing: bool,
    on_state: Option<u32>,
    on_level: Option<u32>,
    told: wire::MediaState,
    has_moved: bool,
    kept: Kept,
    _state: Option<Subscription>,
    _level: Option<Subscription>,
    _release: Option<ducktape_av::Release>,
}

#[cfg(feature = "av")]
enum Opened {
    Camera(Entity<ducktape_av::Camera>),
    Screen(Entity<ducktape_av::Camera>),
    Meter(Entity<ducktape_av::Meter>),
    Closed(ducktape_av::Kind),
}

#[cfg(feature = "av")]
impl Opened {
    fn kind(&self) -> ducktape_av::Kind {
        match self {
            Opened::Camera(_) => ducktape_av::Kind::Camera,
            Opened::Screen(_) => ducktape_av::Kind::Screen,
            Opened::Meter(_) => ducktape_av::Kind::Microphone,
            Opened::Closed(kind) => *kind,
        }
    }

    fn holds_a_device(&self) -> bool {
        !matches!(self, Opened::Closed(_))
    }

    fn is(&self, device: gpui_kit::EntityId) -> bool {
        match self {
            Opened::Camera(camera) | Opened::Screen(camera) => camera.entity_id() == device,
            Opened::Meter(meter) => meter.entity_id() == device,
            Opened::Closed(_) => false,
        }
    }
}

#[cfg(feature = "av")]
fn failed(why: Phrase, t: Tongue) -> wire::MediaState {
    wire::MediaState {
        status: wire::MediaStatus::Failed,
        detail: why.said(t).to_string(),
        ..Default::default()
    }
}

#[cfg(feature = "av")]
#[derive(Default)]
struct Kept(std::cell::RefCell<Option<(ducktape_av::Taken, wire::Taken)>>);

#[cfg(feature = "av")]
impl Kept {
    fn held(&self, holds: &Holds, taken: &ducktape_av::Taken) -> Option<wire::Taken> {
        let mut kept = self.0.borrow_mut();
        let another = (kept.as_ref())
            .is_none_or(|(before, _)| !std::sync::Arc::ptr_eq(&before.bytes, &taken.bytes));
        if another {
            let name = "recording.ogg".to_owned();
            let bytes = taken.bytes.clone();
            let file = holds(Box::new(crate::files::InMemory { name, bytes }));
            *kept = Some((taken.clone(), wire::Taken { file, ms: taken.ms }));
        }
        kept.as_ref().map(|(_, held)| held.clone())
    }
}

#[cfg(feature = "av")]
fn needs_a_press(command: &wire::MicCommand) -> bool {
    match command {
        wire::MicCommand::Record { .. } | wire::MicCommand::Take => true,
        wire::MicCommand::Keep | wire::MicCommand::Stop => false,
    }
}

#[cfg(feature = "av")]
fn publishes(publish: &Option<methods::LiveTrack>) -> bool {
    cfg!(feature = "call") && publish.is_some()
}

#[cfg(feature = "av")]
impl Leave {
    /// Whether a closed piece opens now: what closed it, the person or another piece that has its
    /// device, is over.
    fn may_open(self, permitted: bool, is_free: bool) -> bool {
        match self {
            Leave::Given => is_free,
            Leave::Asking | Leave::Refused => permitted,
        }
    }
}

#[cfg(feature = "av")]
impl Piece {
    fn is_on(&self) -> bool {
        let is_a_microphone = self.opened.kind() == ducktape_av::Kind::Microphone;
        let is_muted = is_a_microphone && self.publishing && self.needs.is_none();
        let is_live = self.told.status == wire::MediaStatus::Live;
        let is_open = self.opened.holds_a_device() && self.leave == Leave::Given;
        is_open && is_live && !is_muted
    }

    /// Whether what the view commands of the microphone goes nowhere.
    fn takes_no_commands(&self) -> bool {
        match self.leave {
            Leave::Given => !self.opened.holds_a_device(),
            Leave::Asking => false,
            Leave::Refused => true,
        }
    }

    fn steer(
        &mut self,
        node: &wire::Node,
        commands: &mut Revised<wire::MicCommand>,
        path: &AuthoredPath,
        pressed: bool,
        cx: &mut gpui_kit::App,
    ) {
        let wire::Node::Microphone {
            device,
            output,
            monitor,
            publish,
            ..
        } = node
        else {
            return;
        };
        let opens_another = self.device != *device || self.publishing != publishes(publish);
        if opens_another {
            return;
        }
        self.monitor = *monitor && (self.monitor || pressed);
        let monitor = self.monitor;
        let (Opened::Meter(meter), Leave::Given) = (&self.opened, self.leave) else {
            return;
        };
        meter.update(cx, |meter, _| {
            meter.set_output(output.clone());
            meter.set_monitor(monitor);
            for command in commands.take(path) {
                match command {
                    wire::MicCommand::Record { seconds } => meter.record(seconds),
                    wire::MicCommand::Take => meter.take(),
                    wire::MicCommand::Keep => meter.keep(),
                    wire::MicCommand::Stop => meter.stop(),
                }
            }
        });
    }
}

impl Media {
    /// Holds what `node`'s frame commands of its microphone until the microphone takes it, which
    /// may be after the person's answer. What only a press may start is held if its own frame came
    /// with one.
    #[cfg(feature = "av")]
    fn hold(&mut self, node: &wire::Node, path: &AuthoredPath) {
        if let wire::Node::Microphone {
            revision, commands, ..
        } = node
        {
            let mut commands = commands.clone();
            commands.retain(|command| self.press.is_some() || !needs_a_press(command));
            self.commands.heard(path, *revision, &commands);
        }
    }

    #[cfg(feature = "av")]
    fn steer(&mut self, node: &wire::Node, path: &AuthoredPath, cx: &mut gpui_kit::App) {
        if let Some(piece) = self.pieces.get_mut(path) {
            piece.steer(node, &mut self.commands, path, self.press.is_some(), cx);
        }
    }

    #[cfg(feature = "av")]
    fn captured(&self, path: &AuthoredPath) -> Option<Entity<ducktape_av::Camera>> {
        match &self.pieces.get(path)?.opened {
            Opened::Camera(camera) | Opened::Screen(camera) => Some(camera.clone()),
            _ => None,
        }
    }

    pub(super) fn carries(&mut self, from: &AuthoredPath, to: &AuthoredPath) {
        #[cfg(feature = "av")]
        {
            self.commands.carries(from, to);
            if let Some(mut piece) = self.pieces.remove(from) {
                piece.has_moved = true;
                self.pieces.insert(to.clone(), piece);
            }
        }
        let _ = (from, to);
    }

    #[cfg(feature = "av")]
    fn piece_of(&self, device: gpui_kit::EntityId) -> Option<(&AuthoredPath, &Piece)> {
        let mut pieces = self.pieces.iter();
        pieces.find(|(_, piece)| piece.opened.is(device))
    }

    pub(super) fn retain(&mut self, placed: &placed::Placed) {
        #[cfg(feature = "av")]
        {
            let kept = |path: &AuthoredPath| placed.has(path, &placed::Opens::Device);
            self.pieces.retain(|path, _| kept(path));
            self.commands.retain(kept);
            let waits = |piece: &Piece| piece.leave == Leave::Asking;
            if !self.pieces.values().any(waits) {
                self.asking = None;
            }
        }
        let _ = placed;
    }

    pub(super) fn release(&mut self) {
        #[cfg(feature = "av")]
        {
            self.pieces.clear();
            self.asking = None;
            self.grants = None;
        }
    }

    #[cfg(feature = "av")]
    fn next_ask(&mut self, supplies: &supplies::Supplies) -> BTreeSet<Device> {
        let waiting = self
            .pieces
            .values()
            .filter(|piece| piece.leave == Leave::Asking);
        let asked: BTreeSet<Device> = waiting
            .filter(|piece| !supplies.permits(piece.needs))
            .filter_map(|piece| piece.needs)
            .collect();
        if asked.is_empty() {
            self.asking = None;
        }
        asked
    }

    #[cfg(feature = "av")]
    fn paths_where(&self, holds: impl Fn(&Piece) -> bool) -> Vec<AuthoredPath> {
        self.pieces
            .iter()
            .filter(|(_, piece)| holds(piece))
            .map(|(path, _)| path.clone())
            .collect()
    }

    #[cfg(feature = "call")]
    pub(super) fn last_told(&self, path: &AuthoredPath) -> Option<(u32, wire::MediaState)> {
        let piece = self.pieces.get(path)?;
        Some((piece.on_state?, piece.told.clone()))
    }

    #[cfg(feature = "call")]
    pub(super) fn meter(&self, path: &AuthoredPath) -> Option<&Entity<ducktape_av::Meter>> {
        match &self.pieces.get(path)?.opened {
            Opened::Meter(meter) => Some(meter),
            _ => None,
        }
    }

    #[cfg(feature = "av")]
    fn refusal(
        &mut self,
        path: &AuthoredPath,
        kind: ducktape_av::Kind,
        device: &Option<String>,
    ) -> Option<Phrase> {
        let open_elsewhere = self.pieces.iter().any(|(at, piece)| {
            at != path
                && piece.opened.kind() == kind
                && piece.device == *device
                && piece.opened.holds_a_device()
        });
        if open_elsewhere {
            return Some(crate::sentences::this_screen_is_already_using);
        }
        if kind == ducktape_av::Kind::Screen {
            let press = self.press.take().filter(Press::fresh);
            if !press.is_some_and(|press| press.spend()) {
                return Some(crate::sentences::screen_is_shared_only_when);
            }
        }
        None
    }
}

impl ViewTree {
    /// A screen spends the very same press the frame's requests may spend.
    pub(crate) fn set_press(&mut self, press: Option<Press>) {
        #[cfg(feature = "av")]
        {
            self.media.press = press.filter(Press::fresh);
        }
        #[cfg(not(feature = "av"))]
        let _ = press;
    }

    pub(crate) fn with_devices(
        mut self,
        asker: crate::runtime::devices::Asker,
        press: Option<Press>,
    ) -> Self {
        self.set_press(press);
        #[cfg(any(feature = "av", feature = "web"))]
        {
            self.supplies.asker = Some(asker);
        }
        #[cfg(not(any(feature = "av", feature = "web")))]
        let _ = asker;
        self
    }

    #[cfg(feature = "av")]
    pub(crate) fn on_now(&self) -> OnNow {
        let mut on = OnNow::default();
        for piece in self.media.pieces.values().filter(|piece| piece.is_on()) {
            match piece.opened.kind() {
                ducktape_av::Kind::Camera => on.camera = true,
                ducktape_av::Kind::Microphone => on.microphone = true,
                ducktape_av::Kind::Screen => on.screen = true,
            }
        }
        on
    }

    #[cfg(not(feature = "av"))]
    pub(crate) fn on_now(&self) -> OnNow {
        OnNow::default()
    }

    /// The view stopped while its tree stays (a stand-in over it): every
    /// camera and microphone it opened closes, and every track ends.
    pub fn release_media(&mut self, cx: &mut Context<Self>) {
        self.media.release();
        self.videos.release();
        self.sounds.release();
        self.calls.release();
        self.touch_voices(cx);
    }

    pub(super) fn camera(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Camera { id, style, .. } = node else {
            unreachable!()
        };
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .overflow_hidden();
        if !self.places(node) {
            return element.into_any_element();
        }
        #[cfg(feature = "av")]
        let element = element.children(self.drawn_picture(cx));
        #[cfg(not(feature = "av"))]
        let element = { placeholder(element, say!(Tongue::of(cx), this_build_has_no_camera)) };
        element.into_any_element()
    }

    pub(super) fn screen(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Screen { id, style, .. } = node else {
            unreachable!()
        };
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .overflow_hidden();
        if !self.places(node) {
            return element.into_any_element();
        }
        #[cfg(feature = "av")]
        let element = element.children(self.drawn_picture(cx));
        #[cfg(not(feature = "av"))]
        let element = { placeholder(element, say!(Tongue::of(cx), this_build_shares_no_screen)) };
        element.into_any_element()
    }

    pub(super) fn microphone(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Microphone { id, style, .. } = node else {
            unreachable!()
        };
        let style = self.style(*style);
        let element = div()
            .refine_style(&style)
            .id(native_id(id))
            .overflow_hidden();
        if !self.places(node) {
            return element.into_any_element();
        }
        #[cfg(feature = "av")]
        let element = {
            let color = style.text.color.unwrap_or(window.text_style().color);
            element.children(self.drawn_meter(color, cx))
        };
        #[cfg(not(feature = "av"))]
        let element = {
            let _ = window;
            placeholder(element, say!(Tongue::of(cx), this_build_has_no_microphone))
        };
        element.into_any_element()
    }

    #[cfg(feature = "av")]
    fn ask_for_what_waits(&mut self, cx: &mut Context<Self>) {
        let drawn = self.media.pieces.get(&self.authored_path);
        if drawn.is_some_and(|piece| piece.leave == Leave::Asking) {
            self.ask_for_devices(cx);
        }
    }

    #[cfg(feature = "av")]
    fn drawn_picture(&mut self, cx: &mut Context<Self>) -> Option<Entity<ducktape_av::Camera>> {
        self.ask_for_what_waits(cx);
        self.media.captured(&self.authored_path)
    }

    #[cfg(feature = "av")]
    fn drawn_meter(
        &mut self,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ducktape_av::Meter>> {
        self.ask_for_what_waits(cx);
        let Opened::Meter(meter) = &self.media.pieces.get(&self.authored_path)?.opened else {
            return None;
        };
        let meter = meter.clone();
        meter.update(cx, |meter, cx| meter.set_color(color, cx));
        Some(meter)
    }

    #[cfg(feature = "av")]
    fn ask_for_devices(&mut self, cx: &mut Context<Self>) {
        let Some(asker) = self.supplies.asker.clone() else {
            return;
        };
        if self.media.asking.is_some() {
            return;
        }
        self.media.asking = Some(cx.spawn(async move |this, cx| {
            while let Ok(asked) = this.update(cx, |tree, _| tree.media.next_ask(&tree.supplies)) {
                if asked.is_empty() {
                    return;
                }
                let allowed = asker.ask(&asked).await;
                let told = this.update(cx, |tree, cx| tree.devices_answered(&asked, allowed, cx));
                if told.is_err() {
                    return;
                }
            }
        }));
    }

    #[cfg(feature = "av")]
    fn devices_answered(
        &mut self,
        asked: &BTreeSet<Device>,
        allowed: bool,
        cx: &mut Context<Self>,
    ) {
        if allowed {
            return self.run_undrawn(cx);
        }
        let refused = self.media.paths_where(|piece| {
            piece.leave == Leave::Asking && piece.needs.is_some_and(|needs| asked.contains(&needs))
        });
        self.not_allowed(&refused, devices::not_allowed, cx);
    }

    #[cfg(feature = "av")]
    fn follow_grants(&mut self, cx: &mut Context<Self>) {
        let Some(asker) = &self.supplies.asker else {
            return;
        };
        if self.media.grants.is_some() {
            return;
        }
        let mut moved = asker.moved();
        self.media.grants = Some(cx.spawn(async move |this, cx| {
            while moved.changed().await.is_ok() {
                let heard = this.update(cx, |tree, cx| tree.grants_moved(cx));
                if heard.is_err() {
                    return;
                }
            }
        }));
    }

    #[cfg(feature = "av")]
    fn grants_moved(&mut self, cx: &mut Context<Self>) {
        let supplies = &self.supplies;
        let taken_back = self.media.paths_where(|piece| {
            let is_open = piece.opened.holds_a_device() && piece.leave == Leave::Given;
            is_open && !supplies.permits(piece.needs)
        });
        self.not_allowed(&taken_back, devices::taken_back, cx);
        self.run_undrawn(cx);
    }

    #[cfg(feature = "av")]
    fn not_allowed(
        &mut self,
        paths: &[AuthoredPath],
        why: fn(Device) -> Phrase,
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            let Some(piece) = self.media.pieces.get_mut(path) else {
                continue;
            };
            let Some(device) = piece.needs else {
                continue;
            };
            piece.leave = Leave::Refused;
            let is_fed = piece.publishing && matches!(piece.opened, Opened::Meter(_));
            if !is_fed {
                piece.opened = Opened::Closed(piece.opened.kind());
                piece._state = None;
                piece._level = None;
                piece._release = None;
                self.calls.unpublish(path);
            }
            self.tell(path, failed(why(device), Tongue::of(cx)), cx);
        }
        self.touch_all(paths, cx);
    }

    #[cfg(feature = "av")]
    fn piece(
        &mut self,
        path: &AuthoredPath,
        source: Source,
        on_state: Option<u32>,
        make: impl FnOnce(&supplies::Supplies, &mut Context<Self>) -> Opened,
        cx: &mut Context<Self>,
    ) -> bool {
        if source.needs.is_some() {
            self.follow_grants(cx);
        }
        let permitted = self.supplies.permits(source.needs);
        let before = self.media.pieces.get(path);
        let changed = before.is_none_or(|piece| {
            piece.opened.kind() != source.kind
                || piece.device != source.device && !source.is_fed()
                || piece.publishing != source.publishing
        });
        let closed = before
            .filter(|piece| !piece.opened.holds_a_device())
            .map(|piece| piece.leave);
        let opening = changed || closed.is_some();
        if opening {
            let refusal = self.media.refusal(path, source.kind, &source.device);
            let opens_now =
                changed || closed.is_some_and(|leave| leave.may_open(permitted, refusal.is_none()));
            if opens_now {
                self.open(path, source, on_state, refusal, make, cx);
                return true;
            }
        }
        let piece = self.media.pieces.get_mut(path).expect("held above");
        piece.on_state = on_state;
        let picked_another = piece.device != source.device;
        piece.device = source.device;
        let begins_anew = std::mem::take(&mut piece.has_moved) | picked_another;
        let told = begins_anew.then(|| piece.told.clone());
        let needs_another = std::mem::replace(&mut piece.needs, source.needs) != source.needs;
        let leave = match (permitted, needs_another | picked_another) {
            (true, _) => Leave::Given,
            (false, true) => Leave::Asking,
            (false, false) => piece.leave,
        };
        let is_answered_otherwise = std::mem::replace(&mut piece.leave, leave) != leave;
        if let Some(told) = told {
            self.tell(path, told, cx);
        }
        if is_answered_otherwise {
            self.tell_leave(path, cx);
        }
        is_answered_otherwise
    }

    #[cfg(feature = "av")]
    fn open(
        &mut self,
        path: &AuthoredPath,
        source: Source,
        on_state: Option<u32>,
        refusal: Option<Phrase>,
        make: impl FnOnce(&supplies::Supplies, &mut Context<Self>) -> Opened,
        cx: &mut Context<Self>,
    ) {
        let has_leave = self.supplies.permits(source.needs);
        let leave = match has_leave || refusal.is_some() {
            true => Leave::Given,
            false => Leave::Asking,
        };
        let monitor = self.media.pieces.remove(path).is_some_and(|before| {
            let waited = !before.opened.holds_a_device() && before.leave == Leave::Asking;
            waited && before.opened.kind() == source.kind && before.monitor
        });
        let opens = refusal.is_none() && (has_leave || source.is_fed());
        let opened = match opens {
            true => make(&self.supplies, cx),
            false => Opened::Closed(source.kind),
        };
        let (_state, _level, _release) = match &opened {
            Opened::Camera(camera) | Opened::Screen(camera) => (
                Some(cx.subscribe(camera, |this, camera, state, cx| {
                    this.device_says(camera.entity_id(), state, cx)
                })),
                None,
                Some(camera.read(cx).release()),
            ),
            Opened::Meter(meter) => (
                Some(cx.subscribe(meter, |this, meter, state, cx| {
                    this.device_says(meter.entity_id(), state, cx)
                })),
                Some(
                    cx.subscribe(meter, |this, meter, loudest: &ducktape_av::Loudest, cx| {
                        this.level_told(meter.entity_id(), loudest, cx)
                    }),
                ),
                Some(meter.read(cx).release()),
            ),
            Opened::Closed(_) => (None, None, None),
        };
        let piece = Piece {
            opened,
            leave,
            needs: source.needs,
            device: source.device,
            monitor,
            publishing: source.publishing,
            on_state,
            on_level: None,
            told: wire::MediaState::default(),
            has_moved: false,
            kept: Kept::default(),
            _state,
            _level,
            _release,
        };
        self.media.pieces.insert(path.clone(), piece);
        match refusal {
            Some(why) => self.tell(path, failed(why, Tongue::of(cx)), cx),
            None if !has_leave => self.tell_leave(path, cx),
            None => {}
        }
    }

    /// Tells the view what the person's leave makes of a piece: one asked for starts, and one
    /// given is as its device says.
    #[cfg(feature = "av")]
    fn tell_leave(&mut self, path: &AuthoredPath, cx: &mut Context<Self>) {
        let Some(piece) = self.media.pieces.get(path) else {
            return;
        };
        match (&piece.leave, &piece.opened) {
            (Leave::Asking, _) => {
                let state = wire::MediaState {
                    status: wire::MediaStatus::Starting,
                    ..Default::default()
                };
                self.tell(path, state, cx)
            }
            (Leave::Given, Opened::Meter(meter)) => {
                let state = meter.read(cx).state().clone();
                self.device_told(path, &state, cx)
            }
            (Leave::Given | Leave::Refused, _) => {}
        }
    }

    #[cfg(feature = "av")]
    fn device_says(
        &mut self,
        device: gpui_kit::EntityId,
        state: &ducktape_av::State,
        cx: &mut Context<Self>,
    ) {
        let path = self.media.piece_of(device).map(|(path, _)| path.clone());
        if let Some(path) = path {
            self.device_told(&path, state, cx)
        }
    }

    /// What a piece's device says of itself, once the person lets the view have it.
    #[cfg(feature = "av")]
    fn device_told(
        &mut self,
        path: &AuthoredPath,
        state: &ducktape_av::State,
        cx: &mut Context<Self>,
    ) {
        let Some(piece) = self.media.pieces.get(path) else {
            return;
        };
        if piece.leave != Leave::Given {
            return;
        }
        let taken = state.taken.as_ref();
        let taken = taken.and_then(|taken| piece.kept.held(self.supplies.holds.as_ref()?, taken));
        let mut state = told(state, piece.opened.kind(), Tongue::of(cx));
        state.taken = taken;
        self.tell(path, state, cx)
    }

    #[cfg(feature = "av")]
    fn tell(&mut self, path: &AuthoredPath, mut state: wire::MediaState, cx: &mut Context<Self>) {
        let Some(piece) = self.media.pieces.get_mut(path) else {
            return;
        };
        let on_state = piece.on_state;
        let before = std::mem::replace(&mut piece.told, state.clone());
        if before.speaking != state.speaking {
            self.touch_voices(cx);
        }
        if before.status != state.status {
            cx.emit(DeviceMoved);
        }
        if let Some(handler) = on_state {
            self.calls.adorn(path, &mut state, Tongue::of(cx));
            cx.emit(wire::Event::Media { handler, state });
        }
    }

    #[cfg(feature = "av")]
    fn level_told(
        &mut self,
        device: gpui_kit::EntityId,
        loudest: &ducktape_av::Loudest,
        cx: &mut Context<Self>,
    ) {
        let piece = self.media.piece_of(device);
        let on_level = piece.and_then(|(_, piece)| piece.on_level);
        if let Some(handler) = on_level {
            let ducktape_av::Loudest { level, at_ms } = *loudest;
            cx.emit(wire::Event::Level {
                handler,
                level,
                at_ms,
            });
        }
    }

    #[cfg(feature = "av")]
    pub(super) fn run_camera(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> bool {
        let wire::Node::Camera {
            device,
            mirror,
            object_fit,
            on_state,
            publish,
            ..
        } = node
        else {
            unreachable!()
        };
        let mirror = *mirror;
        let fit = || super::pictures::primitive_object_fit(*object_fit);
        let opens = device.clone();
        let source = Source {
            kind: ducktape_av::Kind::Camera,
            needs: Some(Device::Camera),
            device: device.clone(),
            publishing: false,
        };
        let opened = self.piece(
            path,
            source,
            *on_state,
            |_, cx| Opened::Camera(cx.new(|cx| ducktape_av::Camera::new(opens, mirror, fit(), cx))),
            cx,
        );
        let Some(camera) = self.media.captured(path) else {
            return opened;
        };
        camera.update(cx, |camera, cx| {
            camera.set_mirror(mirror);
            camera.set_fit(fit(), cx);
        });
        #[cfg(feature = "call")]
        {
            let (publish, live) = (publish.as_ref(), self.supplies.live.as_ref());
            let kind = crate::backend::live::media::PictureKind::Camera;
            self.calls.camera(path, publish, &camera, live, kind, cx);
        }
        let _ = publish;
        opened
    }

    #[cfg(feature = "av")]
    pub(super) fn run_screen(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> bool {
        let wire::Node::Screen {
            object_fit,
            on_state,
            publish,
            audio,
            ..
        } = node
        else {
            unreachable!()
        };
        let audio = audio.as_ref().filter(|_| ducktape_av::SCREEN_SOUND);
        let sound = audio.is_some();
        let fit = || super::pictures::primitive_object_fit(*object_fit);
        let source = Source {
            kind: ducktape_av::Kind::Screen,
            needs: None,
            device: None,
            publishing: sound,
        };
        let opened = self.piece(
            path,
            source,
            *on_state,
            |supplies, cx| {
                let asker = supplies.asker.clone();
                let consent = async move {
                    let Some(asker) = asker else { return false };
                    asker.ask_screen(sound).await
                };
                #[cfg(not(test))]
                let source = ducktape_av::Screen::here();
                #[cfg(test)]
                let source = ducktape_av::Screen::test_display();
                Opened::Screen(
                    cx.new(|cx| ducktape_av::Camera::screen(source, fit(), sound, consent, cx)),
                )
            },
            cx,
        );
        let Some(screen) = self.media.captured(path) else {
            return opened;
        };
        screen.update(cx, |screen, cx| screen.set_fit(fit(), cx));
        #[cfg(feature = "call")]
        {
            let (publish, live) = (publish.as_ref(), self.supplies.live.as_ref());
            let kind = crate::backend::live::media::PictureKind::Screen;
            self.calls.camera(path, publish, &screen, live, kind, cx);
            self.calls.sound(path, audio, &screen, live, cx);
        }
        let _ = publish;
        opened
    }

    #[cfg(feature = "av")]
    pub(super) fn run_microphone(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> bool {
        let wire::Node::Microphone {
            device,
            output,
            on_state,
            publish,
            muted,
            on_level,
            ..
        } = node
        else {
            unreachable!()
        };
        self.media.hold(node, path);
        let (opens, plays) = (device.clone(), output.clone());
        let publishing = publishes(publish);
        let source = Source {
            kind: ducktape_av::Kind::Microphone,
            needs: (!(publishing && *muted)).then_some(Device::Microphone),
            device: device.clone(),
            publishing,
        };
        let opened = self.piece(
            path,
            source,
            *on_state,
            |_, cx| {
                let color = Hsla::default();
                Opened::Meter(cx.new(|cx| {
                    #[cfg(feature = "call")]
                    if publishing {
                        return ducktape_av::Meter::fed(color, cx).0;
                    }
                    ducktape_av::Meter::new(opens, plays, color, cx)
                }))
            },
            cx,
        );
        let piece = self.media.pieces.get_mut(path).expect("made above");
        piece.on_level = *on_level;
        #[cfg(feature = "call")]
        if let Opened::Meter(meter) = &piece.opened {
            let live = self.supplies.live.as_ref();
            let muted = *muted || piece.leave != Leave::Given;
            self.calls.microphone(path, node, meter, muted, live, cx);
        }
        if piece.takes_no_commands() {
            self.media.commands.take(path);
        }
        self.media.steer(node, path, cx);
        opened
    }

    /// The cameras and microphones this tree has open, in no order.
    #[cfg(all(feature = "av", any(test, feature = "test-support")))]
    pub fn media_for_test(
        &self,
    ) -> (
        Vec<Entity<ducktape_av::Camera>>,
        Vec<Entity<ducktape_av::Meter>>,
    ) {
        let mut cameras = Vec::new();
        let mut meters = Vec::new();
        for piece in self.media.pieces.values() {
            match &piece.opened {
                Opened::Camera(camera) | Opened::Screen(camera) => cameras.push(camera.clone()),
                Opened::Meter(meter) => meters.push(meter.clone()),
                Opened::Closed(_) => {}
            }
        }
        (cameras, meters)
    }
}

#[cfg(feature = "av")]
pub(super) fn told(
    state: &ducktape_av::State,
    kind: ducktape_av::Kind,
    t: Tongue,
) -> wire::MediaState {
    use crate::runtime::wire_line;
    use ducktape_av::{Playback, Status};
    let mut opens_settings = false;
    let (status, detail) = match &state.status {
        Status::Starting => (wire::MediaStatus::Starting, String::new()),
        Status::Live => (wire::MediaStatus::Live, String::new()),
        Status::Denied => {
            opens_settings = ducktape_av::settings_page(kind).is_some();
            (
                wire::MediaStatus::Denied,
                ducktape_av::allow(kind).said(t).to_string(),
            )
        }
        Status::Busy => (wire::MediaStatus::Busy, String::new()),
        Status::Gone(why) | Status::Paused(why) => {
            (wire::MediaStatus::Gone, why.said(t).to_string())
        }
        Status::NoDevice => match kind {
            ducktape_av::Kind::Screen => (wire::MediaStatus::Unsupported, String::new()),
            _ => (wire::MediaStatus::NoDevice, String::new()),
        },
        Status::Failed(why) => (wire::MediaStatus::Failed, why.said(t).to_string()),
    };
    let detail = wire_line(&detail);
    let speaker_problem = match &state.playback {
        Playback::Failed(why) => wire_line(&why.said(t)),
        Playback::Idle | Playback::Recording | Playback::Playing => String::new(),
    };
    wire::MediaState {
        status,
        device: crate::runtime::shown_title(&state.device.said(t)),
        playback: match &state.playback {
            Playback::Idle | Playback::Failed(_) => wire::Playback::Idle,
            Playback::Recording => wire::Playback::Recording,
            Playback::Playing => wire::Playback::Playing,
        },
        detail,
        speaking: state.speaking,
        opens_settings,
        monitor_stopped: state.monitor_stopped,
        track: Default::default(),
        audio: Default::default(),
        speaker_problem,
        taken: None,
        at_ms: 0,
        picture: state.picture,
        length_ms: 0,
    }
}

#[cfg(not(feature = "av"))]
fn placeholder(element: Stateful<Div>, line: Words) -> Stateful<Div> {
    element.flex().items_center().justify_center().child(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera_on(id: &str, device: Option<&str>, on_state: Option<u32>) -> wire::Node {
        wire::Node::Camera {
            id: wire::ElementIdWire::Name(id.into()),
            style: crate::render::plain_style(),
            device: device.map(Into::into),
            mirror: true,
            object_fit: wire::ImageObjectFit::Cover,
            on_state,
            publish: None,
        }
    }

    fn microphone_on(
        id: &str,
        device: Option<&str>,
        output: Option<&str>,
        monitor: bool,
        revision: u64,
        commands: Vec<wire::MicCommand>,
    ) -> wire::Node {
        wire::Node::Microphone {
            id: wire::ElementIdWire::Name(id.into()),
            style: crate::render::plain_style(),
            device: device.map(Into::into),
            output: output.map(Into::into),
            monitor,
            revision,
            commands,
            on_state: None,
            publish: None,
            muted: false,
            on_level: None,
        }
    }

    #[cfg(not(feature = "av"))]
    fn camera() -> wire::Node {
        camera_on("camera", None, None)
    }

    #[cfg(not(feature = "av"))]
    fn microphone() -> wire::Node {
        microphone_on("mic", None, None, false, 0, Vec::new())
    }

    fn holder(children: Vec<wire::Node>) -> wire::Node {
        within("root", children)
    }

    fn within(name: &str, children: Vec<wire::Node>) -> wire::Node {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(name.into())),
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            children,
        })
    }

    #[cfg(not(feature = "av"))]
    #[gpui_kit::test]
    fn a_build_without_av_draws_the_pieces_as_lines(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::px;
        cx.update(gpui_kit::init);
        let window = cx.open_window(gpui_kit::size(px(200.), px(100.)), |_, _| {
            ViewTree::new(holder(vec![camera(), microphone()]))
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    #[cfg(feature = "av")]
    type Drawn = (
        Entity<ViewTree>,
        gpui_kit::VisualTestContext,
        std::rc::Rc<std::cell::RefCell<Vec<wire::Event>>>,
    );

    #[cfg(feature = "av")]
    fn drawn(children: Vec<wire::Node>, cx: &mut gpui_kit::TestAppContext) -> Drawn {
        let asker = devices::Asker::new("net#1", "allowed", 1);
        let both = [Device::Camera, Device::Microphone].into();
        devices::grants().allow(asker.view(), &both);
        drawn_for(asker, children, cx)
    }

    #[cfg(feature = "av")]
    fn drawn_for(
        asker: devices::Asker,
        children: Vec<wire::Node>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Drawn {
        drawn_at(asker, children, false, cx)
    }

    #[cfg(feature = "av")]
    fn drawn_at(
        asker: devices::Asker,
        children: Vec<wire::Node>,
        pressed: bool,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Drawn {
        use gpui_kit::px;
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(holder(children)).with_devices(asker, pressed.then(Press::now))
        });
        let tree = window.root(cx).unwrap();
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let into = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                into.borrow_mut().push(event.clone())
            })
            .detach()
        });
        cx.update(|cx| tree.update(cx, |tree, cx| tree.run_undrawn(cx)));
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
        (tree, native, heard)
    }

    #[cfg(feature = "av")]
    struct Pane {
        tree: Entity<ViewTree>,
        covered: bool,
    }

    #[cfg(feature = "av")]
    impl gpui_kit::Render for Pane {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            let shown = (!self.covered).then(|| gpui_kit::AnyView::from(self.tree.clone()));
            div().size_full().children(shown)
        }
    }

    #[cfg(feature = "av")]
    fn covered(
        asker: devices::Asker,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (Entity<ViewTree>, Entity<Pane>) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let size = gpui_kit::size(gpui_kit::px(400.), gpui_kit::px(300.));
        let window = cx.open_window(size, |_, cx| Pane {
            tree: cx.new(|_| ViewTree::new(holder(Vec::new())).with_devices(asker, None)),
            covered: true,
        });
        let pane = window.root(cx).unwrap();
        let tree = pane.read_with(cx, |pane, _| pane.tree.clone());
        (tree, pane)
    }

    #[cfg(feature = "av")]
    fn arrives(
        tree: &Entity<ViewTree>,
        children: Vec<wire::Node>,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        tree.update(cx, |tree, cx| tree.replace(holder(children), &[], cx));
        cx.run_until_parked();
    }

    #[cfg(feature = "av")]
    fn held(tree: &Entity<ViewTree>, cx: &gpui_kit::TestAppContext) -> (usize, usize) {
        let (cameras, meters) = tree.read_with(cx, |tree, _| tree.media_for_test());
        (cameras.len(), meters.len())
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_device_the_person_allowed_opens_as_its_tree_arrives_undrawn(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let asker = devices::Asker::new("net#1", "allowed", 1);
        let both = [Device::Camera, Device::Microphone].into();
        devices::grants().allow(asker.view(), &both);
        let (tree, _) = covered(asker, cx);
        let pieces = vec![
            camera_on("camera", Some("no-such"), None),
            microphone_on("mic", Some("no-such"), None, false, 0, Vec::new()),
        ];
        arrives(&tree, pieces, cx);
        assert_eq!(held(&tree, cx), (1, 1));
        arrives(&tree, Vec::new(), cx);
        assert_eq!(held(&tree, cx), (0, 0));
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_view_nobody_sees_asks_for_no_device_until_it_is_drawn(cx: &mut gpui_kit::TestAppContext) {
        let asker = devices::Asker::new("net#1", "unseen", 1);
        let (tree, pane) = covered(asker, cx);
        let camera = vec![camera_on("camera", Some("no-such"), None)];
        arrives(&tree, camera, cx);
        assert!(crate::runtime::consent::front().is_none(), "asked unseen");
        pane.update(cx, |pane, cx| {
            pane.covered = false;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(held(&tree, cx), (0, 0), "opened unasked");
        let (asked, _) = crate::runtime::consent::front().expect("asked once it is seen");
        crate::runtime::consent::answer(asked, true);
        cx.run_until_parked();
        assert_eq!(held(&tree, cx), (1, 0));
    }

    #[cfg(feature = "av")]
    fn next(
        tree: &Entity<ViewTree>,
        children: Vec<wire::Node>,
        pressed: bool,
        native: &mut gpui_kit::VisualTestContext,
    ) {
        native.cx.update(|cx| {
            tree.update(cx, |tree, cx| {
                tree.set_press(pressed.then(Press::now));
                tree.replace(holder(children), &[], cx)
            })
        });
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
    }

    #[cfg(feature = "av")]
    fn media(
        tree: &Entity<ViewTree>,
        native: &gpui_kit::VisualTestContext,
    ) -> (
        Vec<Entity<ducktape_av::Camera>>,
        Vec<Entity<ducktape_av::Meter>>,
    ) {
        tree.read_with(native, |tree, _| tree.media_for_test())
    }

    #[cfg(feature = "av")]
    fn answered(yes: bool, native: &mut gpui_kit::VisualTestContext) {
        let (id, _) = crate::runtime::consent::front().expect("the person is asked");
        crate::runtime::consent::answer(id, yes);
        native.run_until_parked();
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_screen_needs_its_own_yes_each_time_even_with_camera_and_mic_access(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::runtime::consent;
        use ducktape_av::Status;
        let screen = || {
            vec![wire::Node::Screen {
                id: wire::ElementIdWire::Name("same".into()),
                style: crate::render::plain_style(),
                object_fit: wire::ImageObjectFit::Cover,
                on_state: Some(8),
                publish: None,
                audio: None,
            }]
        };
        let (tree, mut native, heard) = drawn(vec![camera_on("same", Some("no-such"), None)], cx);
        next(&tree, screen(), false, &mut native);
        assert!(media(&tree, &native).0.is_empty());
        assert!(consent::front().is_none());
        let told = |status| {
            heard.borrow().iter().any(|event| match event {
                wire::Event::Media { handler: 8, state } => state.status == status,
                _ => false,
            })
        };
        assert!(told(wire::MediaStatus::Failed));
        let press = Press::now();
        let with_same_press = |native: &mut gpui_kit::VisualTestContext| {
            tree.update(native, |tree, cx| {
                tree.set_press(Some(press.clone()));
                tree.replace(holder(screen()), &[], cx)
            });
            native.run_until_parked();
        };
        with_same_press(&mut native);
        assert!(!press.fresh());
        let (_, words) = consent::front().unwrap();
        let card = words.said(Tongue::ENGLISH);
        assert_eq!(card.head.as_str(), "Share your entire screen?");
        assert_eq!(card.facts[0].value.as_str(), "allowed");
        assert_eq!(card.facts[1].value.as_str(), "net");
        let sharing = |native: &gpui_kit::VisualTestContext| {
            media(&tree, native).0[0].read_with(native, |camera, _| camera.state().status.clone())
        };
        assert_eq!(sharing(&native), Status::Starting);
        answered(false, &mut native);
        assert!(told(wire::MediaStatus::Gone));
        assert!(!told(wire::MediaStatus::Live));
        next(&tree, Vec::new(), false, &mut native);
        with_same_press(&mut native);
        assert!(consent::front().is_none());
        next(&tree, screen(), true, &mut native);
        answered(true, &mut native);
        assert!(told(wire::MediaStatus::Live));
        next(&tree, screen(), false, &mut native);
        assert_eq!(sharing(&native), Status::Live);
        assert!(consent::front().is_none());
        next(&tree, Vec::new(), false, &mut native);
        next(&tree, screen(), true, &mut native);
        assert_eq!(sharing(&native), Status::Starting);
        let pending = media(&tree, &native).0.pop().unwrap();
        let (id, _) = consent::front().unwrap();
        next(&tree, Vec::new(), false, &mut native);
        assert!(consent::front().is_none());
        consent::answer(id, true);
        native.run_until_parked();
        pending.read_with(&native, |camera, _| {
            assert!(camera.let_go());
            assert_ne!(camera.state().status, Status::Live);
        });
    }

    #[cfg(feature = "av")]
    fn is_on_while_live(is_muted: bool, cx: &mut gpui_kit::TestAppContext) {
        use ducktape_av::Status;
        let mut microphone = microphone_on("mic", Some("no-such"), None, false, 0, Vec::new());
        if let wire::Node::Microphone { publish, muted, .. } = &mut microphone {
            *muted = is_muted;
            *publish = Some(methods::LiveTrack {
                room: "lobby".into(),
                name: "mic/18".into(),
            });
        }
        let camera = camera_on("camera", Some("no-such"), None);
        let (tree, mut native, _) = drawn(vec![camera, microphone], cx);
        let moved = std::rc::Rc::new(std::cell::Cell::new(0));
        let counts = moved.clone();
        native.update(|_, cx| {
            let hears = cx.subscribe(&tree, move |_, _: &DeviceMoved, _| {
                counts.set(counts.get() + 1)
            });
            hears.detach();
        });
        let (cameras, meters) = media(&tree, &native);
        let mut on_when_told = |status: Status| {
            let state = ducktape_av::State {
                status,
                ..Default::default()
            };
            native.update(|_, cx| {
                cameras[0].update(cx, |_, cx| cx.emit(state.clone()));
                meters[0].update(cx, |_, cx| cx.emit(state));
            });
            tree.read_with(&native, |tree, _| tree.on_now())
        };
        let live = OnNow {
            camera: true,
            microphone: !is_muted,
            screen: false,
        };
        assert_eq!(on_when_told(Status::Live), live);
        let before = moved.get();
        assert_eq!(on_when_told(Status::Live), live);
        assert_eq!(moved.get(), before, "it was live already");
        assert_eq!(on_when_told(Status::Denied), OnNow::default());
        assert_eq!(moved.get(), before + 2);
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_device_is_on_only_while_it_is_live(cx: &mut gpui_kit::TestAppContext) {
        is_on_while_live(false, cx);
    }

    #[cfg(all(feature = "av", feature = "call"))]
    #[gpui_kit::test]
    fn a_muted_microphone_that_publishes_is_not_on(cx: &mut gpui_kit::TestAppContext) {
        is_on_while_live(true, cx);
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_camera_and_microphone_drawn_together_open_on_one_yes(cx: &mut gpui_kit::TestAppContext) {
        let pieces = vec![
            camera_on("camera", Some("no-such"), None),
            microphone_on("mic", Some("no-such"), None, false, 0, Vec::new()),
        ];
        let asker = devices::Asker::new("net#1", "huddle", 1);
        let (tree, mut native, _) = drawn_for(asker, pieces, cx);
        let (cameras, meters) = media(&tree, &native);
        assert_eq!((cameras.len(), meters.len()), (0, 0), "opened unasked");
        answered(true, &mut native);
        let (cameras, meters) = media(&tree, &native);
        assert_eq!((cameras.len(), meters.len()), (1, 1));
        assert!(crate::runtime::consent::front().is_none());
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_device_refused_or_taken_back_is_closed_until_the_view_needs_it_again(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let asker = devices::Asker::new("net#1", "huddle", 1);
        let view = asker.view().clone();
        let camera = |id: &str, on_state| vec![camera_on(id, Some("no-such"), Some(on_state))];
        let (tree, mut native, heard) = drawn_for(asker, camera("one", 1), cx);
        let told = |wanted: u32, why: Phrase| {
            heard.borrow().iter().any(|event| {
                matches!(event, wire::Event::Media { handler, state }
                    if *handler == wanted
                        && state.status == wire::MediaStatus::Failed
                        && state.detail == *why.english())
            })
        };
        answered(false, &mut native);
        let camera_said = devices::not_allowed(Device::Camera);
        assert!(told(1, camera_said), "{:?}", heard.borrow());
        assert!(media(&tree, &native).0.is_empty());
        assert!(crate::runtime::consent::front().is_none());
        next(&tree, camera("two", 2), false, &mut native);
        answered(true, &mut native);
        let opened = media(&tree, &native).0.pop().expect("a camera");
        devices::grants().remove(&view);
        native.run_until_parked();
        assert!(opened.read_with(&native, |camera, _| camera.let_go()));
        let camera_said = devices::taken_back(Device::Camera);
        assert!(told(2, camera_said), "{:?}", heard.borrow());
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
        assert!(media(&tree, &native).0.is_empty());
        assert!(crate::runtime::consent::front().is_none());
        next(&tree, camera("three", 3), false, &mut native);
        assert!(crate::runtime::consent::front().is_some());
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn an_ask_goes_with_the_piece_that_needed_it(cx: &mut gpui_kit::TestAppContext) {
        let asker = devices::Asker::new("net#1", "huddle", 1);
        let camera = vec![camera_on("one", Some("no-such"), None)];
        let (tree, mut native, _) = drawn_for(asker, camera, cx);
        assert!(crate::runtime::consent::front().is_some());
        next(&tree, Vec::new(), false, &mut native);
        assert!(crate::runtime::consent::front().is_none());
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_place_that_changes_kind_holds_the_new_kind(cx: &mut gpui_kit::TestAppContext) {
        let (tree, mut native, _) = drawn(vec![camera_on("x", Some("no-such"), None)], cx);
        assert_eq!(media(&tree, &native).0.len(), 1);
        let microphone = microphone_on("x", Some("no-such"), None, false, 0, Vec::new());
        next(&tree, vec![microphone], false, &mut native);
        let (cameras, meters) = media(&tree, &native);
        assert!(cameras.is_empty());
        assert_eq!(meters.len(), 1);
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn another_device_lets_the_old_go_at_once(cx: &mut gpui_kit::TestAppContext) {
        let (tree, mut native, _) = drawn(vec![camera_on("x", Some("no-such-a"), None)], cx);
        let old = media(&tree, &native).0.pop().expect("a camera");
        assert!(!old.read_with(&native, |camera, _| camera.let_go()));
        next(
            &tree,
            vec![camera_on("x", Some("no-such-b"), None)],
            false,
            &mut native,
        );
        assert!(old.read_with(&native, |camera, _| camera.let_go()));
        let new = media(&tree, &native).0.pop().expect("a camera");
        assert_ne!(new.entity_id(), old.entity_id());
        assert!(!new.read_with(&native, |camera, _| camera.let_go()));
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_camera_put_elsewhere_in_the_view_stays_open_and_says_there_how_it_is(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let camera = |on_state| camera_on("camera", Some("no-such"), Some(on_state));
        let (tree, mut native, heard) = drawn(vec![within("check", vec![camera(1)])], cx);
        let opened = media(&tree, &native).0.pop().expect("a camera");
        let shows = |picture, native: &mut gpui_kit::VisualTestContext| {
            opened.update(native, |_, cx| {
                cx.emit(ducktape_av::State {
                    picture: Some(picture),
                    ..Default::default()
                })
            });
        };
        let told = |wanted: u32, picture: [u32; 2]| {
            heard.borrow().iter().any(|event| match event {
                wire::Event::Media { handler, state } => {
                    (*handler, state.picture) == (wanted, Some(picture))
                }
                _ => false,
            })
        };
        shows([1280, 720], &mut native);
        next(
            &tree,
            vec![within("room", vec![camera(2)])],
            false,
            &mut native,
        );
        let after = media(&tree, &native).0.pop().expect("a camera");
        assert_eq!(after.entity_id(), opened.entity_id());
        assert!(!after.read_with(&native, |camera, _| camera.let_go()));
        assert!(told(2, [1280, 720]), "{:?}", heard.borrow());
        shows([640, 480], &mut native);
        assert!(told(2, [640, 480]), "{:?}", heard.borrow());
        next(&tree, Vec::new(), false, &mut native);
        assert!(opened.read_with(&native, |camera, _| camera.let_go()));
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_camera_that_two_others_could_have_become_opens_anew(cx: &mut gpui_kit::TestAppContext) {
        let at = |place, device| within(place, vec![camera_on("camera", Some(device), None)]);
        let both = vec![at("one", "no-such-a"), at("two", "no-such-b")];
        let (tree, mut native, _) = drawn(both, cx);
        let before = media(&tree, &native).0;
        assert_eq!(before.len(), 2);
        next(&tree, vec![at("three", "no-such-a")], false, &mut native);
        let after = media(&tree, &native).0.pop().expect("a camera");
        for camera in before {
            assert_ne!(after.entity_id(), camera.entity_id());
            assert!(camera.read_with(&native, |camera, _| camera.let_go()));
        }
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn another_speaker_keeps_the_microphone_open(cx: &mut gpui_kit::TestAppContext) {
        let on = |output| microphone_on("mic", Some("no-such"), Some(output), false, 0, Vec::new());
        let (tree, mut native, _) = drawn(vec![on("speaker-a")], cx);
        let before = media(&tree, &native).1.pop().expect("a microphone");
        next(&tree, vec![on("speaker-b")], false, &mut native);
        let after = media(&tree, &native).1.pop().expect("a microphone");
        assert_eq!(after.entity_id(), before.entity_id());
        assert!(!after.read_with(&native, |meter, _| meter.let_go()));
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_released_view_leaves_no_device_leased(cx: &mut gpui_kit::TestAppContext) {
        let (camera, microphone) = ("no-such-leased-camera", "no-such-leased-microphone");
        let pieces = vec![
            camera_on("camera", Some(camera), None),
            microphone_on("mic", Some(microphone), None, false, 0, Vec::new()),
        ];
        let (tree, native, _) = drawn(pieces, cx);
        assert_eq!(ducktape_av::leased(camera), 1);
        assert_eq!(ducktape_av::leased(microphone), 1);
        native
            .cx
            .update(|cx| tree.update(cx, |tree, cx| tree.release_media(cx)));
        native.run_until_parked();
        assert_eq!(ducktape_av::leased(camera), 0);
        assert_eq!(ducktape_av::leased(microphone), 0);
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_view_opens_a_device_once_and_every_device_it_places(cx: &mut gpui_kit::TestAppContext) {
        let twice = vec![
            camera_on("one", Some("no-such"), Some(1)),
            camera_on("two", Some("no-such"), Some(2)),
        ];
        let (tree, mut native, heard) = drawn(Vec::new(), cx);
        next(&tree, twice, false, &mut native);
        assert_eq!(media(&tree, &native).0.len(), 1);
        let refused = heard.borrow().iter().any(|event| {
            matches!(event, wire::Event::Media { handler: 2, state }
                if state.status == wire::MediaStatus::Failed && !state.detail.is_empty())
        });
        assert!(
            refused,
            "the second piece was not told: {:?}",
            heard.borrow()
        );
        next(
            &tree,
            vec![camera_on("two", Some("no-such"), Some(2))],
            false,
            &mut native,
        );
        assert_eq!(media(&tree, &native).0.len(), 1, "the one left opens");
        let five = (0..5)
            .map(|nth| camera_on(&format!("c{nth}"), Some(&format!("no-such-{nth}")), None))
            .collect();
        next(&tree, five, false, &mut native);
        assert_eq!(media(&tree, &native).0.len(), 5);
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_sound_starts_only_at_a_press(cx: &mut gpui_kit::TestAppContext) {
        use ducktape_av::Ask;
        let record = vec![wire::MicCommand::Record { seconds: 5 }];
        let mic = |monitor, revision, commands| {
            microphone_on("mic", Some("no-such"), None, monitor, revision, commands)
        };
        let (tree, mut native, _) = drawn(vec![mic(true, 1, record.clone())], cx);
        let meter = media(&tree, &native).1.pop().expect("a microphone");
        let told = |native: &gpui_kit::VisualTestContext| {
            meter.read_with(native, |meter, _| (meter.monitor(), meter.asked()))
        };
        assert_eq!(
            told(&native),
            (false, None),
            "a clock's frame started a sound"
        );
        next(&tree, vec![mic(true, 2, record.clone())], true, &mut native);
        assert_eq!(told(&native), (true, Some(Ask::Record(5))));
        next(&tree, vec![mic(true, 2, record)], false, &mut native);
        assert!(told(&native).0, "a monitor let on stays on");
        next(
            &tree,
            vec![mic(false, 3, vec![wire::MicCommand::Stop])],
            false,
            &mut native,
        );
        assert_eq!(told(&native), (false, Some(Ask::Stop)));
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_voice_is_taken_only_at_a_press_and_kept_when_asked(cx: &mut gpui_kit::TestAppContext) {
        use ducktape_av::Ask;
        use wire::MicCommand::{Keep, Take};
        let mic = |revision, command| {
            let commands = vec![command];
            microphone_on("mic", Some("no-such"), None, false, revision, commands)
        };
        let (tree, mut native, _) = drawn(vec![mic(1, Take)], cx);
        let meter = media(&tree, &native).1.pop().expect("a microphone");
        let asked = |native: &gpui_kit::VisualTestContext| {
            meter.read_with(native, |meter, _| meter.asked())
        };
        assert_eq!(asked(&native), None, "a clock's frame took a voice");
        next(&tree, vec![mic(2, Take)], true, &mut native);
        assert_eq!(asked(&native), Some(Ask::Take));
        next(&tree, vec![mic(3, Keep)], false, &mut native);
        assert_eq!(asked(&native), Some(Ask::Keep));
    }

    #[cfg(feature = "av")]
    fn monitored(revision: u64, monitor: bool, commands: Vec<wire::MicCommand>) -> Vec<wire::Node> {
        vec![microphone_on(
            "mic",
            Some("no-such"),
            None,
            monitor,
            revision,
            commands,
        )]
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_press_waits_for_the_persons_answer(cx: &mut gpui_kit::TestAppContext) {
        let asker = devices::Asker::new("net#1", "first-press", 1);
        let taking = monitored(1, true, vec![wire::MicCommand::Take]);
        let (tree, mut native, _) = drawn_at(asker, taking, true, cx);
        let unanswered = media(&tree, &native).1.is_empty();
        assert!(unanswered, "a microphone opened before the answer");
        next(&tree, monitored(1, true, Vec::new()), false, &mut native);
        answered(true, &mut native);
        let meter = media(&tree, &native).1.pop().expect("a microphone");
        let told = meter.read_with(&native, |meter, _| (meter.monitor(), meter.asked()));
        assert_eq!(told, (true, Some(ducktape_av::Ask::Take)));
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_later_press_starts_nothing_a_clock_asked(cx: &mut gpui_kit::TestAppContext) {
        let asker = devices::Asker::new("net#1", "no-press", 1);
        let taking = monitored(1, true, vec![wire::MicCommand::Take]);
        let (tree, mut native, _) = drawn_at(asker, taking, false, cx);
        next(&tree, monitored(1, false, Vec::new()), true, &mut native);
        answered(true, &mut native);
        let meter = media(&tree, &native).1.pop().expect("a microphone");
        let told = meter.read_with(&native, |meter, _| (meter.monitor(), meter.asked()));
        assert_eq!(told, (false, None));
    }

    #[cfg(feature = "av")]
    #[test]
    fn a_voice_told_again_is_the_file_already_held() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};
        let handles = AtomicU64::new(0);
        let holds: Holds = Arc::new(move |file| methods::Picked {
            name: file.name().to_owned(),
            size: file.len(),
            file: handles.fetch_add(1, Ordering::Relaxed),
        });
        let taken = |size: usize| ducktape_av::Taken {
            bytes: Arc::new(vec![7; size]),
            ms: 1_000,
        };
        let kept = Kept::default();
        let first = taken(40);
        let told = kept.held(&holds, &first).expect("held");
        assert_eq!((told.file.size, told.ms), (40, 1_000));
        assert_eq!(kept.held(&holds, &first), Some(told.clone()));
        let another = kept.held(&holds, &taken(40)).expect("held");
        assert_ne!(another.file.file, told.file.file);
    }

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_microphone_takes_the_commands_of_frames_nobody_drew(cx: &mut gpui_kit::TestAppContext) {
        use ducktape_av::Ask;
        let mic = |revision, commands| {
            microphone_on("mic", Some("no-such"), None, false, revision, commands)
        };
        let undrawn = |tree: &Entity<ViewTree>,
                       frames: Vec<wire::Node>,
                       pressed: bool,
                       native: &mut gpui_kit::VisualTestContext| {
            for frame in frames {
                native.cx.update(|cx| {
                    tree.update(cx, |tree, cx| {
                        tree.set_press(pressed.then(Press::now));
                        tree.replace(holder(vec![frame]), &[], cx)
                    })
                });
            }
        };
        let stop = || vec![wire::MicCommand::Stop];
        let (tree, mut native, _) = drawn(Vec::new(), cx);
        undrawn(
            &tree,
            vec![mic(1, stop()), mic(1, Vec::new())],
            false,
            &mut native,
        );
        native.update(|window, cx| window.draw(cx).clear(cx));
        let meter = media(&tree, &native).1.pop().expect("a microphone");
        let asked = |native: &gpui_kit::VisualTestContext| {
            meter.read_with(native, |meter, _| meter.asked())
        };
        assert_eq!(
            asked(&native),
            Some(Ask::Stop),
            "one opened after its command"
        );
        let record = vec![wire::MicCommand::Record { seconds: 5 }];
        undrawn(&tree, vec![mic(2, record)], true, &mut native);
        undrawn(&tree, vec![mic(2, Vec::new())], false, &mut native);
        assert_eq!(asked(&native), Some(Ask::Record(5)), "one already open");
    }

    #[cfg(feature = "av")]
    #[test]
    fn a_settings_place_is_its_own_devices_page() {
        use ducktape_av::Kind;
        use view_wire::methods::Place;
        let camera = settings_page(&Place::CameraSettings);
        let microphone = settings_page(&Place::MicrophoneSettings);
        assert_eq!(camera, ducktape_av::settings_page(Kind::Camera));
        assert_eq!(microphone, ducktape_av::settings_page(Kind::Microphone));
        assert_eq!(settings_page(&Place::Account), None);
    }

    #[cfg(feature = "av")]
    #[test]
    fn a_device_state_is_told_in_the_wires_words() {
        use ducktape_locale::Phrase;

        let state = told(
            &ducktape_av::State {
                status: ducktape_av::Status::Failed(Phrase::as_is(format!(
                    "bad\n{}",
                    "x".repeat(300)
                ))),
                device: Phrase::as_is("Cam\u{202e}era"),
                playback: ducktape_av::Playback::Playing,
                speaking: true,
                monitor_stopped: true,
                picture: Some([1280, 720]),
                ..Default::default()
            },
            ducktape_av::Kind::Microphone,
            Tongue::ENGLISH,
        );
        assert_eq!(state.status, wire::MediaStatus::Failed);
        assert!(state.detail.len() <= 200 && !state.detail.contains('\n'));
        assert_eq!(state.device, "Camera");
        assert_eq!(state.playback, wire::Playback::Playing);
        assert!(state.speaking && state.monitor_stopped && !state.opens_settings);
        assert_eq!(state.picture, Some([1280, 720]));
        let denied = told(
            &ducktape_av::State {
                status: ducktape_av::Status::Denied,
                ..Default::default()
            },
            ducktape_av::Kind::Camera,
            Tongue::ENGLISH,
        );
        assert_eq!(denied.status, wire::MediaStatus::Denied);
        assert_eq!(
            denied.opens_settings,
            ducktape_av::settings_page(ducktape_av::Kind::Camera).is_some()
        );
        assert_eq!(
            denied.detail,
            *ducktape_av::allow(ducktape_av::Kind::Camera).english()
        );
        assert!(denied.detail.len() <= 200 && denied.detail.ends_with("then try again."));
        let gone = |t| {
            told(
                &ducktape_av::State {
                    status: ducktape_av::Status::Gone(crate::sentences::microphone_is_gone),
                    ..Default::default()
                },
                ducktape_av::Kind::Microphone,
                t,
            )
        };
        assert_eq!(
            gone(Tongue::brought("ko")).detail,
            "마이크 연결이 끊어졌습니다."
        );
        let gone = gone(Tongue::ENGLISH);
        assert_eq!(gone.status, wire::MediaStatus::Gone);
        assert_eq!(gone.detail, "The microphone is gone.");
        let paused = told(
            &ducktape_av::State {
                status: ducktape_av::Status::Paused(Phrase::as_is("The phone cools down.")),
                ..Default::default()
            },
            ducktape_av::Kind::Camera,
            Tongue::ENGLISH,
        );
        assert_eq!(paused.status, wire::MediaStatus::Gone);
        assert_eq!(paused.detail, "The phone cools down.");
        let unheard = told(
            &ducktape_av::State {
                playback: ducktape_av::Playback::Failed(
                    crate::sentences::that_speaker_isnt_there_now,
                ),
                ..Default::default()
            },
            ducktape_av::Kind::Microphone,
            Tongue::brought("ko"),
        );
        assert_eq!(unheard.playback, wire::Playback::Idle);
        assert_eq!(
            unheard.speaker_problem,
            "그 스피커가 지금 연결되어 있지 않습니다."
        );
    }
}
