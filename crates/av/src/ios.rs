//! iOS: the cameras an iPhone has, and the app's audio session, whose
//! routes are the microphones and speakers. A camera runs as on macOS
//! ([`crate::apple`]: the permission, the capture session), its pictures
//! turned upright for the portrait screen ([`upright`]).
//!
//! The audio session is a call's while a microphone holds it: play and
//! record, on the loudspeaker unless a headset is in, Bluetooth headsets
//! and AirPods taken; a chime or film plays without recording
//! ([`configured`]). cpal opens the one audio unit the session routes,
//! so the devices listed are the session's routes ([`audio_devices`]): a
//! microphone is one of its inputs, made the preferred one when picked; a
//! speaker is the loudspeaker (an override when picked), an iPhone's
//! earpiece (the loudspeaker default dropped when picked) or what the
//! current route plays on. A Bluetooth headset is microphone and speaker
//! at once: picking it for either moves both. The session is active while
//! a microphone is open or a chime or film plays ([`activate_for`]); the last one
//! to end deactivates it, so the person's music plays on.
//!
//! A call, an alarm or another app taking the microphone ends the piece
//! as Gone, with the reason, and so does the app going to the background.
//! What the system stops a camera for (the background, another app that
//! takes it, heat) only pauses it, and it goes on by itself
//! ([`interrupted`]); one another app has at open is Busy. A camera goes on
//! while another app shares the screen, where iOS lets it
//! ([`beside_other_apps`]). A route
//! that moves under an open microphone is told to it: a picked
//! microphone no longer heard is Gone, the monitor stops on the
//! loudspeaker ([`crate::backend::moved`]).
use ducktape_locale::Phrase;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::sel;
use objc2_av_foundation::{
    AVCaptureAutoFocusRangeRestriction, AVCaptureDevice, AVCaptureDeviceDiscoverySession,
    AVCaptureDevicePosition, AVCaptureDeviceTypeBuiltInUltraWideCamera,
    AVCaptureDeviceTypeBuiltInWideAngleCamera, AVCaptureSession,
    AVCaptureSessionInterruptionReason, AVCaptureSessionInterruptionReasonKey,
    AVCaptureVideoDataOutput,
};
use objc2_avf_audio::{
    AVAudioSession, AVAudioSessionCategoryOptions, AVAudioSessionCategoryPlayAndRecord,
    AVAudioSessionCategoryPlayback, AVAudioSessionInterruptionNotification,
    AVAudioSessionInterruptionType, AVAudioSessionInterruptionTypeKey,
    AVAudioSessionMediaServicesWereLostNotification,
    AVAudioSessionMediaServicesWereResetNotification, AVAudioSessionModeDefault,
    AVAudioSessionModeVideoChat, AVAudioSessionModeVoiceChat, AVAudioSessionPort,
    AVAudioSessionPortAirPlay, AVAudioSessionPortBluetoothHFP, AVAudioSessionPortBluetoothLE,
    AVAudioSessionPortBuiltInReceiver, AVAudioSessionPortBuiltInSpeaker,
    AVAudioSessionPortCarAudio, AVAudioSessionPortDescription, AVAudioSessionPortHDMI,
    AVAudioSessionPortHeadphones, AVAudioSessionPortHeadsetMic, AVAudioSessionPortOverride,
    AVAudioSessionRouteChangeNotification, AVAudioSessionRouteChangePreviousRouteKey,
    AVAudioSessionRouteChangeReason, AVAudioSessionRouteChangeReasonKey,
    AVAudioSessionRouteDescription, AVAudioSessionSetActiveOptions,
};
use objc2_foundation::{
    NSArray, NSError, NSNotification, NSNotificationCenter, NSNotificationName, NSNumber, NSString,
};

use crate::backend::{
    AudioDevice, AudioKind, CameraDevice, Device, Facing, Holds, MicFeed, Status,
};
use crate::feed::{in_english, theirs};

pub(crate) use crate::apple::{camera_allowed, microphone_allowed, open};

pub(crate) fn settings_page(_: crate::Kind) -> Option<&'static str> {
    Some("app-settings:")
}

pub(crate) fn allow(kind: crate::Kind) -> Phrase {
    match kind {
        crate::Kind::Camera => crate::sentences::open_settings_turn_camera_on,
        crate::Kind::Microphone => crate::sentences::open_settings_turn_microphone_on,
        crate::Kind::Screen => crate::sentences::allow_screen_recording_for_ducktape,
    }
}

pub(crate) fn cameras() -> Result<Vec<CameraDevice>, String> {
    autoreleasepool(|_| {
        let video = crate::apple::video().map_err(in_english)?;
        // SAFETY: device type constants there since iOS 10 and 13; the
        // app's floor is 15
        let kinds = unsafe {
            NSArray::from_slice(&[
                AVCaptureDeviceTypeBuiltInWideAngleCamera,
                AVCaptureDeviceTypeBuiltInUltraWideCamera,
            ])
        };
        // SAFETY: a discovery session over constant types, any position
        let found = unsafe {
            AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(
                &kinds,
                Some(video),
                AVCaptureDevicePosition::Unspecified,
            )
        };
        // SAFETY: as above
        let mut listed: Vec<CameraDevice> = unsafe { found.devices() }
            .iter()
            .map(|device| {
                // SAFETY: plain properties of a listed device
                let (id, name) = unsafe { (device.uniqueID(), device.localizedName()) };
                let id = id.to_string();
                CameraDevice {
                    device: Device {
                        default: false,
                        name: Phrase::as_is(name.to_string()),
                        id: id.clone(),
                    },
                    facing: facing(&device),
                    handle: id,
                }
            })
            .collect();
        listed.sort_by_key(|camera| camera.facing != Facing::Front);
        if let Some(first) = listed.first_mut() {
            first.device.default = true;
        }
        Ok(listed)
    })
}

fn facing(device: &AVCaptureDevice) -> Facing {
    // SAFETY: a plain property of a listed device
    match unsafe { device.position() } {
        AVCaptureDevicePosition::Front => Facing::Front,
        AVCaptureDevicePosition::Back => Facing::Back,
        _ => Facing::External,
    }
}

