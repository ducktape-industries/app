//! Linux under Wayland: the screen or window the person picks in the desktop's ScreenCast portal,
//! read off the PipeWire stream the portal hands over. libpipewire is loaded at run time: every
//! desktop that offers the portal has it, and a build host needs none.
use ducktape_locale::{Phrase, phrase};
use std::cell::UnsafeCell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::fd::{IntoRawFd as _, OwnedFd};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, ResponseError, Session};
use futures_channel::oneshot;
use futures_lite::StreamExt as _;
use libloading::Library;

use crate::backend::{Got, Source};
use crate::feed::{CameraFeed, Picture, Status};
use crate::screen::{SCREEN_FPS, rows_to_bgra};

const TYPE_ID: u32 = 3;
const TYPE_RECTANGLE: u32 = 10;
const TYPE_FRACTION: u32 = 11;
const TYPE_OBJECT: u32 = 15;
const TYPE_CHOICE: u32 = 19;
const OBJECT_FORMAT: u32 = 0x40003;
const PARAM_ENUM_FORMAT: u32 = 3;
const PARAM_FORMAT: u32 = 4;
const FORMAT_MEDIA_TYPE: u32 = 1;
const FORMAT_MEDIA_SUBTYPE: u32 = 2;
const FORMAT_VIDEO_FORMAT: u32 = 0x20001;
const FORMAT_VIDEO_SIZE: u32 = 0x20003;
const FORMAT_VIDEO_FRAMERATE: u32 = 0x20004;
const MEDIA_VIDEO: u32 = 2;
const SUBTYPE_RAW: u32 = 1;
const VIDEO_RGBX: u32 = 7;
const VIDEO_BGRX: u32 = 8;
const VIDEO_RGBA: u32 = 11;
const VIDEO_BGRA: u32 = 12;
const CHOICE_RANGE: u32 = 1;
const CHOICE_ENUM: u32 = 3;
const DIRECTION_INPUT: u32 = 0;
const FLAG_AUTOCONNECT: u32 = 1;
const FLAG_MAP_BUFFERS: u32 = 1 << 2;
const STATE_ERROR: c_int = -1;
const STATE_UNCONNECTED: c_int = 0;
const LARGEST: u32 = 16384;

pub(crate) fn session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

#[repr(C)]
struct Pod {
    size: u32,
    kind: u32,
}

#[repr(C)]
struct SpaBuffer {
    metas: u32,
    datas: u32,
    meta: *mut c_void,
    data: *mut SpaData,
}

#[repr(C)]
struct SpaData {
    kind: u32,
    flags: u32,
    fd: i64,
    offset: u32,
    max: u32,
    data: *mut c_void,
    chunk: *mut SpaChunk,
}

#[repr(C)]
struct SpaChunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

#[repr(C)]
struct PwBuffer {
    buffer: *mut SpaBuffer,
}

type Unused = Option<unsafe extern "C" fn()>;

#[repr(C)]
struct StreamEvents {
    version: u32,
    destroy: Unused,
    state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    control_info: Unused,
    io_changed: Unused,
    param_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *const Pod)>,
    add_buffer: Unused,
    remove_buffer: Unused,
    process: Option<unsafe extern "C" fn(*mut c_void)>,
    drained: Unused,
    command: Unused,
    trigger_done: Unused,
}

static EVENTS: StreamEvents = StreamEvents {
    version: 2,
    destroy: None,
    state_changed: Some(state_changed),
    control_info: None,
    io_changed: None,
    param_changed: Some(param_changed),
    add_buffer: None,
    remove_buffer: None,
    process: Some(process),
    drained: None,
    command: None,
    trigger_done: None,
};

type Of1 = unsafe extern "C" fn(*mut c_void);

