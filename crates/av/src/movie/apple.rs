//! A video file through AVFoundation's player: it decodes the file, plays its sound and keeps its
//! time; its pictures come out of a video output as BGRA, turned upright by a composition of the
//! file's own tracks.
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{class, msg_send};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBuffer, kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{
    NSDictionary, NSError, NSNotification, NSNotificationCenter, NSNumber, NSString,
};

use crate::backend::Picture;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

const ENDED: &str = "AVPlayerItemDidPlayToEndTimeNotification";
const FAILED: &str = "AVPlayerItemFailedToPlayToEndTimeNotification";
const ITEM_FAILED: isize = 2;

pub(super) struct Player {
    player: Retained<AnyObject>,
    item: Retained<AnyObject>,
    output: Retained<AnyObject>,
    ended: Arc<AtomicBool>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    #[cfg(target_os = "ios")]
    _sound: crate::ios::Active,
}

// SAFETY: the player, its item and its output are made on one thread and then used only from the
// thread that holds the `Player`; AVFoundation allows each of them on any one thread at a time
unsafe impl Send for Player {}

impl Player {
    pub(super) fn open(path: &Path, heard: Box<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        #[cfg(target_os = "ios")]
        let _sound = crate::ios::activate(None).map_err(|status| match status {
            crate::Status::Failed(why) => why,
            _ => "The phone's sound is taken by something else.".to_owned(),
        })?;
        let unopened = || "The system can't open this video.".to_owned();
        let path = path.to_str().ok_or_else(unopened)?;
        let path = NSString::from_str(path);
        // SAFETY: AVFoundation's documented constructors and setters, each on an object made here
        let (player, item, output) = unsafe {
            let url: Option<Retained<AnyObject>> =
                msg_send![class!(NSURL), fileURLWithPath: &*path];
            let url = url.ok_or_else(unopened)?;
            let asset: Option<Retained<AnyObject>> = msg_send![
                class!(AVURLAsset),
                URLAssetWithURL: &*url,
                options: None::<&AnyObject>
            ];
            let asset = asset.ok_or_else(unopened)?;
            let item: Option<Retained<AnyObject>> =
                msg_send![class!(AVPlayerItem), playerItemWithAsset: &*asset];
            let item = item.ok_or_else(unopened)?;
            let upright: Option<Retained<AnyObject>> = msg_send![
                class!(AVMutableVideoComposition),
                videoCompositionWithPropertiesOfAsset: &*asset
            ];
            if let Some(upright) = upright {
                let _: () = msg_send![&*item, setVideoComposition: &*upright];
            }
            let allocated: Allocated<AnyObject> = msg_send![class!(AVPlayerItemVideoOutput), alloc];
            let output: Option<Retained<AnyObject>> =
                msg_send![allocated, initWithPixelBufferAttributes: &*bgra()];
            let output = output.ok_or_else(unopened)?;
            let _: () = msg_send![&*item, addOutput: &*output];
            let player: Option<Retained<AnyObject>> =
                msg_send![class!(AVPlayer), playerWithPlayerItem: &*item];
            (player.ok_or_else(unopened)?, item, output)
        };
        let ended = Arc::new(AtomicBool::new(false));
        let heard: Arc<dyn Fn() + Send + Sync> = Arc::from(heard);
        let center = NSNotificationCenter::defaultCenter();
        let observers = [(ENDED, true), (FAILED, false)]
            .into_iter()
            .map(|(name, ends)| {
                let (ended, heard) = (ended.clone(), heard.clone());
                let told = RcBlock::new(move |_: NonNull<NSNotification>| {
                    if ends {
                        ended.store(true, Ordering::Relaxed);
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
        Ok(Self {
            player,
            item,
            output,
            ended,
            observers,
            #[cfg(target_os = "ios")]
            _sound,
        })
    }

    pub(super) fn play(&self) {
        // SAFETY: AVPlayer's documented `play`
        unsafe { msg_send![&*self.player, play] }
    }

    pub(super) fn pause(&self) {
        // SAFETY: AVPlayer's documented `pause`
        unsafe { msg_send![&*self.player, pause] }
    }

    pub(super) fn picture(&self) -> Option<Picture> {
        // SAFETY: the item's clock and its output's documented copy of the picture for that time,
        // a buffer the caller owns and releases below
        unsafe {
            let now: CMTime = msg_send![&*self.item, currentTime];
            let fresh: Bool = msg_send![&*self.output, hasNewPixelBufferForItemTime: now];
            if !fresh.as_bool() {
                return None;
            }
            let copied: *mut CVPixelBuffer = msg_send![
                &*self.output,
                copyPixelBufferForItemTime: now,
                itemTimeForDisplay: std::ptr::null_mut::<CMTime>()
            ];
            let copied = NonNull::new(copied)?;
            let picture = crate::apple::picture(copied.as_ref(), false);
            CFRelease(copied.as_ptr().cast());
            picture
        }
    }

    pub(super) fn failure(&self) -> Option<String> {
        // SAFETY: AVPlayerItem's documented `status` and `error`
        unsafe {
            let status: isize = msg_send![&*self.item, status];
            if status != ITEM_FAILED {
                return None;
            }
            let error: Option<Retained<NSError>> = msg_send![&*self.item, error];
            Some(match error {
                Some(error) => error.localizedDescription().to_string(),
                None => "The system can't play this video.".to_owned(),
            })
        }
    }

    pub(super) fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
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

fn bgra() -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: a CFString is an NSString (toll-free bridged)
    let key: &NSString =
        unsafe { &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString) };
    let bgra = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
    let bgra: &AnyObject = &bgra;
    NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[bgra])
}
