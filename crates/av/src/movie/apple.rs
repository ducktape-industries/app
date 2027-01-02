//! A video file through AVFoundation, which reads the ranges it wants through a resource loader over its `MovieBytes`; the
//! loader keeps why the last read failed, since an `NSError` hands back one language. The system's VP9 decoder is asked for
//! by a function looked up as the app runs: iOS has it from 26.2 on, and an app linked to it starts on none before.
use ducktape_locale::Phrase;
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, class, define_class, msg_send};
use objc2_av_foundation::AVAssetResourceLoaderDelegate;
use objc2_core_foundation::CGAffineTransform;
use objc2_core_media::{
    CMTime, CMVideoFormatDescription, CMVideoFormatDescriptionGetDimensions,
    CMVideoFormatDescriptionGetPresentationDimensions, kCMTimeZero,
};
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSNotification, NSNotificationCenter, NSNumber, NSObject,
    NSSize, NSString,
};

use super::{MovieBytes, Reached, unread};
use crate::backend::Picture;
use crate::feed::in_english;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits: usize,
        row: usize,
        space: *mut c_void,
        info: u32,
    ) -> *mut c_void;
    fn CGContextDrawImage(context: *mut c_void, rect: Rect, image: *const c_void);
    fn CGContextRelease(context: *mut c_void);
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVPlayerItemFailedToPlayToEndTimeErrorKey: *const NSString;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const IN_ANY_LOADED_LIBRARY: *mut c_void = -2isize as *mut c_void;
const VP9: u32 = u32::from_be_bytes(*b"vp09");
const AV1: u32 = u32::from_be_bytes(*b"av01");
const VIDEO: &str = "vide";

type AskForDecoder = unsafe extern "C" fn(u32);

fn ask_for_decoder() -> Option<AskForDecoder> {
    let name = c"VTRegisterSupplementalVideoDecoderIfAvailable";
    // SAFETY: a lookup by name; VideoToolbox's header declares the function with this signature
    unsafe {
        let found = dlsym(IN_ANY_LOADED_LIBRARY, name.as_ptr());
        std::mem::transmute::<*mut c_void, Option<AskForDecoder>>(found)
    }
}

fn ask_for_vp9_once() {
    static ASKED: Once = Once::new();
    ASKED.call_once(|| {
        if let Some(ask) = ask_for_decoder() {
            // SAFETY: VideoToolbox's documented request, which changes nothing where it has no such decoder
            unsafe { ask(VP9) }
        }
    });
}

#[repr(C)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

const ENDED: &str = "AVPlayerItemDidPlayToEndTimeNotification";
const FAILED: &str = "AVPlayerItemFailedToPlayToEndTimeNotification";
const READY: isize = 1;
const ITEM_FAILED: isize = 2;
const WAITS_TO_PLAY: isize = 1;
/// What making a player asks the file for at once: `videoCompositionWithPropertiesOfAsset:` wants both read before it is
/// called, its documentation says.
const NEEDED: [&str; 2] = ["tracks", "duration"];
const GEOMETRY: [&str; 3] = ["preferredTransform", "naturalSize", "formatDescriptions"];
const LOADED: isize = 2;
const ADDRESS: &str = "ducktape-movie://file";
const PREMULTIPLIED_FIRST: u32 = 2;
const LITTLE_32: u32 = 2 << 12;

pub(super) struct Player {
    asset: Retained<AnyObject>,
    heard: Arc<dyn Fn() + Send + Sync>,
    ended: Arc<AtomicBool>,
    poster: Arc<Mutex<Option<Picture>>>,
    opening: Option<Opening>,
    playing: Option<Playing>,
    posters: Option<Retained<AnyObject>>,
    loader: Retained<Loader>,
    _queue: DispatchRetained<DispatchQueue>,
}

/// What the film is asked for before its file is read as far as a player needs ([`NEEDED`]). An asset asked for what it
/// has not read yet holds whoever asks until the bytes are here, and that is the thread that draws the window.
struct Opening {
    track: Option<Retained<AnyObject>>,
    is_read: Arc<AtomicBool>,
    plays: bool,
    at_ms: Option<u64>,
}

struct Playing {
    player: Retained<AnyObject>,
    item: Retained<AnyObject>,
    output: Retained<AnyObject>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    plays: Cell<bool>,
    /// Where it goes next, once it has come where it is going.
    waits: Cell<Option<u64>>,
    /// Which moment it gave a picture of last: its output has no new one for that very moment.
    given: Cell<Option<CMTime>>,
    /// Whether that is where it was sent last.
    is_given: Cell<bool>,
    going: Arc<AtomicBool>,
    stopped: Arc<Mutex<Option<Phrase>>>,
}

// SAFETY: the asset, the generator, the player, its item and its output are made on one thread and
// then used only from the thread that holds the `Player`; AVFoundation allows each of them on any
// one thread at a time
unsafe impl Send for Player {}

const UNPLAYED: Phrase = crate::sentences::system_cant_play_this_video;

fn refused_by_the_system(why: &NSError) -> Phrase {
    let why = crate::feed::theirs(why);
    phrase!(system_cant_play_this_video_why, why)
}

fn undecoded(format: u32) -> Phrase {
    #[cfg(target_os = "ios")]
    let before_the_vp9_decoder = format == VP9 && ask_for_decoder().is_none();
    #[cfg(target_os = "ios")]
    if before_the_vp9_decoder {
        return phrase!(vp9_videos_play_on_ios);
    }
    let format = match format {
        VP9 => "VP9".to_owned(),
        AV1 => "AV1".to_owned(),
        other => String::from_utf8_lossy(&other.to_be_bytes())
            .trim()
            .to_owned(),
    };
    phrase!(this_device_cant_play_format, format = format)
}