struct Pw {
    init: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char),
    thread_loop_new: unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void,
    thread_loop_get_loop: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    thread_loop_start: unsafe extern "C" fn(*mut c_void) -> c_int,
    thread_loop_stop: Of1,
    thread_loop_destroy: Of1,
    context_new: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void,
    context_connect_fd: unsafe extern "C" fn(*mut c_void, c_int, *mut c_void, usize) -> *mut c_void,
    context_destroy: Of1,
    core_disconnect: unsafe extern "C" fn(*mut c_void) -> c_int,
    properties_new_string: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    stream_new: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void,
    stream_add_listener:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const StreamEvents, *mut c_void),
    stream_connect: unsafe extern "C" fn(*mut c_void, u32, u32, u32, *mut *const Pod, u32) -> c_int,
    stream_destroy: Of1,
    dequeue: unsafe extern "C" fn(*mut c_void) -> *mut PwBuffer,
    queue: unsafe extern "C" fn(*mut c_void, *mut PwBuffer) -> c_int,
    _library: Library,
}

fn load<T: Copy>(library: &Library, name: &[u8]) -> Result<T, Status> {
    // SAFETY: each name is libpipewire-0.3's exported function of the type its field gives
    unsafe { library.get::<T>(name) }
        .map(|symbol| *symbol)
        .map_err(|error| Status::failed(&error))
}