/// How much nearer a code is drawn. An invite's stands about 5 cm wide on a laptop, 61 modules a side, and an iPhone's
/// back camera focuses from 15 to 25 cm on: there a 1280x720 picture gives a module under three pixels, and at twice
/// the zoom, which the sensor still resolves, over five.
const NEARER: f64 = 2.;

pub(crate) fn draw_near(device: &AVCaptureDevice, near: bool) {
    autoreleasepool(|_| {
        // SAFETY: the device's documented setters, inside its configuration lock and after the check
        // each one's documentation names
        unsafe {
            if device.lockForConfiguration().is_err() {
                return;
            }
            let (zoom, focus) = match near {
                true => (
                    NEARER.min(device.maxAvailableVideoZoomFactor()),
                    AVCaptureAutoFocusRangeRestriction::Near,
                ),
                false => (1., AVCaptureAutoFocusRangeRestriction::None),
            };
            device.setVideoZoomFactor(zoom);
            if device.isAutoFocusRangeRestrictionSupported() {
                device.setAutoFocusRangeRestriction(focus);
            }
            device.unlockForConfiguration();
        }
    });
}

pub(crate) fn upright(output: &AVCaptureVideoDataOutput) {
    let Ok(video) = crate::apple::video() else {
        return;
    };
    // SAFETY: the connection's documented setters, each after the check
    // its documentation names (a setter it refuses throws)
    unsafe {
        let Some(connection) = output.connectionWithMediaType(video) else {
            return;
        };
        #[expect(
            deprecated,
            reason = "videoRotationAngle is iOS 17's; the app runs from iOS 15"
        )]
        if connection.isVideoOrientationSupported() {
            use objc2_av_foundation::AVCaptureVideoOrientation;
            connection.setVideoOrientation(AVCaptureVideoOrientation::Portrait);
        }
        if connection.isVideoMirroringSupported() {
            connection.setAutomaticallyAdjustsVideoMirroring(false);
            connection.setVideoMirrored(false);
        }
    }
}

/// Has iOS leave the camera on while another app shares the screen, as it does since iOS 18 for an app that takes
/// calls (`voip` in `phone/ios/Info.plist`). A session set so is never stopped as
/// `VideoDeviceNotAvailableWithMultipleForegroundApps`, which iPhones also give with one app in front.
pub(crate) fn beside_other_apps(session: &AVCaptureSession) {
    // SAFETY: the session's documented properties, read where the system has them (iOS 16) and set where it says
    // they may be, before the session runs
    unsafe {
        let named = session.respondsToSelector(sel!(isMultitaskingCameraAccessSupported));
        let supported = named && session.isMultitaskingCameraAccessSupported();
        if supported {
            session.setMultitaskingCameraAccessEnabled(true);
        }
    }
}

pub(crate) fn interrupted(notification: &NSNotification) -> Phrase {
    // SAFETY: an AVFoundation constant, there since iOS 9
    let key = unsafe { AVCaptureSessionInterruptionReasonKey };
    let reason = number(notification, key).map(AVCaptureSessionInterruptionReason);
    match reason {
        Some(
            AVCaptureSessionInterruptionReason::AudioDeviceInUseByAnotherClient
            | AVCaptureSessionInterruptionReason::VideoDeviceInUseByAnotherClient,
        ) => crate::sentences::another_app_or_call_is,
        Some(AVCaptureSessionInterruptionReason::VideoDeviceNotAvailableInBackground) => {
            crate::sentences::camera_stopped_while_app_was
        }
        Some(
            AVCaptureSessionInterruptionReason::VideoDeviceNotAvailableWithMultipleForegroundApps,
        ) => crate::sentences::phone_stops_camera_while_another,
        Some(AVCaptureSessionInterruptionReason::VideoDeviceNotAvailableDueToSystemPressure) => {
            crate::sentences::phone_stopped_camera_to_cool
        }
        _ => crate::sentences::phone_stopped_camera,
    }
}

fn number(notification: &NSNotification, key: &NSString) -> Option<isize> {
    let info = notification.userInfo()?;
    let value = info.objectForKey(key)?;
    Some(value.downcast::<NSNumber>().ok()?.integerValue())
}

struct Held {
    all: usize,
    microphones: usize,
}

static ACTIVE: Mutex<Held> = Mutex::new(Held {
    all: 0,
    microphones: 0,
});

fn records(holds: &Held, microphone: bool) -> bool {
    microphone || holds.microphones > 0
}

fn session() -> Result<Retained<AVAudioSession>, Phrase> {
    let holds = ACTIVE.lock().expect("audio session");
    configured(holds.all == 0 || records(&holds, false))
}

fn configured(record: bool) -> Result<Retained<AVAudioSession>, Phrase> {
    // SAFETY: AVFAudio constants, there since iOS 3, 6 and 5
    let (category, mode) = unsafe {
        let category = match record {
            true => AVAudioSessionCategoryPlayAndRecord,
            false => AVAudioSessionCategoryPlayback,
        };
        let on_a_call = record && CALL.load(std::sync::atomic::Ordering::Relaxed);
        let mode = match (on_a_call, earpiece_picked()) {
            (true, false) => AVAudioSessionModeVideoChat,
            (true, true) => AVAudioSessionModeVoiceChat,
            (false, _) => AVAudioSessionModeDefault,
        };
        (
            category.ok_or(phrase!(ios_names_no_such_audio))?,
            mode.ok_or(phrase!(ios_names_no_such_audio_mode))?,
        )
    };
    let loudspeaker_by_default = match earpiece_picked() {
        true => AVAudioSessionCategoryOptions::empty(),
        false => AVAudioSessionCategoryOptions::DefaultToSpeaker,
    };
    let options = match record {
        true => {
            loudspeaker_by_default
                | AVAudioSessionCategoryOptions::AllowBluetoothHFP
                | AVAudioSessionCategoryOptions::AllowBluetoothA2DP
        }
        false => AVAudioSessionCategoryOptions::empty(),
    };
    // SAFETY: the app's one session, its documented calls (any thread)
    unsafe {
        let session = AVAudioSession::sharedInstance();
        let held = session.categoryOptions();
        let loudspeaker = AVAudioSessionCategoryOptions::DefaultToSpeaker;
        let set = *session.category() == *category
            && *session.mode() == *mode
            && held.contains(options)
            && held.contains(loudspeaker) == options.contains(loudspeaker);
        if !set {
            session
                .setCategory_mode_options_error(category, mode, options)
                .map_err(|error| theirs(&*error))?;
        }
        Ok(session)
    }
}

