//! Android: the camera through the NDK's Camera2, the permission through
//! the app's Activity, and the microphones and speakers as cpal's AAudio
//! host lists them, named and marked by what Android says of them
//! (`android_rules`, built for every OS's tests so they run on Linux).
//!
//! The JNI calls go through the app's Context and its Java VM, which the
//! phone's glue hands `ndk-context` once (cpal's AAudio host reads the
//! same). Only an Activity can ask the person for a permission, so the
//! glue also hands in how it asks ([`asks_through`]): the ask blocks the
//! device's thread until the person answers, never the window's.
//!
//! One opened camera is a Camera2 device and a capture session repeating
//! a preview request into an image reader of ours (YUV 4:2:0). The
//! reader's listener only says a frame came; the stream loop
//! ([`crate::backend::stream`]) takes the newest one on its own thread and
//! turns it into a picture, upright for the display, while one is wanted.
//! The device's disconnect (another app or the system took the camera:
//! Android closes a backgrounded app's camera) and its errors come the
//! same way. Dropping a [`Camera`] closes the session and the device (the
//! light off), then frees the rest.
//!
//! Each microphone and speaker stream opens on the device picked (AAudio's
//! own routing) and ends with it. The app says when Android's callbacks
//! told it that a device came or went ([`crate::devices_changed`]), that
//! its recordings changed ([`recordings_changed`]: one Android silenced
//! ends its microphone) or that the display turned ([`display_turned`]).
use ducktape_locale::{Both, Phrase, phrase};
use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, HostTrait as _};
use jni::objects::{JObject, JString, JValue};
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use ndk_sys as ffi;

use crate::android_rules::{
    Plane, facing_of, names, plays_loud, recognizable, size, upright, yuv420_to_bgra,
};
use crate::backend::{
    AudioDevice, CameraDevice, Device, Facing, Got, Holds, MicFeed, Picture, Source, Status,
};
use crate::feed::in_english;

#[link(name = "camera2ndk")]
unsafe extern "C" {}

pub(crate) fn with_attached_jni_env_and_app_context<T>(
    call: impl FnOnce(&mut jni::Env, &JObject) -> jni::errors::Result<T>,
) -> Result<T, String> {
    let context = ndk_context::android_context();
    // SAFETY: the VM the glue handed in, there for the life of the process
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: the glue's global reference to the application Context,
        // kept for the life of the process. `from_raw` takes it as if it
        // were a local reference, which is harmless: JNI takes a global
        // reference wherever it takes a local one, and the wrapper deletes
        // nothing when dropped (local references go with their frame), so
        // the global one is only borrowed here
        let app = unsafe { JObject::from_raw(env, context.context().cast()) };
        call(env, &app)
    })
    .map_err(|error: jni::errors::Error| error.to_string())
}

fn audio_manager<'local>(
    env: &mut jni::Env<'local>,
    app: &JObject,
) -> jni::errors::Result<JObject<'local>> {
    let name = env.new_string("audio")?;
    env.call_method(
        app,
        jni::jni_str!("getSystemService"),
        jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
        &[JValue::Object(&name)],
    )?
    .l()
}

#[cfg(feature = "call")]
pub(crate) fn call(on: bool) {
    let mode = if on { 3 } else { 0 };
    let set = with_attached_jni_env_and_app_context(|env, app| {
        let manager = audio_manager(env, app)?;
        env.call_method(
            &manager,
            jni::jni_str!("setMode"),
            jni::jni_sig!("(I)V"),
            &[JValue::Int(mode)],
        )?;
        Ok(())
    });
    if let Err(error) = set {
        tracing::warn!(target: "ducktape::av", %error, "audio mode not set");
    }
}

/// How the app asks the person for an Android permission (by its manifest
/// name, `android.permission.CAMERA`): whether it is granted, asking first
/// when it is not, blocking until the person answers.
pub type Asker = fn(&str) -> bool;