impl Pw {
    fn open() -> Result<Self, Status> {
        // SAFETY: libpipewire's initialisers only register its own types and allocators
        let library =
            unsafe { Library::new("libpipewire-0.3.so.0") }.map_err(|_| Status::NoDevice)?;
        Ok(Pw {
            init: load(&library, b"pw_init\0")?,
            thread_loop_new: load(&library, b"pw_thread_loop_new\0")?,
            thread_loop_get_loop: load(&library, b"pw_thread_loop_get_loop\0")?,
            thread_loop_start: load(&library, b"pw_thread_loop_start\0")?,
            thread_loop_stop: load(&library, b"pw_thread_loop_stop\0")?,
            thread_loop_destroy: load(&library, b"pw_thread_loop_destroy\0")?,
            context_new: load(&library, b"pw_context_new\0")?,
            context_connect_fd: load(&library, b"pw_context_connect_fd\0")?,
            context_destroy: load(&library, b"pw_context_destroy\0")?,
            core_disconnect: load(&library, b"pw_core_disconnect\0")?,
            properties_new_string: load(&library, b"pw_properties_new_string\0")?,
            stream_new: load(&library, b"pw_stream_new\0")?,
            stream_add_listener: load(&library, b"pw_stream_add_listener\0")?,
            stream_connect: load(&library, b"pw_stream_connect\0")?,
            stream_destroy: load(&library, b"pw_stream_destroy\0")?,
            dequeue: load(&library, b"pw_stream_dequeue_buffer\0")?,
            queue: load(&library, b"pw_stream_queue_buffer\0")?,
            _library: library,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Format {
    width: u32,
    height: u32,
    red_first: bool,
}

struct Shared {
    hook: UnsafeCell<[*mut c_void; 6]>,
    stream: *mut c_void,
    dequeue: unsafe extern "C" fn(*mut c_void) -> *mut PwBuffer,
    queue: unsafe extern "C" fn(*mut c_void, *mut PwBuffer) -> c_int,
    tell: mpsc::Sender<Result<Picture, Status>>,
    format: Mutex<Option<Format>>,
    taken: Mutex<Option<Instant>>,
    wanted: AtomicBool,
    seen: AtomicBool,
}

pub(crate) struct Screen {
    thread: *mut c_void,
    context: *mut c_void,
    core: *mut c_void,
    stream: *mut c_void,
    shared: Box<Shared>,
    events: mpsc::Receiver<Result<Picture, Status>>,
    shown: bool,
    pw: Pw,
    stop: Option<oneshot::Sender<()>>,
    portal: Arc<Session<Screencast>>,
}

pub(crate) fn open(_: &Arc<CameraFeed>) -> Result<Screen, Status> {
    let pw = Pw::open()?;
    let (portal, node, remote) = futures_lite::future::block_on(ask()).map_err(refused)?;
    let (tell, events) = mpsc::channel();
    let closing = tell.clone();
    let mut screen = Screen {
        thread: null_mut(),
        context: null_mut(),
        core: null_mut(),
        stream: null_mut(),
        shared: Box::new(Shared {
            hook: UnsafeCell::new([null_mut(); 6]),
            stream: null_mut(),
            dequeue: pw.dequeue,
            queue: pw.queue,
            tell,
            format: Mutex::new(None),
            taken: Mutex::new(None),
            wanted: AtomicBool::new(false),
            seen: AtomicBool::new(false),
        }),
        events,
        shown: false,
        pw,
        stop: None,
        portal: Arc::new(portal),
    };
    screen.connect(node, remote)?;
    let (stop, stopped) = oneshot::channel();
    screen.stop = Some(stop);
    let portal = Arc::clone(&screen.portal);
    std::thread::Builder::new()
        .name("av-screen-portal".into())
        .spawn(move || watch(&portal, &closing, stopped))
        .map_err(|error| Status::failed(&error))?;
    Ok(screen)
}

fn watch(
    portal: &Session<Screencast>,
    tell: &mpsc::Sender<Result<Picture, Status>>,
    stopped: oneshot::Receiver<()>,
) {
    let closed = async {
        let Ok(closed) = portal.receive_closed().await else {
            return false;
        };
        futures_lite::pin!(closed);
        closed.next().await.is_some()
    };
    let dropped = async {
        let _ = stopped.await;
        false
    };
    if futures_lite::future::block_on(futures_lite::future::or(closed, dropped)) {
        let _ = tell.send(Err(Status::Gone(Phrase::default())));
    }
}

async fn ask() -> Result<(Session<Screencast>, u32, OwnedFd), ashpd::Error> {
    let proxy = Screencast::new().await?;
    let session = proxy.create_session(Default::default()).await?;
    let embedded = proxy
        .available_cursor_modes()
        .await
        .is_ok_and(|modes| modes.contains(CursorMode::EMBEDDED));
    let cursor = if embedded {
        CursorMode::EMBEDDED
    } else {
        CursorMode::HIDDEN
    };
    let sources = SelectSourcesOptions::default()
        .set_cursor_mode(cursor)
        .set_sources(SourceType::MONITOR | SourceType::WINDOW)
        .set_multiple(false)
        .set_persist_mode(PersistMode::DoNot);
    proxy.select_sources(&session, sources).await?.response()?;
    let started = proxy
        .start(&session, None, Default::default())
        .await?
        .response()?;
    let stream = started.streams().first().ok_or(ashpd::Error::NoResponse)?;
    let node = stream.pipe_wire_node_id();
    let remote = proxy
        .open_pipe_wire_remote(&session, Default::default())
        .await?;
    Ok((session, node, remote))
}

fn refused(error: ashpd::Error) -> Status {
    match error {
        ashpd::Error::Response(ResponseError::Cancelled) => Status::Denied,
        ashpd::Error::PortalNotFound(_) | ashpd::Error::Zbus(_) => Status::NoDevice,
        error => Status::failed(&error),
    }
}

impl Screen {
    fn connect(&mut self, node: u32, remote: OwnedFd) -> Result<(), Status> {
        let unstarted = || {
            Status::Failed(phrase(
                "PipeWire could not start.",
                "PipeWire를 시작하지 못했습니다.",
            ))
        };
        let unopened = || {
            Status::Failed(phrase(
                "PipeWire could not open the shared screen.",
                "PipeWire로 공유한 화면을 열지 못했습니다.",
            ))
        };
        let pw = &self.pw;
        // SAFETY: each pointer is checked before use and kept until Drop lets it go in the
        // reverse order; the listener's hook and data live in `shared`, boxed for that long
        unsafe {
            (pw.init)(null_mut(), null_mut());
            self.thread = (pw.thread_loop_new)(c"av-screen".as_ptr(), null());
            if self.thread.is_null() {
                return Err(unstarted());
            }
            let main = (pw.thread_loop_get_loop)(self.thread);
            self.context = (pw.context_new)(main, null_mut(), 0);
            if self.context.is_null() {
                return Err(unstarted());
            }
            self.core = (pw.context_connect_fd)(self.context, remote.into_raw_fd(), null_mut(), 0);
            if self.core.is_null() {
                return Err(unopened());
            }
            let properties = (pw.properties_new_string)(
                c"media.type=Video media.category=Capture media.role=Screen".as_ptr(),
            );
            self.stream = (pw.stream_new)(self.core, c"ducktape screen".as_ptr(), properties);
            if self.stream.is_null() {
                return Err(unopened());
            }
            self.shared.stream = self.stream;
            let data = (&raw const *self.shared).cast_mut().cast::<c_void>();
            (pw.stream_add_listener)(self.stream, self.shared.hook.get().cast(), &EVENTS, data);
            let words = enum_format();
            let mut params = [words.as_ptr().cast::<Pod>()];
            let flags = FLAG_AUTOCONNECT | FLAG_MAP_BUFFERS;
            let connected = (pw.stream_connect)(
                self.stream,
                DIRECTION_INPUT,
                node,
                flags,
                params.as_mut_ptr(),
                1,
            );
            if connected < 0 || (pw.thread_loop_start)(self.thread) < 0 {
                return Err(unopened());
            }
        }
        Ok(())
    }
}

impl Source for Screen {
    fn next(&mut self, wait: Duration, wanted: bool, _: bool) -> Result<Got, Status> {
        self.shared.wanted.store(wanted, Ordering::Relaxed);
        let mut got = match self.events.recv_timeout(wait) {
            Ok(event) => Got::Picture(event?),
            Err(mpsc::RecvTimeoutError::Timeout) => Got::Nothing,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Status::Gone(Phrase::default()));
            }
        };
        while let Ok(event) = self.events.try_recv() {
            got = Got::Picture(event?);
        }
        self.shown |= self.shared.seen.load(Ordering::Relaxed);
        Ok(match got {
            Got::Nothing if self.shown => Got::Frame,
            got => got,
        })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let pw = &self.pw;
        // SAFETY: the loop thread is stopped first, so no callback runs while the rest goes
        unsafe {
            if !self.thread.is_null() {
                (pw.thread_loop_stop)(self.thread);
            }
            if !self.stream.is_null() {
                (pw.stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (pw.core_disconnect)(self.core);
            }
            if !self.context.is_null() {
                (pw.context_destroy)(self.context);
            }
            if !self.thread.is_null() {
                (pw.thread_loop_destroy)(self.thread);
            }
        }
        drop(self.stop.take());
        let _ = futures_lite::future::block_on(self.portal.close());
    }
}

unsafe extern "C" fn state_changed(
    data: *mut c_void,
    _: c_int,
    state: c_int,
    error: *const c_char,
) {
    if state != STATE_ERROR && state != STATE_UNCONNECTED {
        return;
    }
    // SAFETY: `data` is the boxed Shared, alive until the stream is destroyed; `error` is null or
    // a string the stream keeps for this call
    let (shared, why) = unsafe {
        let why = if error.is_null() {
            String::new()
        } else {
            CStr::from_ptr(error).to_string_lossy().into_owned()
        };
        (&*data.cast::<Shared>(), why)
    };
    let _ = shared.tell.send(Err(Status::Gone(Phrase::as_is(why))));
}

unsafe extern "C" fn param_changed(data: *mut c_void, id: u32, param: *const Pod) {
    if id != PARAM_FORMAT || param.is_null() {
        return;
    }
    // SAFETY: `data` is the boxed Shared; `param` is a pod of its header and `size` bytes
    let (shared, pod) = unsafe {
        let length = 8 + (*param).size as usize;
        (
            &*data.cast::<Shared>(),
            std::slice::from_raw_parts(param.cast::<u8>(), length),
        )
    };
    *shared.format.lock().expect("screen format") = format(pod);
}

unsafe extern "C" fn process(data: *mut c_void) {
    // SAFETY: `data` is the boxed Shared; a buffer dequeued here is queued back before return
    unsafe {
        let shared = &*data.cast::<Shared>();
        let buffer = (shared.dequeue)(shared.stream);
        if buffer.is_null() {
            return;
        }
        let picture = taken(shared, buffer);
        (shared.queue)(shared.stream, buffer);
        if let Some(picture) = picture {
            let _ = shared.tell.send(Ok(picture));
        }
    }
}

unsafe fn taken(shared: &Shared, buffer: *mut PwBuffer) -> Option<Picture> {
    // SAFETY: a mapped buffer's first plane holds `chunk.size` bytes from `chunk.offset`
    let (plane, chunk) = unsafe {
        let spa = (*buffer).buffer.as_ref()?;
        if spa.datas == 0 {
            return None;
        }
        let plane = spa.data.as_ref()?;
        (plane, plane.chunk.as_ref()?)
    };
    if plane.data.is_null() || chunk.size == 0 {
        return None;
    }
    shared.seen.store(true, Ordering::Relaxed);
    let mut taken = shared.taken.lock().expect("screen taken");
    let due = taken.is_none_or(|at| at.elapsed() >= Duration::from_secs(1) / SCREEN_FPS);
    if !shared.wanted.load(Ordering::Relaxed) || !due {
        return None;
    }
    let format = (*shared.format.lock().expect("screen format"))?;
    let offset = chunk.offset % plane.max.max(1);
    let length = chunk.size.min(plane.max - offset) as usize;
    // SAFETY: as above, within the plane's mapped `max` bytes
    let bytes =
        unsafe { std::slice::from_raw_parts(plane.data.cast::<u8>().add(offset as usize), length) };
    let row = usize::try_from(chunk.stride)
        .ok()
        .filter(|row| *row > 0)
        .unwrap_or(format.width as usize * 4);
    *taken = Some(Instant::now());
    rows_to_bgra(bytes, row, format.width, format.height, format.red_first)
}

fn object(id: u32, properties: &[(u32, &[u32])]) -> Vec<u64> {
    let mut words = vec![0, TYPE_OBJECT, OBJECT_FORMAT, id];
    for (key, value) in properties {
        words.extend([*key, 0]);
        words.extend_from_slice(value);
        if words.len() % 2 == 1 {
            words.push(0);
        }
    }
    words[0] = (words.len() as u32 - 2) * 4;
    words
        .chunks(2)
        .map(|pair| {
            let mut bytes = [0; 8];
            bytes[..4].copy_from_slice(&pair[0].to_ne_bytes());
            bytes[4..].copy_from_slice(&pair[1].to_ne_bytes());
            u64::from_ne_bytes(bytes)
        })
        .collect()
}

fn enum_format() -> Vec<u64> {
    let fps = SCREEN_FPS;
    object(
        PARAM_ENUM_FORMAT,
        &[
            (FORMAT_MEDIA_TYPE, &[4, TYPE_ID, MEDIA_VIDEO]),
            (FORMAT_MEDIA_SUBTYPE, &[4, TYPE_ID, SUBTYPE_RAW]),
            (
                FORMAT_VIDEO_FORMAT,
                &[
                    36,
                    TYPE_CHOICE,
                    CHOICE_ENUM,
                    0,
                    4,
                    TYPE_ID,
                    VIDEO_BGRX,
                    VIDEO_BGRX,
                    VIDEO_BGRA,
                    VIDEO_RGBX,
                    VIDEO_RGBA,
                ],
            ),
            (
                FORMAT_VIDEO_SIZE,
                &[
                    40,
                    TYPE_CHOICE,
                    CHOICE_RANGE,
                    0,
                    8,
                    TYPE_RECTANGLE,
                    1920,
                    1080,
                    1,
                    1,
                    LARGEST,
                    LARGEST,
                ],
            ),
            (
                FORMAT_VIDEO_FRAMERATE,
                &[
                    40,
                    TYPE_CHOICE,
                    CHOICE_RANGE,
                    0,
                    8,
                    TYPE_FRACTION,
                    fps,
                    1,
                    0,
                    1,
                    1000,
                    1,
                ],
            ),
        ],
    )
}

fn format(pod: &[u8]) -> Option<Format> {
    let word = |at: usize| {
        let bytes = pod.get(at..at + 4)?;
        Some(u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    if word(4)? != TYPE_OBJECT {
        return None;
    }
    let end = (8 + word(0)? as usize).min(pod.len());
    let (mut kind, mut size) = (None, None);
    let mut at = 16;
    while at + 16 <= end {
        let (key, length, mut value_type) = (word(at)?, word(at + 8)? as usize, word(at + 12)?);
        let mut value = at + 16;
        if value_type == TYPE_CHOICE {
            value_type = word(value + 12)?;
            value += 16;
        }
        match (key, value_type) {
            (FORMAT_VIDEO_FORMAT, TYPE_ID) => kind = word(value),
            (FORMAT_VIDEO_SIZE, TYPE_RECTANGLE) => size = word(value).zip(word(value + 4)),
            _ => {}
        }
        at += 16 + length.next_multiple_of(8);
    }
    let red_first = match kind? {
        VIDEO_RGBX | VIDEO_RGBA => true,
        VIDEO_BGRX | VIDEO_BGRA => false,
        _ => return None,
    };
    let (width, height) = size?;
    Some(Format {
        width,
        height,
        red_first,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(words: &[u64]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_ne_bytes()).collect()
    }

    #[test]
    fn a_fixed_format_reads_as_its_size_and_order() {
        let pod = object(
            PARAM_FORMAT,
            &[
                (FORMAT_MEDIA_TYPE, &[4, TYPE_ID, MEDIA_VIDEO]),
                (FORMAT_VIDEO_FORMAT, &[4, TYPE_ID, VIDEO_RGBX]),
                (FORMAT_VIDEO_SIZE, &[8, TYPE_RECTANGLE, 2560, 1440]),
            ],
        );
        let read = format(&bytes(&pod));
        assert_eq!(
            read,
            Some(Format {
                width: 2560,
                height: 1440,
                red_first: true
            })
        );
    }

    #[test]
    fn the_formats_offered_read_as_their_defaults() {
        let read = format(&bytes(&enum_format()));
        assert_eq!(
            read,
            Some(Format {
                width: 1920,
                height: 1080,
                red_first: false
            })
        );
    }

    #[test]
    fn the_offer_is_one_whole_object_pod() {
        let pod = bytes(&enum_format());
        let size = u32::from_ne_bytes([pod[0], pod[1], pod[2], pod[3]]) as usize;
        assert_eq!(size + 8, pod.len());
        assert_eq!(pod[4..8], TYPE_OBJECT.to_ne_bytes());
    }

    #[test]
    fn a_format_without_a_size_or_a_known_order_is_none() {
        let unsized_pod = object(
            PARAM_FORMAT,
            &[(FORMAT_VIDEO_FORMAT, &[4, TYPE_ID, VIDEO_BGRX])],
        );
        assert_eq!(format(&bytes(&unsized_pod)), None);
        let i420 = object(
            PARAM_FORMAT,
            &[
                (FORMAT_VIDEO_FORMAT, &[4, TYPE_ID, 2]),
                (FORMAT_VIDEO_SIZE, &[8, TYPE_RECTANGLE, 2, 2]),
            ],
        );
        assert_eq!(format(&bytes(&i420)), None);
        assert_eq!(format(&[0; 4]), None);
    }
}
