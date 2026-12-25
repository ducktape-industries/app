//! A page a person's browser comes back to on this computer: one catch per loopback port, which the
//! request back to its path ends with the whole address it came to, a newer catch on its port ends
//! with a refusal, and dropping its `Catching` ends. A host built without `catch` catches none.

use ducktape_locale::{Phrase, Tongue};
#[cfg(feature = "catch")]
use std::collections::BTreeMap;
#[cfg(feature = "catch")]
use std::sync::Mutex;
#[cfg(feature = "catch")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "catch")]
use ducktape_locale::phrase;

#[cfg(feature = "catch")]
const MARK: &str = include_str!("../../../assets/icon.svg");

#[cfg(feature = "catch")]
static HELD: Mutex<BTreeMap<u16, Held>> = Mutex::new(BTreeMap::new());
#[cfg(feature = "catch")]
static TOKENS: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "catch")]
struct Held {
    token: u64,
    listener: std::net::TcpListener,
    _taken_over: futures::channel::oneshot::Sender<()>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotLoopback,
    Held(String),
    Unavailable,
}

pub struct Catching {
    #[cfg(feature = "catch")]
    port: u16,
    #[cfg(feature = "catch")]
    token: u64,
}

pub type Returned = rt::Fut<'static, Result<String, Phrase>>;

#[cfg(feature = "catch")]
pub fn catch(back: &str, t: Tongue) -> Result<(Catching, Returned), Refused> {
    let back = rt::net::Loopback::parse(back).ok_or(Refused::NotLoopback)?;
    let port = back.port();
    let token = TOKENS.fetch_add(1, Ordering::Relaxed);
    let (taken_over, ended) = futures::channel::oneshot::channel::<()>();
    let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let listener = match held.remove(&port) {
        Some(older) => older.listener,
        None => back
            .bind()
            .map_err(|error| Refused::Held(error.to_string()))?,
    };
    let listening = listener
        .try_clone()
        .map_err(|error| Refused::Held(error.to_string()))?;
    let _taken_over = taken_over;
    held.insert(
        port,
        Held {
            token,
            listener,
            _taken_over,
        },
    );
    drop(held);
    let returned: Returned = Box::pin(async move {
        let page = landing(t);
        let returned = std::pin::pin!(back.returned(listening, &page));
        match futures::future::select(ended, returned).await {
            futures::future::Either::Left(_) => Err(phrase(
                "A newer sign-in on this computer took this one's place.",
                "이 컴퓨터에서 새로 시작한 로그인이 이 로그인을 대신했습니다.",
            )),
            futures::future::Either::Right((returned, _)) => {
                release(port, token);
                returned.map_err(|error| {
                    phrase(
                        format!("The sign-in did not come back to this computer: {error}"),
                        format!("로그인 결과가 이 컴퓨터로 돌아오지 않았습니다: {error}"),
                    )
                })
            }
        }
    });
    Ok((Catching { port, token }, returned))
}

#[cfg(not(feature = "catch"))]
pub fn catch(_: &str, _: Tongue) -> Result<(Catching, Returned), Refused> {
    Err(Refused::Unavailable)
}

impl Catching {
    #[cfg(feature = "catch")]
    pub fn port(&self) -> u16 {
        self.port
    }
}

#[cfg(feature = "catch")]
impl Drop for Catching {
    fn drop(&mut self) {
        release(self.port, self.token);
    }
}

#[cfg(feature = "catch")]
fn release(port: u16, token: u64) {
    let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if held.get(&port).is_some_and(|held| held.token == token) {
        held.remove(&port);
    }
}

#[cfg(feature = "catch")]
fn landing(t: Tongue) -> String {
    let palette = |palette: &design::Palette| {
        format!(
            "--bg:{};--ink:{};--muted:{}",
            rgb(palette.background),
            rgb(palette.foreground),
            rgb(palette.muted)
        )
    };
    let (light, dark) = (palette(&design::LIGHT), palette(&design::DARK));
    let (title, close) = (
        t.says("Back in ducktape", "ducktape로 돌아왔습니다"),
        t.says("You can close this tab.", "이 탭은 닫으셔도 됩니다."),
    );
    let lang = match t {
        Tongue::English => "en",
        Tongue::Korean => "ko",
    };
    format!(
        "<!doctype html><html lang=\"{lang}\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><title>{title}</title><style>:root{{{light}}}@media (prefers-color-scheme:dark){{:root{{{dark}}}}}body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:var(--bg);color:var(--ink);font:15px/1.5 -apple-system,BlinkMacSystemFont,\"Segoe UI\",sans-serif}}main{{width:min(420px,100% - 48px);display:flex;flex-direction:column;gap:14px}}main>svg{{width:56px;height:56px;margin-left:-6px}}h1{{margin:0;font-size:28px;font-weight:500}}p{{margin:0;color:var(--muted)}}</style><main>{MARK}<h1>{title}</h1><p>{close}</p></main></html>"
    )
}

#[cfg(feature = "catch")]
fn rgb([red, green, blue, _]: [f32; 4]) -> String {
    let byte = |part: f32| (part * 255.).round() as u8;
    format!(
        "#{red:02x}{green:02x}{blue:02x}",
        red = byte(red),
        green = byte(green),
        blue = byte(blue)
    )
}

#[cfg(all(test, feature = "catch"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_newer_catch_takes_its_port_over_and_a_dropped_one_frees_it() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let back = format!("http://127.0.0.1:{port}/back");
        let refused = catch(&back, Tongue::English).err();
        assert!(
            matches!(refused, Some(Refused::Held(_))),
            "a port a program holds is not caught: {refused:?}"
        );
        let (_taken_over, seated) = futures::channel::oneshot::channel();
        let held = Held {
            token: TOKENS.fetch_add(1, Ordering::Relaxed),
            listener,
            _taken_over,
        };
        HELD.lock().unwrap().insert(port, held);
        let (first, older) = catch(&back, Tongue::English).unwrap();
        assert!(seated.await.is_err(), "the catch that held the port ends");
        let (second, newer) = catch(&back, Tongue::English).unwrap();
        assert!(older.await.is_err(), "the older catch ends refused");
        drop(second);
        assert!(newer.await.is_err(), "dropping a catch ends it");
        drop(first);
        assert!(
            !HELD.lock().unwrap().contains_key(&port),
            "the port is held once every catch on it is dropped"
        );
        assert_eq!(
            catch("http://example.com:1455/back", Tongue::English).err(),
            Some(Refused::NotLoopback)
        );
    }
}
