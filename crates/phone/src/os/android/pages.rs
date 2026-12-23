//! The page engine `MainActivity`'s `Pages` runs: an Android WebView per web piece, made, placed and
//! steered through the Activity on gm's render thread, and what each view hears told back to its page.
#![allow(unsafe_code, reason = "the JNI entries the Activity's pages call")]

use ducktape_web::{Abilities, Engine, Go, Loaded, PageState, Placed, Steer, Told};
use gpui_mobile::android::jni::{activity, with_env};
use jni::objects::{JClass, JString, JValue};
use jni::sys::{jboolean, jint, jlong};
use jni::{Env, EnvUnowned};

type Policy = jni::errors::ThrowRuntimeExAndDefault;

struct Pages;

pub(crate) fn install() {
    ducktape_web::install(Box::new(Pages));
}

fn followed(what: &str, called: Result<(), String>) {
    if let Err(error) = called {
        tracing::error!(target: "ducktape::phone", %error, what, "a page's web view did not follow");
    }
}

impl Engine for Pages {
    fn open(&self, page: u64, address: &str) {
        let opened = with_env(|env| {
            let activity = activity(env)?;
            let address = env.new_string(address).map_err(|error| error.to_string())?;
            env.call_method(
                &activity,
                jni::jni_str!("pageOpen"),
                jni::jni_sig!("(JLjava/lang/String;)V"),
                &[JValue::Long(page as jlong), JValue::Object(&address)],
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        followed("open", opened);
    }

    fn place(&self, page: u64, at: Option<Placed>) {
        let (shown, at) = match at {
            Some(at) => (true, [at.x, at.y, at.width, at.height, at.scale]),
            None => (false, [0.; 5]),
        };
        let placed = with_env(|env| {
            let activity = activity(env)?;
            env.call_method(
                &activity,
                jni::jni_str!("pagePlace"),
                jni::jni_sig!("(JZFFFFF)V"),
                &[
                    JValue::Long(page as jlong),
                    JValue::Bool(shown),
                    JValue::Float(at[0]),
                    JValue::Float(at[1]),
                    JValue::Float(at[2]),
                    JValue::Float(at[3]),
                    JValue::Float(at[4]),
                ],
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        followed("place", placed);
    }

    fn go(&self, page: u64, to: Go) {
        let (to, address) = match to {
            Go::Load(address) => (0, address),
            Go::Back => (1, String::new()),
            Go::Forward => (2, String::new()),
            Go::Reload => (3, String::new()),
            Go::Stop => (4, String::new()),
            Go::Find { .. } | Go::StopFinding | Go::Zoom(_) | Go::Print => return,
        };
        let went = with_env(|env| {
            let activity = activity(env)?;
            let address = env
                .new_string(&address)
                .map_err(|error| error.to_string())?;
            env.call_method(
                &activity,
                jni::jni_str!("pageGo"),
                jni::jni_sig!("(JILjava/lang/String;)V"),
                &[
                    JValue::Long(page as jlong),
                    JValue::Int(to),
                    JValue::Object(&address),
                ],
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        followed("go", went);
    }

    fn new_windows_out(&self, page: u64, out: bool) {
        let set = with_env(|env| {
            let activity = activity(env)?;
            env.call_method(
                &activity,
                jni::jni_str!("pageNewWindowsOut"),
                jni::jni_sig!("(JZ)V"),
                &[JValue::Long(page as jlong), JValue::Bool(out)],
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        followed("new windows", set);
    }

    fn appearance(&self, dark: bool, zoom: f64) {
        let set = with_env(|env| {
            let activity = activity(env)?;
            env.call_method(
                &activity,
                jni::jni_str!("pageAppearance"),
                jni::jni_sig!("(ZD)V"),
                &[JValue::Bool(dark), JValue::Double(zoom)],
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        followed("appearance", set);
    }

    fn close(&self, page: u64) {
        let closed = with_env(|env| {
            let activity = activity(env)?;
            env.call_method(
                &activity,
                jni::jni_str!("pageClose"),
                jni::jni_sig!("(J)V"),
                &[JValue::Long(page as jlong)],
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        followed("close", closed);
    }

    fn abilities(&self) -> Abilities {
        Abilities::default()
    }

    fn serve(&self, _: u64, _: &[String]) {}

    fn steer(&self, _: u64, _: u32, _: Steer) {}
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_industries_ducktape_mobile_Native_pageLoads<'caller>(
    mut env: EnvUnowned<'caller>,
    _: JClass<'caller>,
    address: JString<'caller>,
) -> jboolean {
    env.with_env(|_: &mut Env| -> jni::errors::Result<jboolean> {
        Ok(ducktape_web::loads(&address.to_string()))
    })
    .resolve::<Policy>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_industries_ducktape_mobile_Native_pageState<'caller>(
    mut env: EnvUnowned<'caller>,
    _: JClass<'caller>,
    page: jlong,
    url: JString<'caller>,
    title: JString<'caller>,
    flags: jint,
    status: jint,
) {
    env.with_env(|_: &mut Env| -> jni::errors::Result<()> {
        let loaded = match status {
            ..0 => None,
            0 => Some(Loaded::Failed),
            status => Some(Loaded::Answered(u16::try_from(status).unwrap_or(0))),
        };
        let state = PageState {
            url: url.to_string(),
            title: title.to_string(),
            loading: flags & 1 != 0,
            can_go_back: flags & 2 != 0,
            can_go_forward: flags & 4 != 0,
            height: None,
            loaded,
            icon_png: Vec::new(),
            found: None,
        };
        ducktape_web::tell(page as u64, Told::State(state));
        Ok(())
    })
    .resolve::<Policy>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_industries_ducktape_mobile_Native_pageLeave<'caller>(
    mut env: EnvUnowned<'caller>,
    _: JClass<'caller>,
    page: jlong,
    address: JString<'caller>,
) {
    env.with_env(|_: &mut Env| -> jni::errors::Result<()> {
        ducktape_web::tell(page as u64, Told::Leave(address.to_string()));
        Ok(())
    })
    .resolve::<Policy>();
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_industries_ducktape_mobile_Native_pageNewWindow<'caller>(
    mut env: EnvUnowned<'caller>,
    _: JClass<'caller>,
    page: jlong,
    address: JString<'caller>,
) {
    env.with_env(|_: &mut Env| -> jni::errors::Result<()> {
        ducktape_web::tell(page as u64, Told::NewWindow(address.to_string()));
        Ok(())
    })
    .resolve::<Policy>();
}