impl Player {
    pub(super) fn open(
        bytes: Arc<dyn MovieBytes>,
        name: &str,
        poster: bool,
        heard: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, Phrase> {
        let unopened = || phrase!(system_cant_open_this_video);
        ask_for_vp9_once();
        let queue = DispatchQueue::new("industries.ducktape.movie", None);
        let loader = Loader::new(Loading {
            bytes,
            kind: kind(name),
            length: Arc::default(),
            reads: Arc::default(),
            refused: Arc::default(),
        });
        let address = NSString::from_str(ADDRESS);
        // SAFETY: AVFoundation's documented constructors and setters, each on an object made here;
        // the loader and its queue live as long as the asset's player, which holds them
        let asset = unsafe {
            let url: Option<Retained<AnyObject>> =
                msg_send![class!(NSURL), URLWithString: &*address];
            let url = url.ok_or_else(unopened)?;
            let asset: Option<Retained<AnyObject>> = msg_send![
                class!(AVURLAsset),
                URLAssetWithURL: &*url,
                options: None::<&AnyObject>
            ];
            let asset = asset.ok_or_else(unopened)?;
            let resources: Option<Retained<AnyObject>> = msg_send![&*asset, resourceLoader];
            let resources = resources.ok_or_else(unopened)?;
            let _: () = msg_send![&*resources, setDelegate: &*loader, queue: &*queue];
            asset
        };
        let heard: Arc<dyn Fn() + Send + Sync> = Arc::from(heard);
        let drawn = Arc::default();
        let posters = (poster)
            .then(|| posters(&asset, Arc::clone(&drawn), heard.clone()))
            .flatten();
        Ok(Self {
            asset,
            heard,
            ended: Arc::new(AtomicBool::new(false)),
            poster: drawn,
            opening: None,
            playing: None,
            posters,
            loader,
            _queue: queue,
        })
    }

    pub(super) fn play(&mut self) -> Result<(), Phrase> {
        let Some(playing) = &self.playing else {
            self.ended.store(false, Ordering::Relaxed);
            self.opening().plays = true;
            return self.goes_on();
        };
        playing.plays.set(true);
        if playing.waits.get().is_none() {
            playing.play();
        }
        Ok(())
    }

    /// Goes on from there, or stands there: a film that is not played, or no longer is, is held.
    pub(super) fn go_to(&mut self, at_ms: u64) -> Result<(), Phrase> {
        self.ended.store(false, Ordering::Relaxed);
        let Some(playing) = &self.playing else {
            self.opening().at_ms = Some(at_ms);
            return self.goes_on();
        };
        self.loader.reads_anew();
        playing.waits.set(Some(at_ms));
        playing.goes(&self.heard);
        Ok(())
    }

    fn opening(&mut self) -> &mut Opening {
        let (asset, heard, loader) = (&self.asset, &self.heard, &self.loader);
        self.opening.get_or_insert_with(|| {
            loader.reads_anew();
            Opening {
                track: None,
                is_read: reads_as_far_as_needed(asset, NEEDED, heard.clone()),
                plays: false,
                at_ms: None,
            }
        })
    }

    /// Does what was asked of it meanwhile, once its file is read that far.
    pub(super) fn goes_on(&mut self) -> Result<(), Phrase> {
        let is_read = |opening: &mut Opening| opening.is_read.load(Ordering::Acquire);
        let Some(mut opening) = self.opening.take_if(is_read) else {
            return Ok(());
        };
        let compose = match &opening.track {
            Some(track) => {
                self.read(track, GEOMETRY)?;
                needs_composition(track)
            }
            None => {
                self.read(&self.asset, NEEDED)?;
                let tracks = video_tracks(&self.asset);
                if tracks.len() == 1 {
                    let track = tracks.firstObject().ok_or(UNPLAYED)?;
                    opening.is_read = reads_as_far_as_needed(&track, GEOMETRY, self.heard.clone());
                    opening.track = Some(track);
                    self.opening = Some(opening);
                    return Ok(());
                }
                !tracks.is_empty()
            }
        };
        let playing = self.playing(compose)?;
        playing.plays.set(opening.plays);
        playing.waits.set(opening.at_ms);
        match opening.at_ms {
            Some(_) => playing.goes(&self.heard),
            None if opening.plays => playing.play(),
            None => {}
        }
        self.playing = Some(playing);
        Ok(())
    }

    /// Whether it gave the picture of where it was sent last.
    pub(super) fn is_there(&self) -> bool {
        self.opening.is_none() && self.playing.as_ref().is_none_or(Playing::is_there)
    }

    pub(super) fn reached(&self) -> Reached {
        self.playing
            .as_ref()
            .map(Playing::reached)
            .unwrap_or_default()
    }

    pub(super) fn finish(&mut self) {
        self.opening = None;
        self.playing = None;
    }

    pub(super) fn pause(&mut self) {
        if let Some(opening) = &mut self.opening {
            opening.plays = false;
        }
        if let Some(playing) = &self.playing {
            playing.plays.set(false);
            // SAFETY: AVPlayer's documented `pause`
            unsafe { msg_send![&*playing.player, pause] }
        }
    }

    pub(super) fn poster(&self) -> Option<Picture> {
        self.poster.lock().expect("movie poster").take()
    }

    pub(super) fn picture(&self) -> Option<Picture> {
        let playing = self.playing.as_ref()?;
        let picture = playing.picture();
        playing.goes(&self.heard);
        picture
    }

    pub(super) fn failure(&self) -> Option<Phrase> {
        let playing = self.playing.as_ref()?;
        let stands_still = || playing.waits_for_bytes() && self.loader.lacks_bytes();
        let why = (playing.refused())
            .or_else(|| playing.stopped())
            .or_else(|| stands_still().then_some(UNPLAYED))?;
        let read = self.loader.unread();
        let known = read.or_else(|| undecodable(&self.asset).map(undecoded));
        Some(known.unwrap_or(why))
    }

    fn read<const N: usize>(&self, source: &AnyObject, keys: [&str; N]) -> Result<(), Phrase> {
        for key in keys {
            let mut error: Option<Retained<NSError>> = None;
            // SAFETY: AVAsynchronousKeyValueLoading's documented state of a completed load, and its error
            let status: isize = unsafe {
                msg_send![source, statusOfValueForKey: &*NSString::from_str(key), error: &mut error]
            };
            if status != LOADED {
                let why = || error.as_deref().map_or(UNPLAYED, refused_by_the_system);
                return Err(self.loader.unread().unwrap_or_else(why));
            }
        }
        Ok(())
    }

    pub(super) fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    fn playing(&self, compose: bool) -> Result<Playing, Phrase> {
        let unplayed = || UNPLAYED;
        let asset = &*self.asset;
        // SAFETY: AVFoundation's documented constructors and setters, each on an object made here
        let (player, item, output) = unsafe {
            let item: Option<Retained<AnyObject>> =
                msg_send![class!(AVPlayerItem), playerItemWithAsset: asset];
            let item = item.ok_or_else(unplayed)?;
            let upright: Option<Retained<AnyObject>> = if compose {
                msg_send![
                    class!(AVMutableVideoComposition),
                    videoCompositionWithPropertiesOfAsset: asset
                ]
            } else {
                None
            };
            if let Some(upright) = upright {
                let size: NSSize = msg_send![&*upright, renderSize];
                let holds_a_picture = size.width > 0. && size.height > 0.;
                if holds_a_picture {
                    let _: () = msg_send![&*item, setVideoComposition: &*upright];
                }
            }
            let allocated: Allocated<AnyObject> = msg_send![class!(AVPlayerItemVideoOutput), alloc];
            let output: Option<Retained<AnyObject>> =
                msg_send![allocated, initWithPixelBufferAttributes: &*bgra()];
            let output = output.ok_or_else(unplayed)?;
            let _: () = msg_send![&*item, addOutput: &*output];
            let player: Option<Retained<AnyObject>> =
                msg_send![class!(AVPlayer), playerWithPlayerItem: &*item];
            (player.ok_or_else(unplayed)?, item, output)
        };
        let center = NSNotificationCenter::defaultCenter();
        let stopped = Arc::new(Mutex::new(None));
        let observers = [(ENDED, true), (FAILED, false)]
            .into_iter()
            .map(|(name, ends)| {
                let (ended, heard) = (self.ended.clone(), self.heard.clone());
                let stopped = stopped.clone();
                let told = RcBlock::new(move |note: NonNull<NSNotification>| {
                    match ends {
                        true => ended.store(true, Ordering::Relaxed),
                        // SAFETY: the notification the center lends for this call
                        false => {
                            let why = why_stopped(unsafe { note.as_ref() });
                            *stopped.lock().expect("why a movie stopped") = Some(why);
                        }
                    }
                    heard();
                });
                // SAFETY: the center copies the block and calls it on the posting thread until
                // the observer is removed, which `drop` does
                unsafe {
                    center.addObserverForName_object_queue_usingBlock(
                        Some(&NSString::from_str(name)),
                        Some(&*item),
                        None,
                        &told,
                    )
                }
            })
            .collect();
        Ok(Playing {
            player,
            item,
            output,
            observers,
            plays: Cell::new(false),
            waits: Cell::new(None),
            given: Cell::new(None),
            is_given: Cell::new(false),
            going: Arc::default(),
            stopped,
        })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.playing = None;
        if self.opening.take().is_some() {
            // SAFETY: AVAsset's documented cancel of what it has yet to read
            unsafe { msg_send![&*self.asset, cancelLoading] }
        }
        if let Some(posters) = &self.posters {
            // SAFETY: AVAssetImageGenerator's documented cancel of what it has yet to draw
            unsafe { msg_send![&**posters, cancelAllCGImageGeneration] }
        }
        let reads = std::mem::take(&mut *self.loader.ivars().reads.lock().expect("movie reads"));
        drop(reads);
    }
}

impl Playing {
    fn play(&self) {
        // SAFETY: AVPlayer's documented `play`
        unsafe { msg_send![&*self.player, play] }
    }