#[cfg(feature = "call")]
pub(crate) fn call(on: bool) {
    CALL.store(on, std::sync::atomic::Ordering::Relaxed);
    EARPIECE_PICKED.store(false, std::sync::atomic::Ordering::Relaxed);
    let the_earpiece_preferred_an_input =
        EARPIECE_PREFERRED.swap(false, std::sync::atomic::Ordering::Relaxed);
    if the_earpiece_preferred_an_input {
        // SAFETY: the session's documented setter; nil gives the input back
        // to the system's choice
        let cleared = unsafe { AVAudioSession::sharedInstance().setPreferredInput_error(None) };
        if let Err(error) = cleared {
            tracing::warn!(target: "ducktape::av", error = %said(&error), "the earpiece's microphone stayed preferred");
        }
    }
}

static CALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const SPEAKER: &str = "speaker";

const EARPIECE: &str = "earpiece";

static EARPIECE_PICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static EARPIECE_PREFERRED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn earpiece_picked() -> bool {
    EARPIECE_PICKED.load(std::sync::atomic::Ordering::Relaxed)
}

fn has_an_earpiece() -> bool {
    static PHONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PHONE.get_or_init(|| {
        let model = std::env::var("SIMULATOR_MODEL_IDENTIFIER")
            .ok()
            .or_else(machine);
        model.is_some_and(|model| model.starts_with("iPhone"))
    })
}

fn machine() -> Option<String> {
    let name = c"hw.machine";
    let mut size: libc::size_t = 0;
    let none = std::ptr::null_mut();
    // SAFETY: sysctlbyname's documented size query, with no buffer
    let sized = unsafe { libc::sysctlbyname(name.as_ptr(), none, &mut size, none, 0) };
    if sized != 0 {
        return None;
    }
    let mut bytes = vec![0u8; size];
    // SAFETY: a buffer of the size the query answered
    let read =
        unsafe { libc::sysctlbyname(name.as_ptr(), bytes.as_mut_ptr().cast(), &mut size, none, 0) };
    if read != 0 {
        return None;
    }
    bytes.truncate(size);
    let model = std::ffi::CStr::from_bytes_until_nul(&bytes).ok()?;
    Some(model.to_string_lossy().into_owned())
}

fn playing_on(session: &AVAudioSession) -> String {
    // SAFETY: the session's documented read, and plain properties of the
    // ports it lists
    let named: Vec<String> = unsafe {
        session
            .currentRoute()
            .outputs()
            .iter()
            .map(|port| format!("{} ({})", port.portName(), port.portType()))
            .collect()
    };
    named.join(", ")
}

fn tell_where_the_audio_plays(session: &AVAudioSession) {
    tracing::info!(target: "ducktape::av", output = %playing_on(session), "the audio plays on");
}

struct Route {
    audio: AudioDevice,
    prefers: Option<Retained<AVAudioSessionPortDescription>>,
}

fn routes(session: &AVAudioSession, input: bool) -> Vec<Route> {
    let mut listed = match input {
        true => inputs(session),
        false => outputs(session),
    };
    listed.retain(|route| crate::backend::nameable(&route.audio.device));
    listed
}

fn row(port: &AVAudioSessionPortDescription, input: bool, default: bool) -> AudioDevice {
    // SAFETY: plain properties of a port the session listed
    let (id, name, kind) = unsafe { (port.UID(), port.portName(), port.portType()) };
    AudioDevice {
        device: Device {
            id: id.to_string(),
            name: Phrase::as_is(name.to_string()),
            default,
        },
        kind: kind_of(&kind, input),
    }
}

fn uid(port: &AVAudioSessionPortDescription) -> String {
    // SAFETY: a plain property of a port the session listed
    unsafe { port.UID() }.to_string()
}

fn available(session: &AVAudioSession) -> Vec<Retained<AVAudioSessionPortDescription>> {
    // SAFETY: the session's documented read
    let ports = unsafe { session.availableInputs() };
    ports.map(|ports| ports.to_vec()).unwrap_or_default()
}

fn inputs(session: &AVAudioSession) -> Vec<Route> {
    // SAFETY: the session's documented reads
    let heard: Vec<String> = unsafe { session.currentRoute().inputs() }
        .iter()
        .map(|port| uid(&port))
        .collect();
    available(session)
        .into_iter()
        .map(|port| Route {
            audio: row(&port, true, heard.contains(&uid(&port))),
            prefers: Some(port),
        })
        .collect()
}

fn outputs(session: &AVAudioSession) -> Vec<Route> {
    // SAFETY: AVFAudio constants
    let (loudspeaker, headset, receiver) = unsafe {
        (
            AVAudioSessionPortBuiltInSpeaker,
            AVAudioSessionPortBluetoothHFP,
            AVAudioSessionPortBuiltInReceiver,
        )
    };
    // SAFETY: a plain property of a port the session listed
    let speaker =
        |port: &AVAudioSessionPortDescription| is(&*unsafe { port.portType() }, &[loudspeaker]);
    // SAFETY: as above
    let earpiece =
        |port: &AVAudioSessionPortDescription| is(&*unsafe { port.portType() }, &[receiver]);
    // SAFETY: the session's documented reads
    let playing = unsafe { session.currentRoute().outputs() }.to_vec();
    let mut listed = vec![Route {
        audio: AudioDevice {
            device: Device {
                id: SPEAKER.into(),
                name: phrase!(speaker),
                default: playing.iter().any(|port| speaker(port)),
            },
            kind: AudioKind::Speaker,
        },
        prefers: None,
    }];
    for port in playing
        .iter()
        .filter(|port| !speaker(port) && !earpiece(port))
    {
        listed.push(Route {
            audio: row(port, false, true),
            prefers: None,
        });
    }
    if has_an_earpiece() {
        // SAFETY: an AVFAudio constant, and a plain property of each port
        // the session listed
        let built_in_microphone = unsafe {
            let built_in = objc2_avf_audio::AVAudioSessionPortBuiltInMic;
            available(session)
                .into_iter()
                .find(|port| is(&port.portType(), &[built_in]))
        };
        listed.push(Route {
            audio: AudioDevice {
                device: Device {
                    id: EARPIECE.into(),
                    name: phrase!(earpiece),
                    default: playing.iter().any(|port| earpiece(port)),
                },
                kind: AudioKind::Earpiece,
            },
            prefers: built_in_microphone,
        });
    }
    let replaced = REPLACED.lock().expect("replaced output").clone();
    if let Some(audio) = replaced
        && listed[0].audio.device.default
        && !listed
            .iter()
            .any(|route| route.audio.device == audio.device)
    {
        listed.push(Route {
            audio,
            prefers: None,
        });
    }
    for port in available(session) {
        let id = uid(&port);
        // SAFETY: a plain property of a port the session listed
        let kind = unsafe { port.portType() };
        if is(&kind, &[headset]) && !listed.iter().any(|route| route.audio.device.id == id) {
            listed.push(Route {
                audio: row(&port, false, false),
                prefers: Some(port),
            });
        }
    }
    listed
}

