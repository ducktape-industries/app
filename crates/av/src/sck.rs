//! macOS: the display, window or app the person picks in the system's sharing picker (macOS 14 on;
//! before it the main display) through a ScreenCaptureKit stream of ours, at most SCREEN_FPS a
//! second at its size in points, and when asked the Mac's sound, none of ours; Gone when it stops.
//! The picker is shared. A first answer names no stream, so there can be only one such question
//! until the picker answers, even if its view leaves. Further choices name their own stream.
use ducktape_locale::Phrase;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, Message, define_class, msg_send, sel};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_core_video::kCVPixelFormatType_32BGRA;
use objc2_foundation::{NSArray, NSError, NSObject};
use objc2_screen_capture_kit::{
    SCContentFilter, SCContentSharingPicker, SCContentSharingPickerObserver, SCDisplay,
    SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput,
    SCStreamOutputType, SCWindow,
};

use crate::backend::{Got, Source, Status};
use crate::feed::{CameraFeed, theirs};
use crate::screen::SCREEN_FPS;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetDataBuffer(buffer: &CMSampleBuffer) -> *mut c_void;
    fn CMBlockBufferGetDataLength(block: *mut c_void) -> usize;
    fn CMBlockBufferCopyDataBytes(
        block: *mut c_void,
        offset: usize,
        length: usize,
        into: *mut c_void,
    ) -> i32;
}

const SOUND_RATE: isize = 48_000;

struct Frames {
    tell: mpsc::Sender<Result<Got, Status>>,
    wanted: Arc<AtomicBool>,
    sound: Option<Arc<CameraFeed>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Output` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "DucktapeScreenFrames"]
    #[ivars = Frames]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn frame(&self, _: &SCStream, buffer: &CMSampleBuffer, kind: SCStreamOutputType) {
            let Frames {
                tell,
                wanted,
                sound,
            } = self.ivars();
            if kind == SCStreamOutputType::Audio {
                if let Some(feed) = sound {
                    heard(feed, buffer);
                }
                return;
            }
            if kind != SCStreamOutputType::Screen {
                return;
            }
            let picture = match wanted.load(Ordering::Relaxed) {
                // SAFETY: the buffer the system lends for this call
                true => unsafe { buffer.image_buffer() }
                    .and_then(|image| crate::apple::picture(&image, false)),
                false => None,
            };
            let _ = tell.send(Ok(picture.map_or(Got::Frame, Got::Picture)));
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _: &SCStream, error: &NSError) {
            let _ = self.ivars().tell.send(Err(Status::Gone(theirs(error))));
        }
    }
);

impl Output {
    fn new(frames: Frames) -> Retained<Self> {
        let this = Self::alloc().set_ivars(frames);
        // SAFETY: NSObject's init
        unsafe { msg_send![super(this), init] }
    }
}

type Picked = Result<Filter, Status>;

struct Filter(Retained<SCContentFilter>);

// SAFETY: a filter the picker made, only retained, released and read, handed to one thread
unsafe impl Send for Filter {}

struct Picks {
    first: Mutex<Option<mpsc::Sender<Picked>>>,
    stream: Mutex<Option<Retained<SCStream>>>,
    hears: AtomicBool,
}

impl Picks {
    fn answer(&self, picked: Picked) {
        let first = self
            .first
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(tell) = first {
            let _ = tell.send(picked);
        }
    }

    fn repicked(&self, filter: &SCContentFilter, for_stream: &SCStream) {
        let stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(stream) = stream.as_deref() else {
            return;
        };
        if !std::ptr::eq(stream, for_stream) {
            return;
        }
        // SAFETY: the filter the picker lends for this call, read only
        let size = unsafe { filter.contentRect() }.size;
        let hears = self.hears.load(Ordering::Relaxed);
        let configuration = configure(points(size.width), points(size.height), hears);
        // SAFETY: ScreenCaptureKit's documented calls on the stream this share runs
        unsafe {
            stream.updateConfiguration_completionHandler(&configuration, None);
            stream.updateContentFilter_completionHandler(filter, None);
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Picker` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "DucktapeScreenPicker"]
    #[ivars = Picks]
    struct Picker;

    unsafe impl NSObjectProtocol for Picker {}

    unsafe impl SCContentSharingPickerObserver for Picker {
        #[unsafe(method(contentSharingPicker:didCancelForStream:))]
        fn cancelled(&self, _: &SCContentSharingPicker, stream: Option<&SCStream>) {
            if stream.is_none() {
                self.ivars().answer(Err(Status::Gone(Phrase::default())));
            }
        }

        #[unsafe(method(contentSharingPicker:didUpdateWithFilter:forStream:))]
        fn picked(
            &self,
            _: &SCContentSharingPicker,
            filter: &SCContentFilter,
            stream: Option<&SCStream>,
        ) {
            let picks = self.ivars();
            match stream {
                None => picks.answer(Ok(Filter(filter.retain()))),
                Some(stream) => picks.repicked(filter, stream),
            }
        }

        #[unsafe(method(contentSharingPickerStartDidFailWithError:))]
        fn failed(&self, error: &NSError) {
            self.ivars().answer(Err(Status::failed(error)));
        }
    }
);