    /// Whether it is to play and has nothing to go on with.
    fn waits_for_bytes(&self) -> bool {
        // SAFETY: AVPlayer's documented `timeControlStatus`
        let status: isize = unsafe { msg_send![&*self.player, timeControlStatus] };
        status == WAITS_TO_PLAY
    }

    /// The system raises an exception where one that is not ready is sent anywhere.
    fn is_ready(&self) -> bool {
        // SAFETY: AVPlayer's and AVPlayerItem's documented `status`
        let status: [isize; 2] = unsafe {
            [
                msg_send![&*self.player, status],
                msg_send![&*self.item, status],
            ]
        };
        status == [READY; 2]
    }

    /// Starts for where it was sent last. It goes to one place at a time, since a player sent on
    /// from where it has not come yet shows nothing on the way, and a hand that drags is to see
    /// the pictures it passes.
    fn goes(&self, heard: &Arc<dyn Fn() + Send + Sync>) {
        let waits = self.waits.get();
        let next = waits.filter(|_| !self.going.load(Ordering::Acquire) && self.is_ready());
        let Some(at_ms) = next else {
            return;
        };
        self.waits.set(None);
        self.is_given.set(false);
        self.going.store(true, Ordering::Release);
        let (going, heard) = (self.going.clone(), heard.clone());
        let came = RcBlock::new(move |_: Bool| {
            going.store(false, Ordering::Release);
            heard();
        });
        let at_ms = i64::try_from(self.reached().taken_to(at_ms)).unwrap_or(i64::MAX);
        // SAFETY: AVPlayer's documented seek to that very picture; it copies the block and calls
        // it once, as it came or was sent elsewhere
        unsafe {
            let () = msg_send![
                &*self.player,
                seekToTime: CMTime::new(at_ms, 1000),
                toleranceBefore: kCMTimeZero,
                toleranceAfter: kCMTimeZero,
                completionHandler: &*came
            ];
        }
        if self.plays.get() {
            self.play();
        }
    }