fn is(port: &AVAudioSessionPort, types: &[Option<&'static AVAudioSessionPort>]) -> bool {
    types.iter().flatten().any(|kind| **kind == *port)
}

fn kind_of(port: &AVAudioSessionPort, input: bool) -> AudioKind {
    // SAFETY: AVFAudio constants
    let worn = unsafe {
        [
            AVAudioSessionPortHeadsetMic,
            AVAudioSessionPortHeadphones,
            AVAudioSessionPortBluetoothHFP,
            AVAudioSessionPortBluetoothLE,
        ]
    };
    // SAFETY: as above
    let speakers = unsafe {
        [
            AVAudioSessionPortBuiltInSpeaker,
            AVAudioSessionPortHDMI,
            AVAudioSessionPortAirPlay,
            AVAudioSessionPortCarAudio,
        ]
    };
    if is(port, &worn) {
        AudioKind::Headphones
    } else if input {
        AudioKind::Other
    } else if is(port, &speakers) {
        AudioKind::Speaker
    // SAFETY: as above
    } else if is(port, &[unsafe { AVAudioSessionPortBuiltInReceiver }]) {
        AudioKind::Earpiece
    } else {
        AudioKind::Other
    }
}

pub(crate) fn audio_devices() -> Result<(Vec<AudioDevice>, Vec<AudioDevice>), String> {
    autoreleasepool(|_| {
        let session = session().map_err(in_english)?;
        let audio = |input| {
            routes(&session, input)
                .into_iter()
                .map(|route| route.audio)
                .collect()
        };
        Ok((audio(true), audio(false)))
    })
}

pub(crate) fn route(id: Option<&str>, input: bool) -> Option<()> {
    if let Some(picked) = id.filter(|_| !input) {
        let earpiece = picked == EARPIECE;
        EARPIECE_PICKED.store(earpiece, std::sync::atomic::Ordering::Relaxed);
        EARPIECE_PREFERRED.fetch_or(earpiece, std::sync::atomic::Ordering::Relaxed);
    }
    let Some(id) = id else {
        if !input {
            autoreleasepool(|_| {
                if let Ok(session) = session() {
                    tell_where_the_audio_plays(&session);
                }
            });
        }
        return Some(());
    };
    autoreleasepool(|_| {
        let session = session().ok()?;
        let picked = routes(&session, input)
            .into_iter()
            .find(|route| route.audio.device.id == id)?;
        // SAFETY: the session's documented setters, in its category
        let routed = unsafe {
            if input {
                session.setPreferredInput_error(picked.prefers.as_deref())
            } else if id == SPEAKER {
                remember(&session);
                session.overrideOutputAudioPort_error(AVAudioSessionPortOverride::Speaker)
            } else {
                *REPLACED.lock().expect("replaced output") = None;
                session
                    .overrideOutputAudioPort_error(AVAudioSessionPortOverride::None)
                    .and_then(|()| match &picked.prefers {
                        Some(port) => session.setPreferredInput_error(Some(port)),
                        None => Ok(()),
                    })
            }
        };
        if let Err(error) = routed {
            tracing::warn!(target: "ducktape::av", error = %said(&error), "the audio route stayed");
        }
        if !input {
            tell_where_the_audio_plays(&session);
        }
        Some(())
    })
}

static REPLACED: Mutex<Option<AudioDevice>> = Mutex::new(None);

fn remember(session: &AVAudioSession) {
    // SAFETY: AVFAudio constants
    let (loudspeaker, kept) = unsafe {
        (
            [AVAudioSessionPortBuiltInSpeaker],
            [
                AVAudioSessionPortBluetoothHFP,
                AVAudioSessionPortBuiltInReceiver,
            ],
        )
    };
    // SAFETY: the session's documented read, and plain properties of the
    // ports it lists
    let playing: Vec<_> = unsafe { session.currentRoute().outputs() }
        .iter()
        .map(|port| (unsafe { port.portType() }, port))
        .collect();
    if playing.iter().any(|(kind, _)| is(kind, &loudspeaker)) {
        return;
    }
    *REPLACED.lock().expect("replaced output") = playing
        .iter()
        .find(|(kind, _)| !is(kind, &kept))
        .map(|(_, port)| row(port, false, false));
    forget_on_change();
}

fn forget_on_change() {
    static OBSERVED: std::sync::Once = std::sync::Once::new();
    OBSERVED.call_once(|| {
        let forget = RcBlock::new(|notification: NonNull<NSNotification>| {
            // SAFETY: the notification the center lends for this call
            if came_or_went(unsafe { notification.as_ref() }) {
                *REPLACED.lock().expect("replaced output") = None;
            }
        });
        // SAFETY: an AVFAudio constant; an observer block on the posting
        // thread, never removed
        if let Some(name) = unsafe { AVAudioSessionRouteChangeNotification } {
            let observer =
                unsafe {
                    NSNotificationCenter::defaultCenter()
                        .addObserverForName_object_queue_usingBlock(Some(name), None, None, &forget)
                };
            std::mem::forget(observer);
        }
    });
}

fn why_routed(notification: &NSNotification) -> Option<AVAudioSessionRouteChangeReason> {
    // SAFETY: an AVFAudio constant
    let key = unsafe { AVAudioSessionRouteChangeReasonKey }?;
    number(notification, key).map(|reason| AVAudioSessionRouteChangeReason(reason as usize))
}

fn came_or_went(notification: &NSNotification) -> bool {
    matches!(
        why_routed(notification),
        Some(
            AVAudioSessionRouteChangeReason::NewDeviceAvailable
                | AVAudioSessionRouteChangeReason::OldDeviceUnavailable
        )
    )
}

pub(crate) fn find(host: &cpal::Host, id: Option<&str>, input: bool) -> Option<cpal::Device> {
    use cpal::traits::HostTrait as _;
    route(id, input)?;
    match input {
        true => host.default_input_device(),
        false => host.default_output_device(),
    }
}

pub(crate) const ROUTED_IN_PLACE: bool = true;

pub(crate) fn input_name(input: &cpal::Device) -> Phrase {
    use cpal::traits::DeviceTrait as _;
    heard().map(|heard| heard.name).unwrap_or_else(|| {
        input
            .description()
            .map(|d| Phrase::as_is(d.name().to_owned()))
            .unwrap_or_default()
    })
}

pub(crate) fn heard() -> Option<Device> {
    autoreleasepool(|_| {
        // SAFETY: the session's documented reads
        let inputs = unsafe { AVAudioSession::sharedInstance().currentRoute().inputs() };
        inputs
            .firstObject()
            .map(|port| row(&port, true, true).device)
    })
}

fn fell(notification: &NSNotification) -> bool {
    // SAFETY: AVFAudio constants, and the session's and its routes'
    // documented reads
    unsafe {
        let loudspeaker = |route: &AVAudioSessionRouteDescription| {
            let outputs = route.outputs();
            outputs
                .iter()
                .any(|port| is(&port.portType(), &[AVAudioSessionPortBuiltInSpeaker]))
        };
        let before = AVAudioSessionRouteChangePreviousRouteKey.and_then(|key| {
            let info = notification.userInfo()?;
            info.objectForKey(key)?
                .downcast::<AVAudioSessionRouteDescription>()
                .ok()
        });
        let now = AVAudioSession::sharedInstance().currentRoute();
        loudspeaker(&now) && before.is_none_or(|before| !loudspeaker(&before))
    }
}

pub(crate) struct Active {
    microphone: bool,
    _observers: Observers,
}

#[derive(Default)]
struct Observers(Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>);

// SAFETY: an observer is only handed back to the notification center, which takes it on any thread
unsafe impl Send for Observers {}

impl Observers {
    fn hear(
        &mut self,
        name: Option<&'static NSNotificationName>,
        heard: impl Fn(&NSNotification) + Send + Sync + 'static,
    ) {
        let Some(name) = name else { return };
        let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
            // SAFETY: the notification the center lends for this call
            heard(unsafe { notification.as_ref() });
        });
        // SAFETY: an observer block on the posting thread, removed as this drops
        self.0.push(unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                None,
                &block,
            )
        });
    }
}