impl Picker {
    fn new(picks: Picks) -> Retained<Self> {
        let this = Self::alloc().set_ivars(picks);
        // SAFETY: NSObject's init
        unsafe { msg_send![super(this), init] }
    }
}

struct Handed(Retained<Picker>);

// SAFETY: the observer is only retained, released and handed to the picker, each thread-safe;
// its ivars are behind mutexes and an atomic
unsafe impl Send for Handed {}

impl Handed {
    fn observer(self) -> Retained<Picker> {
        self.0
    }
}

thread_local! {
    static OBSERVERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Picking(Option<Retained<Picker>>);

impl Drop for Picking {
    fn drop(&mut self) {
        let Some(observer) = self.0.take() else {
            return;
        };
        let gone = Handed(observer);
        DispatchQueue::main().exec_async(move || {
            let observer = gone.observer();
            // SAFETY: ScreenCaptureKit's shared picker, on the main queue
            unsafe {
                let picker = SCContentSharingPicker::sharedPicker();
                picker.removeObserver(ProtocolObject::from_ref(&*observer));
                OBSERVERS.set(OBSERVERS.get() - 1);
                if OBSERVERS.get() == 0 {
                    picker.setActive(false);
                }
            }
        });
    }
}

fn points(side: f64) -> usize {
    side.round().max(1.) as usize
}

fn configure(width: usize, height: usize, hears: bool) -> Retained<SCStreamConfiguration> {
    // SAFETY: a configuration of ours, set before a stream reads it
    unsafe {
        let configuration = SCStreamConfiguration::new();
        configuration.setWidth(width.max(1));
        configuration.setHeight(height.max(1));
        configuration.setPixelFormat(kCVPixelFormatType_32BGRA);
        configuration.setMinimumFrameInterval(CMTime {
            value: 1,
            timescale: SCREEN_FPS as i32,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        });
        if hears {
            configuration.setCapturesAudio(true);
            configuration.setExcludesCurrentProcessAudio(true);
            configuration.setSampleRate(SOUND_RATE);
            configuration.setChannelCount(1);
        }
        configuration
    }
}

pub(crate) fn has_picker() -> bool {
    AnyClass::get(c"SCContentSharingPicker").is_some()
}

fn pick(feed: &CameraFeed) -> Result<(Picking, Retained<SCContentFilter>), Status> {
    static PRESENTING: Mutex<()> = Mutex::new(());
    let _presentation = PRESENTING.try_lock().map_err(|_| Status::Busy)?;
    let (tell, picks) = mpsc::channel();
    let observer = Picker::new(Picks {
        first: Mutex::new(Some(tell)),
        stream: Mutex::new(None),
        hears: AtomicBool::new(false),
    });
    let shown = Handed(observer.clone());
    DispatchQueue::main().exec_async(move || {
        let observer = shown.observer();
        // SAFETY: ScreenCaptureKit's shared picker, on the main queue; it keeps the observer
        unsafe {
            let picker = SCContentSharingPicker::sharedPicker();
            if OBSERVERS.get() == 0 {
                picker.setActive(true);
            }
            OBSERVERS.set(OBSERVERS.get() + 1);
            picker.addObserver(ProtocolObject::from_ref(&*observer));
            picker.present();
        }
    });
    let picked = picks.recv().unwrap_or(Err(Status::Gone(Phrase::default())));
    let picking = Picking(Some(observer));
    if feed.stop.load(Ordering::Relaxed) {
        return Err(Status::Gone(Phrase::default()));
    }
    Ok((picking, picked?.0))
}

fn heard(feed: &CameraFeed, buffer: &CMSampleBuffer) {
    // SAFETY: the block the system lends with this buffer, not retained, read while the buffer is
    let block = unsafe { CMSampleBufferGetDataBuffer(buffer) };
    if block.is_null() {
        return;
    }
    // SAFETY: as above
    let length = unsafe { CMBlockBufferGetDataLength(block) };
    let mut samples = vec![0f32; length / size_of::<f32>()];
    let bytes = samples.len() * size_of::<f32>();
    // SAFETY: as above, into `samples`, which holds `bytes`
    let copied =
        unsafe { CMBlockBufferCopyDataBytes(block, 0, bytes, samples.as_mut_ptr().cast()) };
    if copied == 0 {
        feed.sound.push(&samples);
    }
}

fn main_display() -> Result<Retained<SCDisplay>, Status> {
    let (tell, told) = mpsc::channel();
    let handler = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            // SAFETY: the content or the error the system lends for this call, one of them set
            let found = match unsafe { (content.as_ref(), error.as_ref()) } {
                (Some(content), _) => {
                    // SAFETY: the content's displays and CoreGraphics' main display, both read only
                    let (displays, main) = unsafe { (content.displays(), CGMainDisplayID()) };
                    let mut listed = (0..displays.count()).map(|at| displays.objectAtIndex(at));
                    let first = displays.firstObject();
                    // SAFETY: a listed display's id, read only
                    listed
                        .find(|display| unsafe { display.displayID() } == main)
                        .or(first)
                        .ok_or(Status::NoDevice)
                }
                (None, Some(error)) => Err(Status::failed(error)),
                (None, None) => Err(Status::NoDevice),
            };
            let _ = tell.send(found);
        },
    );
    // SAFETY: ScreenCaptureKit's documented call; the system copies the block and calls it once
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &handler,
        );
    }
    told.recv().unwrap_or(Err(Status::NoDevice))
}