static ASKER: OnceLock<Asker> = OnceLock::new();

/// Sets how the app asks for a permission: the phone's glue, once, with
/// its Activity's own ask. Until then nothing is granted.
pub fn asks_through(asker: Asker) {
    let _ = ASKER.set(asker);
}

fn allowed(permission: &str) -> bool {
    ASKER.get().is_some_and(|ask| ask(permission))
}

pub(crate) fn camera_allowed() -> bool {
    allowed("android.permission.CAMERA")
}

pub(crate) fn microphone_allowed() -> bool {
    allowed("android.permission.RECORD_AUDIO")
}

pub(crate) fn settings_page(_: crate::Kind) -> Option<&'static str> {
    static PAGE: OnceLock<Option<String>> = OnceLock::new();
    PAGE.get_or_init(|| {
        with_attached_jni_env_and_app_context(|env, app| {
            let name = env
                .call_method(
                    app,
                    jni::jni_str!("getPackageName"),
                    jni::jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            env.cast_local::<JString>(name)?.try_to_string(env)
        })
        .map(|name| format!("package:{name}"))
        .ok()
    })
    .as_deref()
}

pub(crate) fn allow(kind: crate::Kind) -> Both<&'static str> {
    match kind {
        crate::Kind::Camera => Both::new(
            "Open Settings \u{2192} Permissions \u{2192} Camera, choose Allow only while using the app, then try again.",
            "설정 \u{2192} 권한 \u{2192} 카메라에서 앱 사용 중에만 허용을 고른 뒤 다시 시도하세요.",
        ),
        crate::Kind::Microphone => Both::new(
            "Open Settings \u{2192} Permissions \u{2192} Microphone, choose Allow only while using the app, then try again.",
            "설정 \u{2192} 권한 \u{2192} 마이크에서 앱 사용 중에만 허용을 고른 뒤 다시 시도하세요.",
        ),
        crate::Kind::Screen => Both::new(
            "Choose Start now when Android asks to share your screen.",
            "Android가 화면을 공유할지 물으면 지금 시작을 누르세요.",
        ),
    }
}

pub(crate) const ROUTED_IN_PLACE: bool = false;

fn listed(host: &cpal::Host, input: bool) -> Result<Vec<(AudioDevice, cpal::Device)>, String> {
    let devices = match input {
        true => host.input_devices(),
        false => host.output_devices(),
    }
    .map_err(|error| error.to_string())?;
    let mut found: Vec<cpal::Device> = Vec::new();
    let mut said = Vec::new();
    for device in devices {
        let (Ok(id), Ok(description)) = (device.id(), device.description()) else {
            continue;
        };
        said.push((id.to_string(), description));
        found.push(device);
    }
    Ok(recognizable(&said, input)
        .into_iter()
        .map(|(row, at)| (row, found[at].clone()))
        .collect())
}

pub(crate) fn audio_devices() -> Result<(Vec<AudioDevice>, Vec<AudioDevice>), String> {
    let host = cpal::default_host();
    let rows =
        |input| listed(&host, input).map(|listed| listed.into_iter().map(|(row, _)| row).collect());
    Ok((rows(true)?, rows(false)?))
}

pub(crate) fn find(host: &cpal::Host, id: Option<&str>, input: bool) -> Option<cpal::Device> {
    match id {
        Some(id) => listed(host, input)
            .ok()?
            .into_iter()
            .find(|(row, _)| row.device.id == id)
            .map(|(_, found)| found),
        None if input => host.default_input_device(),
        None => host.default_output_device(),
    }
}

pub(crate) fn input_name(input: &cpal::Device) -> Phrase {
    let id = input.id().map(|id| id.to_string()).ok();
    let listed = listed(&cpal::default_host(), true).unwrap_or_default();
    let named = |row: &&(AudioDevice, cpal::Device)| Some(&row.0.device.id) == id.as_ref();
    listed
        .iter()
        .find(named)
        .or_else(|| listed.iter().find(|(row, _)| row.device.default))
        .map(|(row, _)| row.device.name.clone())
        .unwrap_or_default()
}