impl Drop for Observers {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for observer in &self.0 {
            // SAFETY: an observer these added
            unsafe { center.removeObserver(observer.as_ref()) };
        }
    }
}

/// The session's routes coming and going, and the audio given back, until dropped.
pub(crate) struct Watch(#[allow(dead_code)] Observers);

pub(crate) fn watch_devices() -> Watch {
    let mut observers = Observers::default();
    // SAFETY: AVFAudio constants
    let (routed, interrupted, reset) = unsafe {
        (
            AVAudioSessionRouteChangeNotification,
            AVAudioSessionInterruptionNotification,
            AVAudioSessionMediaServicesWereResetNotification,
        )
    };
    observers.hear(routed, |notification| {
        if came_or_went(notification) {
            crate::changes::devices_changed();
        }
    });
    observers.hear(interrupted, |notification| {
        if interruption(notification) == Some(AVAudioSessionInterruptionType::Ended) {
            crate::changes::devices_changed();
        }
    });
    observers.hear(reset, |_| crate::changes::devices_changed());
    Watch(observers)
}

pub(crate) struct Prepared;

impl Prepared {
    pub(crate) fn device(&self) -> Option<&str> {
        None
    }
}

pub(crate) fn prepare(_device: Option<&str>) -> Result<Prepared, Status> {
    Ok(Prepared)
}

pub(crate) fn activate(holding: Holds) -> Result<Active, Status> {
    let microphone = matches!(holding, Holds::Microphone(..));
    let mut active = activate_for(microphone)?;
    active._observers = match holding {
        Holds::Microphone(feed, named) => watch(feed, named),
        Holds::Speaker(ends) => ended(
            move |why| ends(Status::Gone(why)),
            SPEAKER_TAKEN,
            AUDIO_STOPPED,
        ),
    };
    Ok(active)
}

fn activate_for(microphone: bool) -> Result<Active, Status> {
    {
        let mut holds = ACTIVE.lock().expect("audio session");
        let session = configured(records(&holds, microphone)).map_err(Status::Failed)?;
        if holds.all == 0 {
            // SAFETY: the session's documented activation, off the main
            // thread (it can block)
            unsafe { session.setActive_error(true) }.map_err(|error| refused(&error))?;
        }
        holds.all += 1;
        holds.microphones += usize::from(microphone);
    }
    Ok(Active {
        microphone,
        _observers: Observers::default(),
    })
}

pub(crate) fn sound_for_film(
    stop: Arc<dyn Fn(Option<Phrase>) + Send + Sync>,
) -> Result<Active, Phrase> {
    let observers = {
        let interrupted = stop.clone();
        let mut observers = ended(move |why| interrupted(why), None, Some(AUDIO_STOPPED));
        // SAFETY: an AVFAudio constant
        let routed = unsafe { AVAudioSessionRouteChangeNotification };
        observers.hear(routed, move |notification| {
            if why_routed(notification)
                == Some(AVAudioSessionRouteChangeReason::OldDeviceUnavailable)
            {
                stop(None);
            }
        });
        observers
    };
    let mut active = activate_for(false).map_err(|status| match status {
        Status::Failed(why) => why,
        _ => phrase!(phones_sound_is_taken_by),
    })?;
    active._observers = observers;
    Ok(active)
}

impl Drop for Active {
    fn drop(&mut self) {
        let mut holds = ACTIVE.lock().expect("audio session");
        holds.all -= 1;
        holds.microphones -= usize::from(self.microphone);
        if holds.all == 0 {
            // SAFETY: the session's documented deactivation, every stream
            // of this hold's closed before it drops
            let ended = unsafe {
                AVAudioSession::sharedInstance().setActive_withOptions_error(
                    false,
                    AVAudioSessionSetActiveOptions::NotifyOthersOnDeactivation,
                )
            };
            if let Err(error) = ended {
                tracing::warn!(target: "ducktape::av", error = %said(&error), "the audio session stayed active");
            }
        }
    }
}

const SPEAKER_TAKEN: Phrase = crate::sentences::call_or_another_app_took;
const AUDIO_STOPPED: Phrase = crate::sentences::phones_audio_stopped;

fn ended<T: Clone + Send + Sync + 'static>(
    ends: impl Fn(T) + Send + Sync + 'static,
    taken: T,
    unavailable: T,
) -> Observers {
    let ends = Arc::new(ends);
    let mut observers = Observers::default();
    // SAFETY: AVFAudio constants
    let (interrupted, lost, reset) = unsafe {
        (
            AVAudioSessionInterruptionNotification,
            AVAudioSessionMediaServicesWereLostNotification,
            AVAudioSessionMediaServicesWereResetNotification,
        )
    };
    let took = ends.clone();
    observers.hear(interrupted, move |notification| {
        if interruption(notification) == Some(AVAudioSessionInterruptionType::Began) {
            took(taken.clone());
        }
    });
    for stopped in [lost, reset] {
        let ends = ends.clone();
        let unavailable = unavailable.clone();
        observers.hear(stopped, move |_| ends(unavailable.clone()));
    }
    observers
}