pub(crate) struct Screen {
    stream: Retained<SCStream>,
    frames: mpsc::Receiver<Result<Got, Status>>,
    wanted: Arc<AtomicBool>,
    shown: bool,
    _output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
    _picking: Picking,
}

pub(crate) fn picked(feed: &Arc<CameraFeed>) -> Result<Screen, Status> {
    let (picking, filter) = pick(feed)?;
    // SAFETY: the picked filter's size in points, read only
    let size = unsafe { filter.contentRect() }.size;
    open(
        feed,
        picking,
        filter,
        points(size.width),
        points(size.height),
    )
}

pub(crate) fn display(feed: &Arc<CameraFeed>) -> Result<Screen, Status> {
    if AnyClass::get(c"SCStream").is_none() {
        return Err(Status::NoDevice);
    }
    if !crate::platform::screen_allowed() {
        return Err(Status::Denied);
    }
    let display = main_display()?;
    // SAFETY: ScreenCaptureKit's documented call and the display's size, read only
    let (filter, width, height) = unsafe {
        let filter = SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            &display,
            &NSArray::<SCWindow>::new(),
        );
        (filter, display.width() as usize, display.height() as usize)
    };
    open(feed, Picking(None), filter, width, height)
}

fn open(
    feed: &Arc<CameraFeed>,
    picking: Picking,
    filter: Retained<SCContentFilter>,
    width: usize,
    height: usize,
) -> Result<Screen, Status> {
    if feed.stop.load(Ordering::Relaxed) {
        return Err(Status::Gone(Phrase::default()));
    }
    let (tell, frames) = mpsc::channel();
    let wanted = Arc::new(AtomicBool::new(false));
    let sound = feed
        .sound
        .wanted
        .load(Ordering::Relaxed)
        .then(|| feed.clone());
    let asked = sound.is_some();
    let output = Output::new(Frames {
        tell,
        wanted: wanted.clone(),
        sound,
    });
    let queue = DispatchQueue::new("industries.ducktape.screen", None);
    let failed = |error: Retained<NSError>| Status::failed(&*error);
    // SAFETY: ScreenCaptureKit's documented calls, on this thread of ours (none needs the main one)
    // SAFETY: whether this macOS captures sound, asked of a configuration of ours
    let hears = asked
        && unsafe { SCStreamConfiguration::new().respondsToSelector(sel!(setCapturesAudio:)) };
    let configuration = configure(width, height, hears);
    let stream = unsafe {
        let stream = SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            &filter,
            &configuration,
            Some(ProtocolObject::from_ref(&*output)),
        );
        stream
            .addStreamOutput_type_sampleHandlerQueue_error(
                ProtocolObject::from_ref(&*output),
                SCStreamOutputType::Screen,
                Some(&queue),
            )
            .map_err(failed)?;
        if hears {
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Audio,
                    Some(&queue),
                )
                .map_err(failed)?;
        }
        stream
    };
    if let Some(observer) = &picking.0 {
        let picks = observer.ivars();
        *picks.stream.lock().unwrap_or_else(PoisonError::into_inner) = Some(stream.clone());
        picks.hears.store(hears, Ordering::Relaxed);
    }
    let (started, start) = mpsc::channel();
    let handler = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: the error the system lends for this call, if any
        let why = unsafe { error.as_ref() }.map(|error| theirs(error));
        let _ = started.send(why);
    });
    // SAFETY: as above; the system copies the block and calls it once
    unsafe { stream.startCaptureWithCompletionHandler(Some(&handler)) };
    match start.recv() {
        Ok(None) => Ok(Screen {
            stream,
            frames,
            wanted,
            shown: false,
            _output: output,
            _queue: queue,
            _picking: picking,
        }),
        Ok(Some(why)) => Err(Status::Failed(why)),
        Err(_) => Err(Status::Failed(phrase!(screen_share_stopped_before_it))),
    }
}

impl Source for Screen {
    fn next(&mut self, wait: Duration, wanted: bool, _: bool) -> Result<Got, Status> {
        self.wanted.store(wanted, Ordering::Relaxed);
        match self.frames.recv_timeout(wait) {
            Ok(got) => {
                self.shown |= got.is_ok();
                got
            }
            Err(mpsc::RecvTimeoutError::Timeout) if self.shown => Ok(Got::Frame),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(Got::Nothing),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Status::Gone(Phrase::default())),
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: stops the stream this owns; no completion is asked for
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}