pub(crate) fn heard() -> Option<Device> {
    listed(&cpal::default_host(), true)
        .ok()?
        .into_iter()
        .map(|(row, _)| row.device)
        .find(|device| device.default)
}

/// A microphone whose monitor is turned off once its sound falls onto the loudspeaker.
pub(crate) struct Active(#[allow(dead_code)] Option<crate::changes::Listening>);

/// The app itself says what Android tells it.
pub(crate) struct Watch;

pub(crate) fn watch_devices() -> Watch {
    Watch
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

pub(crate) fn activate(holds: Holds) -> Result<Active, Status> {
    let Holds::Microphone(feed, _) = holds else {
        return Ok(Active(None));
    };
    recorded_by(feed);
    Ok(Active(Some(turned_off_when_it_falls(feed.clone()))))
}

fn speakers() -> Vec<AudioDevice> {
    let listed = listed(&cpal::default_host(), false).unwrap_or_default();
    listed.into_iter().map(|(row, _)| row).collect()
}

fn turned_off_when_it_falls(feed: Arc<MicFeed>) -> crate::changes::Listening {
    let before = Mutex::new(speakers());
    crate::changes::listen(move || {
        let now = speakers();
        let mut before = before.lock().unwrap_or_else(PoisonError::into_inner);
        let output = feed.output();
        let fell = plays_loud(output.as_deref(), &now) && !plays_loud(output.as_deref(), &before);
        if fell && feed.monitoring() {
            feed.silence();
        }
        *before = now;
    })
}

static RECORDED: Mutex<Vec<Weak<MicFeed>>> = Mutex::new(Vec::new());
static TAKEN_BY_ANOTHER: AtomicBool = AtomicBool::new(false);

fn recorded_by(feed: &Arc<MicFeed>) {
    let mut recorded = RECORDED.lock().unwrap_or_else(PoisonError::into_inner);
    recorded.retain(|feed| feed.strong_count() > 0);
    recorded.push(Arc::downgrade(feed));
}

pub fn recordings_changed() {
    let Recordings { all, silenced } = recordings();
    if silenced {
        TAKEN_BY_ANOTHER.store(all > 1, Ordering::Relaxed);
        let recorded = RECORDED.lock().unwrap_or_else(PoisonError::into_inner);
        for feed in recorded.iter().filter_map(Weak::upgrade) {
            feed.end(Status::Gone(crate::MICROPHONE_TAKEN.into()));
        }
    } else if all == 0 && TAKEN_BY_ANOTHER.swap(false, Ordering::Relaxed) {
        crate::changes::devices_changed();
    }
}

#[derive(Default)]
struct Recordings {
    all: i32,
    silenced: bool,
}

fn recordings() -> Recordings {
    if cached_sdk_version().is_none_or(|sdk| sdk < 29) {
        return Recordings::default();
    }
    with_attached_jni_env_and_app_context(|env, app| {
        let audio = audio_manager(env, app)?;
        let active = env
            .call_method(
                &audio,
                jni::jni_str!("getActiveRecordingConfigurations"),
                jni::jni_sig!("()Ljava/util/List;"),
                &[],
            )?
            .l()?;
        let all = env
            .call_method(&active, jni::jni_str!("size"), jni::jni_sig!("()I"), &[])?
            .i()?;
        let mut silenced = false;
        for at in 0..all {
            let recording = env
                .call_method(
                    &active,
                    jni::jni_str!("get"),
                    jni::jni_sig!("(I)Ljava/lang/Object;"),
                    &[JValue::Int(at)],
                )?
                .l()?;
            silenced |= env
                .call_method(
                    &recording,
                    jni::jni_str!("isClientSilenced"),
                    jni::jni_sig!("()Z"),
                    &[],
                )?
                .z()?;
        }
        Ok(Recordings { all, silenced })
    })
    .unwrap_or_default()
}

fn cached_sdk_version() -> Option<i32> {
    static SDK: OnceLock<i32> = OnceLock::new();
    if let Some(sdk) = SDK.get() {
        return Some(*sdk);
    }
    let read = with_attached_jni_env_and_app_context(|env, _| {
        env.get_static_field(
            jni::jni_str!("android/os/Build$VERSION"),
            jni::jni_str!("SDK_INT"),
            jni::jni_sig!("I"),
        )?
        .i()
    })
    .ok()?;
    Some(*SDK.get_or_init(|| read))
}

fn camera_error(status: ffi::camera_status_t) -> Status {
    match status {
        ffi::camera_status_t::ACAMERA_ERROR_PERMISSION_DENIED => Status::Denied,
        ffi::camera_status_t::ACAMERA_ERROR_CAMERA_IN_USE
        | ffi::camera_status_t::ACAMERA_ERROR_MAX_CAMERA_IN_USE => Status::Busy,
        ffi::camera_status_t::ACAMERA_ERROR_CAMERA_DISCONNECTED => Status::NoDevice,
        ffi::camera_status_t::ACAMERA_ERROR_CAMERA_DISABLED => Status::Failed(phrase(
            "A device policy turned the camera off.",
            "기기 정책이 카메라를 막았습니다.",
        )),
        other => {
            tracing::warn!(target: "ducktape::av", status = other.0, "the camera refused to start");
            Status::Failed(phrase(
                "The camera refused to start.",
                "카메라가 켜지지 않았습니다.",
            ))
        }
    }
}

fn checked(status: ffi::camera_status_t) -> Result<(), Status> {
    match status {
        ffi::camera_status_t::ACAMERA_OK => Ok(()),
        other => Err(camera_error(other)),
    }
}

struct Manager(*mut ffi::ACameraManager);

impl Manager {
    fn new() -> Result<Self, Phrase> {
        // SAFETY: the NDK's constructor; null only when it has no camera service
        let manager = unsafe { ffi::ACameraManager_create() };
        match manager.is_null() {
            true => Err(phrase(
                "Android has no camera service.",
                "Android에 카메라 서비스가 없습니다.",
            )),
            false => Ok(Self(manager)),
        }
    }

    fn ids(&self) -> Result<Vec<String>, Phrase> {
        let mut list = ptr::null_mut();
        // SAFETY: a live manager; the list is ours until deleted below
        let status = unsafe { ffi::ACameraManager_getCameraIdList(self.0, &mut list) };
        checked(status).map_err(|_| {
            phrase(
                format!("The cameras did not list (Camera2 {}).", status.0),
                format!("카메라 목록을 읽지 못했습니다(Camera2 {}).", status.0),
            )
        })?;
        // SAFETY: the list the call above made, `numCameras` C strings long
        let ids = unsafe {
            let count = usize::try_from((*list).numCameras).unwrap_or(0);
            let ids = (0..count)
                .map(|at| {
                    CStr::from_ptr(*(*list).cameraIds.add(at))
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            ffi::ACameraManager_deleteCameraIdList(list);
            ids
        };
        Ok(ids)
    }

    fn characteristics(&self, id: &CStr) -> Option<Characteristics> {
        let mut metadata = ptr::null_mut();
        // SAFETY: a live manager and a C string id; the metadata is ours
        // until freed below
        let status = unsafe {
            ffi::ACameraManager_getCameraCharacteristics(self.0, id.as_ptr(), &mut metadata)
        };
        checked(status).ok()?;
        let entry = |tag: ffi::acamera_metadata_tag| {
            // SAFETY: a zeroed entry is a valid out parameter
            let mut entry: ffi::ACameraMetadata_const_entry = unsafe { std::mem::zeroed() };
            // SAFETY: live metadata; the entry points into it until freed
            let found = unsafe { ffi::ACameraMetadata_getConstEntry(metadata, tag.0, &mut entry) };
            (found == ffi::camera_status_t::ACAMERA_OK).then_some(entry)
        };
        // SAFETY: each tag's own type (u8 facing, i32 orientation and
        // stream configurations), `count` long, read before the free
        let characteristics = unsafe {
            let facing = entry(ffi::acamera_metadata_tag::ACAMERA_LENS_FACING)
                .filter(|entry| entry.count > 0)
                .map(|entry| *entry.data.u8_);
            let sensor = entry(ffi::acamera_metadata_tag::ACAMERA_SENSOR_ORIENTATION)
                .filter(|entry| entry.count > 0)
                .map_or(0, |entry| *entry.data.i32_);
            let configurations =
                entry(ffi::acamera_metadata_tag::ACAMERA_SCALER_AVAILABLE_STREAM_CONFIGURATIONS)
                    .map(|entry| {
                        std::slice::from_raw_parts(entry.data.i32_, entry.count as usize).to_vec()
                    })
                    .unwrap_or_default();
            ffi::ACameraMetadata_free(metadata);
            Characteristics {
                facing: facing_of(facing),
                sensor: sensor.rem_euclid(360) as u32,
                size: size(&configurations),
            }
        };
        Some(characteristics)
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        // SAFETY: made in `new`, deleted once
        unsafe { ffi::ACameraManager_delete(self.0) };
    }
}

struct Characteristics {
    facing: Facing,
    sensor: u32,
    size: Option<(i32, i32)>,
}

pub(crate) fn cameras() -> Result<Vec<CameraDevice>, String> {
    let manager = Manager::new().map_err(in_english)?;
    let mut found: Vec<(String, Facing)> = manager
        .ids()
        .map_err(in_english)?
        .into_iter()
        .filter_map(|id| {
            let facing = manager
                .characteristics(&CString::new(id.clone()).ok()?)?
                .facing;
            Some((id, facing))
        })
        .collect();
    let order = |facing: Facing| match facing {
        Facing::Front => 0,
        Facing::Back => 1,
        Facing::External => 2,
    };
    found.sort_by_key(|(_, facing)| order(*facing));
    let names = names(&found.iter().map(|(_, facing)| *facing).collect::<Vec<_>>());
    Ok(found
        .into_iter()
        .zip(names)
        .enumerate()
        .map(|(at, ((id, facing), name))| CameraDevice {
            device: Device {
                id: id.clone(),
                name,
                default: at == 0,
            },
            facing,
            handle: id,
        })
        .collect())
}

type Events = mpsc::Sender<Result<(), Status>>;

unsafe extern "C" fn disconnected(context: *mut c_void, _: *mut ffi::ACameraDevice) {
    // SAFETY: the `Events` box `open` handed in, alive until the device closed
    let tell = unsafe { &*context.cast::<Events>() };
    let _ = tell.send(Err(Status::Gone(phrase(
        "Another app or the system took the camera.",
        "다른 앱이나 시스템이 카메라를 가져갔습니다.",
    ))));
}

unsafe extern "C" fn failed(context: *mut c_void, _: *mut ffi::ACameraDevice, error: c_int) {
    // SAFETY: as in `disconnected`
    let tell = unsafe { &*context.cast::<Events>() };
    let status = match u32::try_from(error).unwrap_or(0) {
        ffi::ERROR_CAMERA_IN_USE | ffi::ERROR_MAX_CAMERAS_IN_USE => Status::Busy,
        ffi::ERROR_CAMERA_DISABLED => Status::Gone(phrase(
            "The system took the camera.",
            "시스템이 카메라를 껐습니다.",
        )),
        _ => {
            tracing::warn!(target: "ducktape::av", error, "the camera stopped");
            Status::Gone(phrase("The camera stopped.", "카메라가 멈췄습니다."))
        }
    };
    let _ = tell.send(Err(status));
}

unsafe extern "C" fn session_state(_: *mut c_void, _: *mut ffi::ACameraCaptureSession) {}

pub(crate) struct Camera {
    window: ndk::native_window::NativeWindow,
    reader: ImageReader,
    device: *mut ffi::ACameraDevice,
    container: *mut ffi::ACaptureSessionOutputContainer,
    output: *mut ffi::ACaptureSessionOutput,
    session: *mut ffi::ACameraCaptureSession,
    target: *mut ffi::ACameraOutputTarget,
    request: *mut ffi::ACaptureRequest,
    tell: *mut Events,
    events: mpsc::Receiver<Result<(), Status>>,
    front: bool,
    sensor: u32,
    _manager: Manager,
}

pub(crate) fn open(id: &str) -> Result<Camera, Status> {
    display_turned();
    let manager = Manager::new().map_err(Status::Failed)?;
    let id = CString::new(id).map_err(|_| Status::NoDevice)?;
    let characteristics = manager.characteristics(&id).ok_or(Status::NoDevice)?;
    let (width, height) = characteristics.size.ok_or_else(|| {
        Status::Failed(phrase(
            "The camera offers no YUV pictures.",
            "카메라가 쓸 수 있는 형식의 영상을 주지 않습니다.",
        ))
    })?;
    let (tell, events) = mpsc::channel();
    let fail = |error: ndk::media_error::MediaError| Status::failed(&error);
    let mut reader = ImageReader::new(width, height, ImageFormat::YUV_420_888, 4).map_err(fail)?;
    let came = tell.clone();
    reader
        .set_image_listener(Box::new(move |_| {
            let _ = came.send(Ok(()));
        }))
        .map_err(fail)?;
    let window = reader.window().map_err(fail)?;
    let mut camera = Camera {
        window,
        reader,
        device: ptr::null_mut(),
        container: ptr::null_mut(),
        output: ptr::null_mut(),
        session: ptr::null_mut(),
        target: ptr::null_mut(),
        request: ptr::null_mut(),
        tell: Box::into_raw(Box::new(tell)),
        events,
        front: characteristics.facing == Facing::Front,
        sensor: characteristics.sensor,
        _manager: manager,
    };
    let window = camera
        .window
        .ptr()
        .as_ptr()
        .cast::<ffi::ACameraWindowType>();
    let mut device_callbacks = ffi::ACameraDevice_StateCallbacks {
        context: camera.tell.cast(),
        onDisconnected: Some(disconnected),
        onError: Some(failed),
    };
    let session_callbacks = ffi::ACameraCaptureSession_stateCallbacks {
        context: ptr::null_mut(),
        onClosed: Some(session_state),
        onReady: Some(session_state),
        onActive: Some(session_state),
    };
    // SAFETY: Camera2's documented sequence on live objects, each made
    // into a field of `camera` before the next uses it; the callbacks'
    // context outlives the device (freed in drop, after it closed)
    unsafe {
        checked(ffi::ACameraManager_openCamera(
            camera._manager.0,
            id.as_ptr(),
            &mut device_callbacks,
            &mut camera.device,
        ))?;
        checked(ffi::ACaptureSessionOutputContainer_create(
            &mut camera.container,
        ))?;
        checked(ffi::ACaptureSessionOutput_create(
            window,
            &mut camera.output,
        ))?;
        checked(ffi::ACaptureSessionOutputContainer_add(
            camera.container,
            camera.output,
        ))?;
        checked(ffi::ACameraDevice_createCaptureSession(
            camera.device,
            camera.container,
            &session_callbacks,
            &mut camera.session,
        ))?;
        checked(ffi::ACameraDevice_createCaptureRequest(
            camera.device,
            ffi::ACameraDevice_request_template::TEMPLATE_PREVIEW,
            &mut camera.request,
        ))?;
        checked(ffi::ACameraOutputTarget_create(window, &mut camera.target))?;
        checked(ffi::ACaptureRequest_addTarget(
            camera.request,
            camera.target,
        ))?;
        checked(ffi::ACameraCaptureSession_setRepeatingRequest(
            camera.session,
            ptr::null_mut(),
            1,
            &mut camera.request,
            ptr::null_mut(),
        ))?;
    }
    Ok(camera)
}

impl Source for Camera {
    fn next(&mut self, wait: Duration, wanted: bool, mirror: bool) -> Result<Got, Status> {
        match self.events.recv_timeout(wait) {
            Ok(event) => event?,
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(Got::Nothing),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Status::Gone(Phrase::default()));
            }
        }
        while let Ok(event) = self.events.try_recv() {
            event?;
        }
        let image = match self.reader.acquire_latest_image() {
            Ok(AcquireResult::Image(image)) => image,
            Ok(_) => return Ok(Got::Nothing),
            Err(error) => return Err(Status::failed(&error)),
        };
        if !wanted {
            return Ok(Got::Frame);
        }
        let turn = upright(self.sensor, DISPLAY.load(Ordering::Relaxed), self.front);
        Ok(picture(&image, turn, mirror).map_or(Got::Frame, Got::Picture))
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: the calls that undo `open`'s, in reverse; each pointer is
        // null or made there, freed once. The device closes synchronously:
        // no callback comes after, so its context is freed then.
        unsafe {
            if !self.session.is_null() {
                ffi::ACameraCaptureSession_stopRepeating(self.session);
                ffi::ACameraCaptureSession_close(self.session);
            }
            if !self.device.is_null() {
                ffi::ACameraDevice_close(self.device);
            }
            if !self.request.is_null() {
                ffi::ACaptureRequest_free(self.request);
            }
            if !self.target.is_null() {
                ffi::ACameraOutputTarget_free(self.target);
            }
            if !self.container.is_null() {
                ffi::ACaptureSessionOutputContainer_free(self.container);
            }
            if !self.output.is_null() {
                ffi::ACaptureSessionOutput_free(self.output);
            }
            drop(Box::from_raw(self.tell));
        }
    }
}

static DISPLAY: AtomicU32 = AtomicU32::new(0);

pub fn display_turned() {
    DISPLAY.store(display_rotation_degrees(), Ordering::Relaxed);
}

fn display_rotation_degrees() -> u32 {
    with_attached_jni_env_and_app_context(|env, app| {
        let name = env.new_string("display")?;
        let displays = env
            .call_method(
                app,
                jni::jni_str!("getSystemService"),
                jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[JValue::Object(&name)],
            )?
            .l()?;
        let display = env
            .call_method(
                &displays,
                jni::jni_str!("getDisplay"),
                jni::jni_sig!("(I)Landroid/view/Display;"),
                &[JValue::Int(0)],
            )?
            .l()?;
        env.call_method(
            &display,
            jni::jni_str!("getRotation"),
            jni::jni_sig!("()I"),
            &[],
        )?
        .i()
    })
    .map_or(0, |rotation| (rotation.rem_euclid(4) * 90) as u32)
}

fn picture(image: &Image, turn: u32, mirror: bool) -> Option<Picture> {
    let plane = |at| -> Option<Plane<'_>> {
        Some(Plane {
            data: image.plane_data(at).ok()?,
            row: usize::try_from(image.plane_row_stride(at).ok()?).ok()?,
            pixel: usize::try_from(image.plane_pixel_stride(at).ok()?).ok()?,
        })
    };
    let width = usize::try_from(image.width().ok()?).ok()?;
    let height = usize::try_from(image.height().ok()?).ok()?;
    yuv420_to_bgra(
        [plane(0)?, plane(1)?, plane(2)?],
        width,
        height,
        turn,
        mirror,
    )
}