fn watch(feed: &Arc<MicFeed>, named: Option<&str>) -> Observers {
    let told = feed.clone();
    let mut observers = ended(
        move |why| told.end(Status::Gone(why)),
        crate::MICROPHONE_TAKEN,
        AUDIO_STOPPED,
    );
    let (feed, named) = (feed.clone(), named.map(str::to_owned));
    // SAFETY: an AVFAudio constant
    let routed = unsafe { AVAudioSessionRouteChangeNotification };
    observers.hear(routed, move |notification| {
        let moved = crate::backend::Moved {
            heard: heard(),
            to_loudspeaker: fell(notification),
        };
        crate::backend::moved(&feed, named.as_deref(), moved);
    });
    observers
}

fn interruption(notification: &NSNotification) -> Option<AVAudioSessionInterruptionType> {
    // SAFETY: an AVFAudio constant
    let kind = unsafe { AVAudioSessionInterruptionTypeKey }?;
    number(notification, kind).map(|kind| AVAudioSessionInterruptionType(kind as usize))
}

fn refused(error: &NSError) -> Status {
    const INSUFFICIENT_PRIORITY: u32 = u32::from_be_bytes(*b"!pri");
    const CANNOT_INTERRUPT_OTHERS: u32 = u32::from_be_bytes(*b"!int");
    match u32::try_from(error.code()) {
        Ok(INSUFFICIENT_PRIORITY | CANNOT_INTERRUPT_OTHERS) => Status::Busy,
        _ => Status::failed(error),
    }
}