    fn is_there(&self) -> bool {
        let is_on_its_way = self.waits.get().is_some() | self.going.load(Ordering::Acquire);
        self.is_given.get() & !is_on_its_way
    }

    fn reached(&self) -> Reached {
        // SAFETY: AVPlayerItem's documented times
        let (at, length): (CMTime, CMTime) = unsafe {
            (
                msg_send![&*self.item, currentTime],
                msg_send![&*self.item, duration],
            )
        };
        Reached {
            at_ms: milliseconds(at),
            length_ms: milliseconds(length),
        }
    }

    fn picture(&self) -> Option<Picture> {
        if self.going.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: the item's clock and its output's documented copy of the picture for that time,
        // a buffer the caller owns and releases below
        unsafe {
            let now: CMTime = msg_send![&*self.item, currentTime];
            let fresh: Bool = msg_send![&*self.output, hasNewPixelBufferForItemTime: now];
            if !fresh.as_bool() {
                let is_given = self
                    .given
                    .get()
                    .is_some_and(|given| now.compare(given) == 0);
                self.is_given.set(self.is_given.get() | is_given);
                return None;
            }
            let copied: *mut CVPixelBuffer = msg_send![
                &*self.output,
                copyPixelBufferForItemTime: now,
                itemTimeForDisplay: std::ptr::null_mut::<CMTime>()
            ];
            let copied = NonNull::new(copied)?;
            self.given.set(Some(now));
            self.is_given.set(true);
            let picture = crate::apple::picture(copied.as_ref(), false);
            CFRelease(copied.as_ptr().cast());
            picture
        }
    }

    fn refused(&self) -> Option<Phrase> {
        // SAFETY: AVPlayerItem's documented `status` and `error`
        unsafe {
            let status: isize = msg_send![&*self.item, status];
            if status != ITEM_FAILED {
                return None;
            }
            let error: Option<Retained<NSError>> = msg_send![&*self.item, error];
            Some(error.map_or_else(|| UNPLAYED, |error| refused_by_the_system(&error)))
        }
    }

