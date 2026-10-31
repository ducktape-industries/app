//! macOS: the main display through a ScreenCaptureKit stream of ours, as a shared screen's
//! pictures, at most SCREEN_FPS a second at the display's size in points, and when asked the
//! sound the Mac plays, none of ours; Gone when the system stops the stream.
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, sel};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_core_video::kCVPixelFormatType_32BGRA;
use objc2_foundation::{NSArray, NSError, NSObject};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamOutput, SCStreamOutputType, SCWindow,
};

use crate::backend::{Got, Source, Status};
use crate::feed::CameraFeed;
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
            let why = error.localizedDescription().to_string();
            let _ = self.ivars().tell.send(Err(Status::Gone(why)));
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
                (None, Some(error)) => {
                    Err(Status::Failed(error.localizedDescription().to_string()))
                }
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
}

pub(crate) fn open(feed: &Arc<CameraFeed>) -> Result<Screen, Status> {
    if AnyClass::get(c"SCStream").is_none() {
        return Err(Status::NoDevice);
    }
    if !crate::platform::screen_allowed() {
        return Err(Status::Denied);
    }
    let display = main_display()?;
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
    let failed =
        |error: Retained<NSError>| Status::Failed(error.localizedDescription().to_string());
    // SAFETY: ScreenCaptureKit's documented calls, on this thread of ours (none needs the main one)
    let stream = unsafe {
        let filter = SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            &display,
            &NSArray::<SCWindow>::new(),
        );
        let configuration = SCStreamConfiguration::new();
        configuration.setWidth(display.width().max(1) as usize);
        configuration.setHeight(display.height().max(1) as usize);
        configuration.setPixelFormat(kCVPixelFormatType_32BGRA);
        configuration.setMinimumFrameInterval(CMTime {
            value: 1,
            timescale: SCREEN_FPS as i32,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        });
        let hears = asked && configuration.respondsToSelector(sel!(setCapturesAudio:));
        if hears {
            configuration.setCapturesAudio(true);
            configuration.setExcludesCurrentProcessAudio(true);
            configuration.setSampleRate(SOUND_RATE);
            configuration.setChannelCount(1);
        }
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
    let (started, start) = mpsc::channel();
    let handler = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: the error the system lends for this call, if any
        let why = unsafe { error.as_ref() }.map(|error| error.localizedDescription().to_string());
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
        }),
        Ok(Some(why)) => Err(Status::Failed(why)),
        Err(_) => Err(Status::Failed(
            "the screen stopped before it started".into(),
        )),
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
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Status::Gone(String::new())),
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: stops the stream this owns; no completion is asked for
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}