fn said(error: &NSError) -> String {
    error.localizedDescription().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_avf_audio::{AVAudioSessionPortBluetoothA2DP, AVAudioSessionPortBuiltInMic};
    use objc2_foundation::NSDictionary;

    #[test]
    fn a_port_is_what_its_type_says() {
        let kind = |port: Option<&'static AVAudioSessionPort>, input| kind_of(port.unwrap(), input);
        // SAFETY: AVFAudio constants
        unsafe {
            assert_eq!(
                kind(AVAudioSessionPortBuiltInSpeaker, false),
                AudioKind::Speaker
            );
            assert_eq!(
                kind(AVAudioSessionPortBuiltInReceiver, false),
                AudioKind::Earpiece
            );
            assert_eq!(
                kind(AVAudioSessionPortHeadphones, false),
                AudioKind::Headphones
            );
            assert_eq!(
                kind(AVAudioSessionPortBluetoothHFP, false),
                AudioKind::Headphones
            );
            assert_eq!(kind(AVAudioSessionPortAirPlay, false), AudioKind::Speaker);
            assert_eq!(
                kind(AVAudioSessionPortBluetoothA2DP, false),
                AudioKind::Other
            );
            assert_eq!(kind(AVAudioSessionPortBuiltInMic, true), AudioKind::Other);
            assert_eq!(
                kind(AVAudioSessionPortHeadsetMic, true),
                AudioKind::Headphones
            );
            assert_eq!(
                kind(AVAudioSessionPortBluetoothHFP, true),
                AudioKind::Headphones
            );
            assert_eq!(kind(AVAudioSessionPortCarAudio, true), AudioKind::Other);
        }
    }

    #[test]
    fn a_call_that_has_the_audio_is_busy() {
        let domain = NSString::from_str("NSOSStatusErrorDomain");
        let error = |code: &[u8; 4]| NSError::new(u32::from_be_bytes(*code) as isize, &domain);
        assert_eq!(refused(&error(b"!pri")), Status::Busy);
        assert_eq!(refused(&error(b"!int")), Status::Busy);
        assert!(matches!(refused(&error(b"what")), Status::Failed(_)));
    }

    fn told(name: &NSNotificationName, key: &NSString, value: isize) -> Retained<NSNotification> {
        let value = NSNumber::new_isize(value);
        let info = NSDictionary::<NSString, NSNumber>::from_slices(&[key], &[&value]);
        // SAFETY: the same dictionary, its key and object types erased
        let info =
            unsafe { &*(&*info as *const NSDictionary<NSString, NSNumber>).cast::<NSDictionary>() };
        // SAFETY: a notification made here, read by the test alone
        unsafe { NSNotification::notificationWithName_object_userInfo(name, None, Some(info)) }
    }

    #[test]
    fn an_interruption_says_why() {
        // SAFETY: AVFoundation and AVFAudio constants
        let (audio, kind, camera, reason) = unsafe {
            (
                AVAudioSessionInterruptionNotification.unwrap(),
                AVAudioSessionInterruptionTypeKey.unwrap(),
                objc2_av_foundation::AVCaptureSessionWasInterruptedNotification,
                AVCaptureSessionInterruptionReasonKey,
            )
        };
        let began = AVAudioSessionInterruptionType::Began.0 as isize;
        let ended = AVAudioSessionInterruptionType::Ended.0 as isize;
        let read = |value| interruption(&told(audio, kind, value));
        assert_eq!(read(began), Some(AVAudioSessionInterruptionType::Began));
        assert_eq!(read(ended), Some(AVAudioSessionInterruptionType::Ended));
        let taken = AVCaptureSessionInterruptionReason::VideoDeviceInUseByAnotherClient.0;
        let away = AVCaptureSessionInterruptionReason::VideoDeviceNotAvailableInBackground.0;
        for (why, says) in [(taken, "Another app"), (away, "background")] {
            let said = interrupted(&told(camera, reason, why));
            assert!(said.english().contains(says), "{said:?}");
        }
    }

    static ONE_SESSION: Mutex<()> = Mutex::new(());

    #[test]
    fn only_a_microphone_makes_the_session_record() {
        let _one = ONE_SESSION.lock().unwrap();
        let holds = |all, microphones| Held { all, microphones };
        assert!(!records(&holds(0, 0), false));
        assert!(!records(&holds(1, 0), false));
        assert!(records(&holds(0, 0), true));
        assert!(records(&holds(2, 1), false));
        // SAFETY: AVFAudio constants and the session's documented reads
        unsafe {
            let chime = configured(false).unwrap();
            assert_eq!(*chime.category(), *AVAudioSessionCategoryPlayback.unwrap());
            let call = configured(true).unwrap();
            assert_eq!(
                *call.category(),
                *AVAudioSessionCategoryPlayAndRecord.unwrap()
            );
            assert_eq!(*call.mode(), *AVAudioSessionModeDefault.unwrap());
            assert!(
                call.categoryOptions()
                    .contains(AVAudioSessionCategoryOptions::DefaultToSpeaker)
            );
        }
    }

    #[cfg(feature = "call")]
    #[test]
    fn the_earpiece_drops_the_loudspeaker_default_until_the_call_ends() {
        let _one = ONE_SESSION.lock().unwrap();
        EARPIECE_PICKED.store(true, std::sync::atomic::Ordering::Relaxed);
        let earpiece = configured(true).unwrap();
        // SAFETY: the session's documented read
        let earpiece = unsafe { earpiece.categoryOptions() };
        assert!(!earpiece.contains(AVAudioSessionCategoryOptions::DefaultToSpeaker));
        assert!(route(None, false).is_some());
        assert!(
            earpiece_picked(),
            "a sound naming no speaker leaves the call's pick"
        );
        EARPIECE_PREFERRED.store(true, std::sync::atomic::Ordering::Relaxed);
        call(false);
        assert!(!earpiece_picked());
        assert!(!EARPIECE_PREFERRED.load(std::sync::atomic::Ordering::Relaxed));
        let speaker = configured(true).unwrap();
        // SAFETY: the session's documented read
        let speaker = unsafe { speaker.categoryOptions() };
        assert!(speaker.contains(AVAudioSessionCategoryOptions::DefaultToSpeaker));
        let listed = audio_devices().unwrap().1;
        let earpieces = listed
            .iter()
            .filter(|output| output.kind == AudioKind::Earpiece)
            .count();
        assert_eq!(earpieces, usize::from(has_an_earpiece()));
    }

    #[test]
    fn what_the_loudspeaker_replaced_stays_listed() {
        let _one = ONE_SESSION.lock().unwrap();
        let headphones = AudioDevice {
            device: Device {
                id: "test-headphones".into(),
                name: Phrase::as_is("Headphones"),
                default: false,
            },
            kind: AudioKind::Headphones,
        };
        let listed = || {
            let outputs = audio_devices().unwrap().1;
            outputs
                .iter()
                .any(|output| output.device == headphones.device)
        };
        assert!(audio_devices().unwrap().1[0].device.default);
        *REPLACED.lock().unwrap() = Some(headphones.clone());
        assert!(listed());
        assert!(route(Some("test-headphones"), false).is_some());
        assert!(!listed());
        forget_on_change();
        // SAFETY: AVFAudio constants
        let (name, key) = unsafe {
            (
                AVAudioSessionRouteChangeNotification.unwrap(),
                AVAudioSessionRouteChangeReasonKey.unwrap(),
            )
        };
        let changed = |reason: AVAudioSessionRouteChangeReason| {
            *REPLACED.lock().unwrap() = Some(headphones.clone());
            let told = told(name, key, reason.0 as isize);
            NSNotificationCenter::defaultCenter().postNotification(&told);
            listed()
        };
        assert!(!changed(
            AVAudioSessionRouteChangeReason::OldDeviceUnavailable
        ));
        assert!(!changed(
            AVAudioSessionRouteChangeReason::NewDeviceAvailable
        ));
        assert!(changed(AVAudioSessionRouteChangeReason::Override));
        *REPLACED.lock().unwrap() = None;
    }

    #[test]
    fn a_route_change_is_told_to_the_microphone() {
        let _one = ONE_SESSION.lock().unwrap();
        let feed = Arc::new(MicFeed::default());
        feed.set_status(Status::Live, Phrase::default());
        feed.ask_monitor(true);
        let observers = watch(&feed, Some("no-such-microphone"));
        // SAFETY: AVFAudio constants; an empty route, played on nothing
        let (name, key, before) = unsafe {
            (
                AVAudioSessionRouteChangeNotification.unwrap(),
                AVAudioSessionRouteChangePreviousRouteKey.unwrap(),
                AVAudioSessionRouteDescription::new(),
            )
        };
        let info = NSDictionary::<NSString, AVAudioSessionRouteDescription>::from_slices(
            &[key],
            &[&*before],
        );
        // SAFETY: the same dictionary, its key and object types erased
        let info = unsafe {
            &*(&*info as *const NSDictionary<NSString, AVAudioSessionRouteDescription>)
                .cast::<NSDictionary>()
        };
        // SAFETY: a notification made here, posted to this process alone
        let told =
            unsafe { NSNotification::notificationWithName_object_userInfo(name, None, Some(info)) };
        assert!(audio_devices().unwrap().1[0].device.default);
        NSNotificationCenter::defaultCenter().postNotification(&told);
        assert!(!feed.monitoring());
        assert!(matches!(feed.ended(), Some(Status::Gone(_))));
        drop(observers);
    }

    #[test]
    fn a_film_stops_on_an_interruption_or_a_lost_output_not_when_one_returns() {
        let _one = ONE_SESSION.lock().unwrap();
        let (stop, stopped) = std::sync::mpsc::channel();
        let playing = sound_for_film(Arc::new(move |why| {
            let _ = stop.send(why);
        }))
        .unwrap();
        // SAFETY: AVFAudio constants
        let (route, reason, call, kind) = unsafe {
            (
                AVAudioSessionRouteChangeNotification.unwrap(),
                AVAudioSessionRouteChangeReasonKey.unwrap(),
                AVAudioSessionInterruptionNotification.unwrap(),
                AVAudioSessionInterruptionTypeKey.unwrap(),
            )
        };
        let center = NSNotificationCenter::defaultCenter();
        let lost = told(
            route,
            reason,
            AVAudioSessionRouteChangeReason::OldDeviceUnavailable.0 as isize,
        );
        center.postNotification(&lost);
        assert_eq!(stopped.try_recv(), Ok(None));
        center.postNotification(&told(
            route,
            reason,
            AVAudioSessionRouteChangeReason::NewDeviceAvailable.0 as isize,
        ));
        assert!(stopped.try_recv().is_err());
        center.postNotification(&told(
            call,
            kind,
            AVAudioSessionInterruptionType::Began.0 as isize,
        ));
        assert_eq!(stopped.try_recv(), Ok(None));
        center.postNotification(&told(
            call,
            kind,
            AVAudioSessionInterruptionType::Ended.0 as isize,
        ));
        assert!(stopped.try_recv().is_err());
        // SAFETY: AVFAudio constants
        let services = unsafe {
            [
                AVAudioSessionMediaServicesWereLostNotification,
                AVAudioSessionMediaServicesWereResetNotification,
            ]
        };
        for name in services {
            center.postNotification(&told(name.unwrap(), kind, 0));
            assert_eq!(stopped.try_recv(), Ok(Some(AUDIO_STOPPED)));
        }
        drop(playing);
        center.postNotification(&lost);
        assert!(stopped.try_recv().is_err());
    }

    #[test]
    fn a_speaker_an_interruption_takes_is_told_gone_and_its_end_is_a_change() {
        let _one = ONE_SESSION.lock().unwrap();
        let (tell, told_gone) = std::sync::mpsc::channel();
        let _speaker = ended(move |why| _ = tell.send(why), SPEAKER_TAKEN, AUDIO_STOPPED);
        let (changed, changes) = std::sync::mpsc::channel();
        let _listening = crate::changes::listen(move || _ = changed.send(()));
        // SAFETY: AVFAudio constants
        let (name, kind) = unsafe {
            (
                AVAudioSessionInterruptionNotification.unwrap(),
                AVAudioSessionInterruptionTypeKey.unwrap(),
            )
        };
        let post = |of: AVAudioSessionInterruptionType| {
            NSNotificationCenter::defaultCenter().postNotification(&told(
                name,
                kind,
                of.0 as isize,
            ));
        };
        post(AVAudioSessionInterruptionType::Began);
        assert_eq!(told_gone.try_recv(), Ok(SPEAKER_TAKEN));
        assert!(changes.try_recv().is_err());
        post(AVAudioSessionInterruptionType::Ended);
        assert!(told_gone.try_recv().is_err());
        assert!(changes.try_recv().is_ok());
    }

    #[test]
    fn a_default_piece_leaves_the_route_as_it_is() {
        let _one = ONE_SESSION.lock().unwrap();
        let (inputs, _) = audio_devices().unwrap();
        let picked = &inputs[0].device.id;
        assert!(route(Some(picked), true).is_some());
        assert!(route(None, true).is_some());
        assert!(route(None, false).is_some());
        // SAFETY: the app's one session, its documented read and setter
        unsafe {
            let session = AVAudioSession::sharedInstance();
            let preferred = session.preferredInput().map(|port| uid(&port));
            assert_eq!(preferred.as_ref(), Some(picked));
            session.setPreferredInput_error(None).unwrap();
        }
    }

    #[test]
    fn the_session_lists_and_routes_only_its_own() {
        let _one = ONE_SESSION.lock().unwrap();
        let (inputs, outputs) = audio_devices().unwrap();
        eprintln!("inputs: {inputs:?}\noutputs: {outputs:?}");
        assert_eq!(
            (outputs[0].device.id.as_str(), outputs[0].kind),
            (SPEAKER, AudioKind::Speaker)
        );
        assert!(
            outputs
                .iter()
                .filter(|output| output.device.default)
                .count()
                <= 1
        );
        assert!(route(Some(SPEAKER), false).is_some());
        assert!(route(None, false).is_some());
        for id in ["no-such", "speaker ", "Speaker", ""] {
            assert!(route(Some(id), false).is_none(), "{id:?}");
            assert!(route(Some(id), true).is_none(), "{id:?}");
        }
        let cameras = cameras().unwrap();
        eprintln!("cameras: {cameras:?}");
        let fronts = cameras
            .iter()
            .take_while(|c| c.facing == Facing::Front)
            .count();
        assert!(cameras[fronts..].iter().all(|c| c.facing != Facing::Front));
        assert!(cameras.iter().skip(1).all(|camera| !camera.device.default));
    }
}