    fn stopped(&self) -> Option<Phrase> {
        self.stopped.lock().expect("why a movie stopped").clone()
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for observer in &self.observers {
            // SAFETY: an observer this player added
            unsafe { center.removeObserver(observer.as_ref()) };
        }
        // SAFETY: AVPlayer's documented `pause` and item replacement, letting the file go
        unsafe {
            let _: () = msg_send![&*self.player, pause];
            let _: () =
                msg_send![&*self.player, replaceCurrentItemWithPlayerItem: None::<&AnyObject>];
        }
    }
}

/// None where it says none, as the length of a film whose file was not read yet.
fn milliseconds(time: CMTime) -> u64 {
    // SAFETY: CoreMedia's documented reading, no number or an endless one for a time that says none
    let seconds = unsafe { time.seconds() };
    match seconds.is_finite() {
        true => (seconds * 1000.) as u64,
        false => 0,
    }
}

fn why_stopped(note: &NSNotification) -> Phrase {
    // SAFETY: AVFoundation's documented key, a constant it exports
    let key = unsafe { &*AVPlayerItemFailedToPlayToEndTimeErrorKey };
    let error = note.userInfo().and_then(|about| about.objectForKey(key));
    match error
        .as_deref()
        .and_then(AnyObject::downcast_ref::<NSError>)
    {
        Some(error) => refused_by_the_system(error),
        None => UNPLAYED,
    }
}

fn video_tracks(asset: &AnyObject) -> Retained<NSArray<AnyObject>> {
    // SAFETY: AVAsset's documented tracks of the given type
    unsafe { msg_send![asset, tracksWithMediaType: &*NSString::from_str(VIDEO)] }
}

fn needs_composition(track: &AnyObject) -> bool {
    // SAFETY: the video track's properties, whose asynchronous loads have all succeeded
    let (turn, natural, formats): (CGAffineTransform, NSSize, Retained<NSArray<AnyObject>>) = unsafe {
        (
            msg_send![track, preferredTransform],
            msg_send![track, naturalSize],
            msg_send![track, formatDescriptions],
        )
    };
    let identity = CGAffineTransform {
        a: 1.,
        b: 0.,
        c: 0.,
        d: 1.,
        tx: 0.,
        ty: 0.,
    };
    let transformed = turn != identity || formats.is_empty();
    if transformed {
        return true;
    }
    formats.iter().any(|format| {
        // SAFETY: each element is a video format from this track, read before and after aspect and aperture correction
        let (encoded, shown) = unsafe {
            let format = video_format(&format);
            (
                CMVideoFormatDescriptionGetDimensions(format),
                CMVideoFormatDescriptionGetPresentationDimensions(format, true, true),
            )
        };
        shown != natural
            || f64::from(encoded.width) != natural.width
            || f64::from(encoded.height) != natural.height
    })
}

unsafe fn video_format(format: &AnyObject) -> &CMVideoFormatDescription {
    // SAFETY: each element of a video track's formatDescriptions is a CMVideoFormatDescription, borrowed for this read
    unsafe { &*std::ptr::from_ref(format).cast() }
}

fn undecodable(asset: &AnyObject) -> Option<u32> {
    // SAFETY: AVAsset's documented tracks and each track's documented facts; `formats` keeps the CMFormatDescription read
    unsafe {
        let tracks = video_tracks(asset);
        let decodable = |track: &Retained<AnyObject>| -> bool {
            let decodable: Bool = msg_send![&**track, isDecodable];
            decodable.as_bool()
        };
        if tracks.iter().any(|track| decodable(&track)) {
            return None;
        }
        let track = tracks.firstObject()?;
        let formats: Retained<NSArray<AnyObject>> = msg_send![&*track, formatDescriptions];
        let format = formats.firstObject()?;
        Some(video_format(&format).media_sub_type())
    }
}

/// Reads the file as far as a player needs, and tells when it did or could not.
fn reads_as_far_as_needed<const N: usize>(
    source: &AnyObject,
    needed: [&str; N],
    heard: Arc<dyn Fn() + Send + Sync>,
) -> Arc<AtomicBool> {
    let is_read = Arc::new(AtomicBool::new(false));
    let read = is_read.clone();
    let told = RcBlock::new(move || {
        read.store(true, Ordering::Release);
        heard();
    });
    let keys = NSArray::from_retained_slice(&needed.map(NSString::from_str));
    // SAFETY: AVAsynchronousKeyValueLoading's asynchronous load; it copies the block and calls it once, on any thread, also for
    // a load that failed or was cancelled
    unsafe {
        let () = msg_send![
            source,
            loadValuesAsynchronouslyForKeys: &*keys,
            completionHandler: &*told
        ];
    }
    is_read
}

fn posters(
    asset: &AnyObject,
    poster: Arc<Mutex<Option<Picture>>>,
    heard: Arc<dyn Fn() + Send + Sync>,
) -> Option<Retained<AnyObject>> {
    // SAFETY: AVAssetImageGenerator's documented constructor, setter and asynchronous draw; the
    // generator copies the block and calls it once, on a thread of its own, with an image it owns
    unsafe {
        let generator: Option<Retained<AnyObject>> =
            msg_send![class!(AVAssetImageGenerator), assetImageGeneratorWithAsset: asset];
        let generator = generator?;
        let _: () = msg_send![&*generator, setAppliesPreferredTrackTransform: Bool::YES];
        let start: Option<Retained<AnyObject>> =
            msg_send![class!(NSValue), valueWithCMTime: kCMTimeZero];
        let times: Option<Retained<AnyObject>> =
            msg_send![class!(NSArray), arrayWithObject: &*start?];
        let drawn = RcBlock::new(
            move |_: CMTime, image: *const c_void, _: CMTime, _: isize, _: *mut AnyObject| {
                if let Some(picture) = picture_of(image) {
                    *poster.lock().expect("movie poster") = Some(picture);
                    heard();
                }
            },
        );
        let _: () = msg_send![
            &*generator,
            generateCGImagesAsynchronouslyForTimes: &*times?,
            completionHandler: &*drawn
        ];
        Some(generator)
    }
}

fn picture_of(image: *const c_void) -> Option<Picture> {
    if image.is_null() {
        return None;
    }
    // SAFETY: CoreGraphics' documented drawing of the image into a bitmap of ours, BGRA in its
    // rows, top to bottom; the context and its colour space are released here
    unsafe {
        let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
        if width == 0 || height == 0 {
            return None;
        }
        let mut bgra = vec![0u8; width * height * 4];
        let space = CGColorSpaceCreateDeviceRGB();
        let context = CGBitmapContextCreate(
            bgra.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            space,
            PREMULTIPLIED_FIRST | LITTLE_32,
        );
        CGColorSpaceRelease(space);
        if context.is_null() {
            return None;
        }
        let whole = Rect {
            x: 0.,
            y: 0.,
            width: width as f64,
            height: height as f64,
        };
        CGContextDrawImage(context, whole, image);
        CGContextRelease(context);
        Some(Picture {
            width: width as u32,
            height: height as u32,
            bgra,
        })
    }
}

fn bgra() -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: a CFString is an NSString (toll-free bridged)
    let key: &NSString =
        unsafe { &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString) };
    let bgra = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
    let bgra: &AnyObject = &bgra;
    NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[bgra])
}

fn kind(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("mp4") => "public.mpeg-4",
        Some("m4v") => "com.apple.m4v-video",
        _ => "com.apple.quicktime-movie",
    }
}

struct Loading {
    bytes: Arc<dyn MovieBytes>,
    kind: &'static str,
    length: Arc<Mutex<Option<u64>>>,
    reads: Arc<Mutex<HashMap<usize, Box<dyn Send>>>>,
    refused: Refused,
}

