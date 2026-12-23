//! Android: the shared screen through MediaProjection. The Activity asks the person and holds the
//! projection in its foreground service ([`Projector`]); the projection's virtual display mirrors
//! the screen, at its size in points, into an image reader whose newest picture the stream loop takes.
use ducktape_locale::{Phrase, phrase};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use jni::objects::JObject;
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};

use crate::backend::{Got, Picture, Source, Status};
use crate::feed::CameraFeed;
use crate::screen::{SCREEN_FPS, points, rows_to_bgra};

#[link(name = "nativewindow")]
unsafe extern "C" {}

const POINT_DPI: i32 = 160;

pub struct Projector {
    pub consent: fn() -> Option<[i32; 3]>,
    pub project: fn(&mut jni::Env<'_>, &JObject<'_>, [i32; 3]) -> bool,
    pub stop: fn(),
}

type Event = Result<(), Status>;

static PROJECTOR: OnceLock<Projector> = OnceLock::new();
static STOPPED: Mutex<Option<mpsc::Sender<Event>>> = Mutex::new(None);

pub fn projects_through(projector: Projector) {
    let _ = PROJECTOR.set(projector);
}

pub fn screen_stopped() {
    if let Some(tell) = STOPPED.lock().expect("screen stop").take() {
        let _ = tell.send(Err(Status::Gone(Phrase::default())));
    }
}

fn end(stop: fn()) {
    STOPPED.lock().expect("screen stop").take();
    stop();
}

pub(crate) struct Screen {
    reader: ImageReader,
    events: mpsc::Receiver<Event>,
    stop: fn(),
    shown: bool,
    taken: Option<Instant>,
}

pub(crate) fn open(_: &CameraFeed) -> Result<Screen, Status> {
    let projector = PROJECTOR.get().ok_or(Status::NoDevice)?;
    let display = (projector.consent)().ok_or(Status::Denied)?;
    mirror(projector, display).inspect_err(|_| end(projector.stop))
}

fn mirror(projector: &Projector, [width, height, dpi]: [i32; 3]) -> Result<Screen, Status> {
    let (width, height) = points(width, height, dpi, POINT_DPI).ok_or(Status::NoDevice)?;
    let fail = |error: ndk::media_error::MediaError| Status::failed(&error);
    let (tell, events) = mpsc::channel();
    let mut reader = ImageReader::new(width, height, ImageFormat::RGBA_8888, 3).map_err(fail)?;
    let came = tell.clone();
    reader
        .set_image_listener(Box::new(move |_| {
            let _ = came.send(Ok(()));
        }))
        .map_err(fail)?;
    let window = reader.window().map_err(fail)?;
    *STOPPED.lock().expect("screen stop") = Some(tell);
    let projected = crate::android::with_attached_jni_env_and_app_context(|env, _| {
        // SAFETY: the reader's window, alive while `reader` is; the Surface made of it is a local
        // reference of this attached frame, which `project` only borrows
        let surface = unsafe {
            let surface =
                ndk_sys::ANativeWindow_toSurface(env.get_raw().cast(), window.ptr().as_ptr());
            JObject::from_raw(env, surface.cast())
        };
        Ok((projector.project)(
            env,
            &surface,
            [width, height, POINT_DPI],
        ))
    })
    .map_err(|why| Status::Failed(Phrase::as_is(why)))?;
    if !projected {
        return Err(Status::Failed(phrase(
            "The screen could not be shared.",
            "화면을 공유할 수 없었습니다.",
        )));
    }
    Ok(Screen {
        reader,
        events,
        stop: projector.stop,
        shown: false,
        taken: None,
    })
}

impl Source for Screen {
    fn next(&mut self, wait: Duration, wanted: bool, _: bool) -> Result<Got, Status> {
        let still = if self.shown { Got::Frame } else { Got::Nothing };
        match self.events.recv_timeout(wait) {
            Ok(event) => event?,
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(still),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Status::Gone(Phrase::default()));
            }
        }
        while let Ok(event) = self.events.try_recv() {
            event?;
        }
        let image = match self.reader.acquire_latest_image() {
            Ok(AcquireResult::Image(image)) => image,
            Ok(_) => return Ok(still),
            Err(error) => return Err(Status::failed(&error)),
        };
        self.shown = true;
        let due = self
            .taken
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(1) / SCREEN_FPS);
        if !wanted || !due {
            return Ok(Got::Frame);
        }
        self.taken = Some(Instant::now());
        Ok(picture(&image).map_or(Got::Frame, Got::Picture))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        end(self.stop);
    }
}

fn picture(image: &Image) -> Option<Picture> {
    let width = u32::try_from(image.width().ok()?).ok()?;
    let height = u32::try_from(image.height().ok()?).ok()?;
    let row = usize::try_from(image.plane_row_stride(0).ok()?).ok()?;
    rows_to_bgra(image.plane_data(0).ok()?, row, width, height, true)
}