/// Why a read failed since the film was last asked for or sent anywhere.
type Refused = Arc<Mutex<Option<Phrase>>>;

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Loader` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "DucktapeMovieBytes"]
    #[ivars = Loading]
    struct Loader;

    unsafe impl NSObjectProtocol for Loader {}

    unsafe impl AVAssetResourceLoaderDelegate for Loader {
        #[unsafe(method(resourceLoader:shouldWaitForLoadingOfRequestedResource:))]
        fn asked(&self, _: &AnyObject, request: &AnyObject) -> Bool {
            // SAFETY: the request AVFoundation lends for this call, kept until it is answered
            let request =
                unsafe { Retained::retain(request as *const AnyObject as *mut AnyObject) };
            match request {
                Some(request) => {
                    self.load(Arc::new(Asked(request)));
                    Bool::YES
                }
                None => Bool::NO,
            }
        }

        #[unsafe(method(resourceLoader:didCancelLoadingRequest:))]
        fn cancelled(&self, _: &AnyObject, request: &AnyObject) {
            let stopped = (self.ivars().reads.lock().expect("movie reads")).remove(&key(request));
            drop(stopped);
        }
    }
);

impl Loader {
    fn new(loading: Loading) -> Retained<Self> {
        let this = Self::alloc().set_ivars(loading);
        // SAFETY: NSObject's init
        unsafe { msg_send![super(this), init] }
    }

    fn unread(&self) -> Option<Phrase> {
        let refused = self.ivars().refused.lock().expect("a movie's reads");
        refused.as_ref().map(unread)
    }

    fn reads_anew(&self) {
        *self.ivars().refused.lock().expect("a movie's reads") = None;
    }

    /// Whether a read failed and none is on its way. Once the system's player has played all it had, it asks no more for
    /// what it was refused until it is sent somewhere, nor does it say that it stopped: it waits for good.
    fn lacks_bytes(&self) -> bool {
        let Loading { reads, refused, .. } = self.ivars();
        let was_refused = refused.lock().expect("a movie's reads").is_some();
        was_refused && reads.lock().expect("movie reads").is_empty()
    }

    fn load(&self, asked: Arc<Asked>) {
        let Loading {
            bytes,
            kind,
            length,
            reads,
            refused,
        } = self.ivars();
        let (reader, kind, known, reads) = (bytes.clone(), *kind, length.clone(), reads.clone());
        let refused = refused.clone();
        let then = move |length: Result<u64, Phrase>| {
            let length = match length {
                Ok(length) => length,
                Err(why) => return asked.fail(&refused, why),
            };
            *known.lock().expect("movie length") = Some(length);
            asked.describe(kind, length);
            let Some((offset, len)) = asked.range(length).filter(|(_, len)| *len > 0) else {
                return asked.finish();
            };
            let key = asked.key();
            let ended = Arc::new(AtomicBool::new(false));
            let (to, done, open) = (asked.clone(), ended.clone(), reads.clone());
            let piece = Box::new(move |piece: &[u8]| autoreleasepool(|_| to.respond(piece)));
            let to = asked.clone();
            let end = move |result: Result<(), Phrase>| {
                done.store(true, Ordering::Release);
                let read = open.lock().expect("movie reads").remove(&key);
                drop(read);
                match result {
                    Ok(()) => to.finish(),
                    Err(why) => to.fail(&refused, why),
                }
            };
            let end = Box::new(move |result| autoreleasepool(move |_| end(result)));
            let read = reader.read(offset, len, piece, end);
            let mut open = reads.lock().expect("movie reads");
            if !ended.load(Ordering::Acquire) && !asked.cancelled() {
                open.insert(key, read);
            }
        };
        let cached = *length.lock().expect("movie length");
        match cached {
            Some(length) => then(Ok(length)),
            None => bytes.length(Box::new(move |length| {
                autoreleasepool(move |_| then(length))
            })),
        }
    }
}

fn key(request: &AnyObject) -> usize {
    request as *const AnyObject as usize
}

struct Asked(Retained<AnyObject>);

// SAFETY: a loading request takes each answer, one message, on any thread
unsafe impl Send for Asked {}
unsafe impl Sync for Asked {}

impl Asked {
    fn key(&self) -> usize {
        key(&self.0)
    }

    fn cancelled(&self) -> bool {
        // SAFETY: AVAssetResourceLoadingRequest's documented `isCancelled`
        let cancelled: Bool = unsafe { msg_send![&*self.0, isCancelled] };
        cancelled.as_bool()
    }

    fn describe(&self, kind: &str, length: u64) {
        // SAFETY: the request's documented content information, which it asks for when present
        unsafe {
            let information: Option<Retained<AnyObject>> =
                msg_send![&*self.0, contentInformationRequest];
            if let Some(information) = information {
                let kind = NSString::from_str(kind);
                let length = i64::try_from(length).unwrap_or(i64::MAX);
                let _: () = msg_send![&*information, setContentType: &*kind];
                let _: () = msg_send![&*information, setContentLength: length];
                let _: () = msg_send![&*information, setByteRangeAccessSupported: Bool::YES];
            }
        }
    }

    fn range(&self, length: u64) -> Option<(u64, u64)> {
        // SAFETY: the request's documented data request and its range
        unsafe {
            let data: Option<Retained<AnyObject>> = msg_send![&*self.0, dataRequest];
            let data = data?;
            let offset: i64 = msg_send![&*data, requestedOffset];
            let asked: isize = msg_send![&*data, requestedLength];
            let to_end: Bool = msg_send![&*data, requestsAllDataToEndOfResource];
            let offset = u64::try_from(offset).unwrap_or(0).min(length);
            let left = length - offset;
            let len = match to_end.as_bool() {
                true => left,
                false => u64::try_from(asked).unwrap_or(0).min(left),
            };
            Some((offset, len))
        }
    }

    fn respond(&self, piece: &[u8]) {
        if self.cancelled() {
            return;
        }
        // SAFETY: NSData copies the piece; the data request takes it in order
        unsafe {
            let data: Option<Retained<AnyObject>> = msg_send![&*self.0, dataRequest];
            let Some(data) = data else {
                return;
            };
            let bytes: Option<Retained<AnyObject>> = msg_send![
                class!(NSData),
                dataWithBytes: piece.as_ptr().cast::<c_void>(),
                length: piece.len()
            ];
            if let Some(bytes) = bytes {
                let _: () = msg_send![&*data, respondWithData: &*bytes];
            }
        }
    }

    fn finish(&self) {
        if !self.cancelled() {
            // SAFETY: AVAssetResourceLoadingRequest's documented `finishLoading`
            unsafe { msg_send![&*self.0, finishLoading] }
        }
    }

    fn fail(&self, refused: &Refused, why: Phrase) {
        if self.cancelled() {
            return;
        }
        *refused.lock().expect("a movie's reads") = Some(why.clone());
        let described = NSString::from_str("NSLocalizedDescription");
        let why = NSString::from_str(&in_english(why));
        let why: &AnyObject = &why;
        let about = NSDictionary::<NSString, AnyObject>::from_slices(&[&*described], &[why]);
        let domain = NSString::from_str("industries.ducktape.movie");
        // SAFETY: NSError's documented constructor and the request's documented failure
        unsafe {
            let error: Option<Retained<NSError>> = msg_send![
                class!(NSError),
                errorWithDomain: &*domain,
                code: 1isize,
                userInfo: &*about
            ];
            let _: () = msg_send![&*self.0, finishLoadingWithError: error.as_deref()];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;
    use objc2::Message;
    use objc2::rc::Weak;
    use std::sync::mpsc;

    #[link(name = "VideoToolbox", kind = "framework")]
    unsafe extern "C" {
        fn VTIsHardwareDecodeSupported(format: u32) -> u8;
    }

    struct Kept(Vec<u8>);

    impl MovieBytes for Kept {
        fn length(&self, answer: Box<dyn FnOnce(Result<u64, Phrase>) + Send>) {
            answer(Ok(self.0.len() as u64));
        }

        fn read(
            &self,
            offset: u64,
            len: u64,
            mut piece: crate::MoviePiece,
            end: crate::MovieEnd,
        ) -> Box<dyn Send> {
            piece(&self.0[offset as usize..(offset + len) as usize]);
            end(Ok(()));
            Box::new(())
        }
    }

    #[test]
    fn a_file_that_holds_no_video_is_played_without_bringing_the_app_down() {
        let (mut player, heard) = opened(Kept(vec![7; 4096]));
        assert_eq!(player.play(), Ok(()));
        assert!(plays_once_it_is_read(&mut player, &heard).is_err());
        assert!(player.picture().is_none());
    }

    fn opened(file: impl MovieBytes + 'static) -> (Player, mpsc::Receiver<()>) {
        let (tell, heard) = mpsc::channel();
        let told = Box::new(move || {
            let _ = tell.send(());
        });
        let player = Player::open(Arc::new(file), "holiday.mp4", false, told);
        (player.unwrap(), heard)
    }

    fn plays_once_it_is_read(
        player: &mut Player,
        heard: &mpsc::Receiver<()>,
    ) -> Result<(), Phrase> {
        while player.opening.is_some() {
            heard.recv().unwrap();
            player.goes_on()?;
        }
        Ok(())
    }

    /// A film read through a connection that has brought its first `whole` bytes. A read past them waits, and once the
    /// connection is cut it is refused.
    struct CutOff {
        whole: usize,
        waits: Waits,
    }

    /// The reads that wait, none once it is cut.
    type Waits = Arc<Mutex<Option<Vec<crate::MovieEnd>>>>;

    const FILM: &[u8] = include_bytes!("../../testdata/flat.mp4");

    #[test]
    fn only_an_upright_film_with_square_pixels_plays_directly() {
        const TURNED: &[u8] = include_bytes!("../../testdata/turned.mp4");
        let mut wide = FILM.to_vec();
        let aspect = wide.windows(4).position(|name| name == b"pasp").unwrap();
        wide[aspect + 4..aspect + 8].copy_from_slice(&2u32.to_be_bytes());
        for (bytes, composed) in [
            (FILM.to_vec(), false),
            (TURNED.to_vec(), true),
            (wide, true),
        ] {
            let (mut player, heard) = opened(Kept(bytes));
            player.play().unwrap();
            plays_once_it_is_read(&mut player, &heard).unwrap();
            let playing = player.playing.as_ref().unwrap();
            // SAFETY: the item the player holds and its documented video composition
            let composition: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*playing.item, videoComposition] };
            assert_eq!(composition.is_some(), composed);
        }
    }

    fn cut_off() -> Phrase {
        Phrase::as_is("the connection broke")
    }

    impl MovieBytes for CutOff {
        fn length(&self, answer: Box<dyn FnOnce(Result<u64, Phrase>) + Send>) {
            answer(Ok(FILM.len() as u64));
        }

        fn read(
            &self,
            offset: u64,
            len: u64,
            mut piece: crate::MoviePiece,
            end: crate::MovieEnd,
        ) -> Box<dyn Send> {
            let (from, to) = (offset as usize, (offset + len) as usize);
            let came = &FILM[..to.min(self.whole)];
            piece(came.get(from..).unwrap_or_default());
            if to <= self.whole {
                end(Ok(()));
            } else if let Some(waits) = self.waits.lock().unwrap().as_mut() {
                waits.push(end);
            } else {
                end(Err(cut_off()));
            }
            Box::new(())
        }
    }

    #[test]
    fn a_film_whose_bytes_do_not_come_holds_nobody_who_plays_it() {
        let (tell, played) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut player, _heard) = opened(CutOff {
                whole: 0,
                waits: Arc::new(Mutex::new(Some(Vec::new()))),
            });
            let played = player.play().and_then(|()| player.go_to(100));
            tell.send(played).unwrap();
        });
        let played = played.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(played, Ok(Ok(())));
    }

    #[test]
    #[ignore = "needs what opens a film on a Mac, which a confined run is kept from: run it there with --ignored"]
    fn a_film_that_loses_its_bytes_on_the_way_says_so_and_never_waits_for_good() {
        let waits = Arc::new(Mutex::new(Some(Vec::new())));
        let (mut player, heard) = opened(CutOff {
            whole: FILM.len() / 2,
            waits: waits.clone(),
        });
        player.play().unwrap();
        assert_eq!(plays_once_it_is_read(&mut player, &heard), Ok(()));
        let waited = waits.lock().unwrap().take();
        for end in waited.unwrap() {
            end(Err(cut_off()));
        }
        let said = (0..200).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            player.failure()
        });
        assert_eq!(said, Some(unread(&cut_off())));
    }

    type Job = Box<dyn FnOnce() + Send>;

    struct ReadOnAThreadThatStays(mpsc::Sender<Job>);

    impl MovieBytes for ReadOnAThreadThatStays {
        fn length(&self, answer: Box<dyn FnOnce(Result<u64, Phrase>) + Send>) {
            self.0.send(Box::new(move || answer(Ok(4096)))).unwrap();
        }

        fn read(
            &self,
            _: u64,
            len: u64,
            mut piece: crate::MoviePiece,
            end: crate::MovieEnd,
        ) -> Box<dyn Send> {
            let answer = move || {
                piece(&vec![7; len as usize]);
                end(Ok(()));
            };
            self.0.send(Box::new(answer)).unwrap();
            Box::new(())
        }
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and `Request` does not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[name = "DucktapeMovieRequestInATest"]
        #[ivars = mpsc::Sender<()>]
        struct Request;

        impl Request {
            #[unsafe(method(isCancelled))]
            fn is_cancelled(&self) -> Bool {
                Bool::NO
            }

            #[unsafe(method(contentInformationRequest))]
            fn information(&self) -> *mut AnyObject {
                std::ptr::null_mut()
            }

            #[unsafe(method(dataRequest))]
            fn lent_until_the_pool_drains(&self) -> *mut Self {
                Retained::autorelease_ptr(self.retain())
            }

            #[unsafe(method(requestedOffset))]
            fn offset(&self) -> i64 {
                0
            }

            #[unsafe(method(requestedLength))]
            fn length(&self) -> isize {
                4096
            }

            #[unsafe(method(requestsAllDataToEndOfResource))]
            fn to_the_end(&self) -> Bool {
                Bool::NO
            }

            #[unsafe(method(respondWithData:))]
            fn respond(&self, _: &AnyObject) {}

            #[unsafe(method(finishLoading))]
            fn finish(&self) {
                self.ivars().send(()).unwrap();
            }
        }
    );

    #[test]
    fn a_thread_that_read_for_a_video_and_lives_on_keeps_nothing_of_it() {
        let (thread, jobs) = mpsc::channel::<Job>();
        std::thread::spawn(move || jobs.into_iter().for_each(|job| job()));
        let loader = Loader::new(Loading {
            bytes: Arc::new(ReadOnAThreadThatStays(thread.clone())),
            kind: kind("holiday.mp4"),
            length: Arc::default(),
            reads: Arc::default(),
            refused: Arc::default(),
        });
        let (finish, finished) = mpsc::channel();
        let request = Request::alloc().set_ivars(finish);
        let request: Retained<Request> = unsafe { msg_send![super(request), init] };
        let kept = Weak::from_retained(&request);
        loader.load(Arc::new(Asked(request.into_super().into_super())));
        finished.recv().unwrap();
        let (tell, idle) = mpsc::channel();
        thread
            .send(Box::new(move || tell.send(()).unwrap()))
            .unwrap();
        idle.recv().unwrap();
        assert!(kept.load().is_none(), "the thread still holds the request");
    }

    #[test]
    fn a_vp9_video_is_undecodable_only_where_the_system_has_no_decoder_for_it() {
        assert!(ask_for_decoder().is_some(), "this macOS has the function");
        ask_for_vp9_once();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/movie/golden/vp9.mp4");
        let asset: Retained<AnyObject> = unsafe {
            let url: Retained<AnyObject> =
                msg_send![class!(NSURL), fileURLWithPath: &*NSString::from_str(path)];
            msg_send![class!(AVURLAsset), URLAssetWithURL: &*url, options: None::<&AnyObject>]
        };
        let decoded_here = unsafe { VTIsHardwareDecodeSupported(VP9) } != 0;
        assert_eq!(undecodable(&asset), (!decoded_here).then_some(VP9));
    }

    #[test]
    fn a_video_in_a_format_with_no_decoder_says_the_format_in_both_languages() {
        let said = |format: &[u8; 4], t| undecoded(u32::from_be_bytes(*format)).said(t).to_string();
        let english = said(b"vp09", Tongue::ENGLISH);
        assert_eq!(english, "This device can't play VP9 videos.");
        let korean = said(b"av01", Tongue::brought("ko"));
        assert_eq!(
            korean,
            "이 기기에서는 AV1 형식의 동영상을 재생할 수 없습니다."
        );
        assert!(said(b"rle ", Tongue::ENGLISH).contains("play rle videos"));
    }
}
