//! What Settings says of what this phone refuses: each once, with the press that lets it where there is one, and looked
//! at again each time Settings opens.
use super::*;
use join::tests::until;
use push::{Address, Allowed, Kept, Kind, RelayAt, Woken};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const FIRST: &str = "account/notifications/0";
const SECOND: &str = "account/notifications/1";

/// The phone's store: shut while `0` holds.
struct Keys(Arc<AtomicBool>);

impl Keys {
    fn answer<T>(&self, open: T) -> Result<T, Phrase> {
        match self.0.load(Ordering::Relaxed) {
            true => Err(Phrase::as_is("locked")),
            false => Ok(open),
        }
    }
}

impl wake::Store for Keys {
    fn get(&self, _: &str) -> Result<Option<Vec<u8>>, Phrase> {
        self.answer(None)
    }

    fn set(&self, _: &str, _: &[u8]) -> Result<(), Phrase> {
        self.answer(())
    }
}

struct Refusing {
    kind: Kind,
    allowed: Mutex<Allowed>,
    locked: Arc<AtomicBool>,
    pressed: Arc<AtomicUsize>,
}

impl push::Device for Refusing {
    fn kind(&self) -> Kind {
        self.kind
    }

    fn address(&self, _: RelayAt) -> rt::Fut<'static, Option<Address>> {
        Box::pin(std::future::ready(None))
    }

    fn allowed(&self) -> Allowed {
        *self.allowed.lock().unwrap()
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        async_channel::bounded(1).1
    }

    fn items(&self) -> Option<Kept> {
        Some(Arc::new(wake::OneByOne::new(Keys(self.locked.clone()))))
    }

    fn reads_unwoken(&self) -> bool {
        false
    }

    fn show(&self, _: Woken) {}

    fn allow(&self) -> Option<Box<dyn Fn()>> {
        let pressed = self.pressed.clone();
        Some(Box::new(move || {
            pressed.fetch_add(1, Ordering::Relaxed);
        }))
    }
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> bool {
    run_out(cx);
    cx.debug_bounds(id).is_some()
}

#[gpui_kit::test]
fn the_offer_of_notices_picked_in_the_list_asks_whether_they_show_before_that_turn_is_over(
    cx: &mut TestAppContext,
) {
    let device = Arc::new(Refusing {
        kind: Kind::Browser,
        allowed: Mutex::new(Allowed::Unasked),
        locked: Arc::default(),
        pressed: Arc::default(),
    });
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let (shared, stack) = cx.update(seated);
    let of_the_phone = device.clone();
    notices_tab::draws_rows(&shared);
    cx.update(|cx| {
        let registrar = push::Registrar::start(shared.clone(), of_the_phone.clone(), cx);
        let phone = cx.global_mut::<Phone>();
        phone.device = of_the_phone;
        phone.registrar = registrar;
        shared.account.update(cx, |account, cx| {
            let found = ducktape_host::session::AccountState {
                account: Some(Some((9, "ada".into()))),
                ..Default::default()
            };
            account.seed(found, None, None, cx);
        });
    });
    let (_, stack, cx) = shown(true, shared.clone(), stack, cx);
    click("tab/notifications", cx);
    let offers = shared.notifications.read_with(cx, |it, _| {
        it.rows_where(|entry| entry.title == "Get notifications in this browser")
    });
    let [offer] = &offers[..] else {
        panic!("not one offer: {offers:?}");
    };
    assert_eq!(device.pressed.load(Ordering::Relaxed), 0);
    notices_tab::pick(offer.clone(), &shared, &stack, cx);
    assert_eq!(device.pressed.load(Ordering::Relaxed), 1);
}

#[gpui_kit::test]
fn settings_says_each_thing_the_phone_refuses_once_and_looks_again_as_it_opens(
    cx: &mut TestAppContext,
) {
    let device = Arc::new(Refusing {
        kind: Kind::Phone,
        allowed: Mutex::new(Allowed::Yes),
        locked: Arc::default(),
        pressed: Arc::default(),
    });
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let (shared, stack) = cx.update(seated);
    let of_the_phone = device.clone();
    cx.update(|cx| {
        let registrar = push::Registrar::start(shared.clone(), of_the_phone.clone(), cx);
        let phone = cx.global_mut::<Phone>();
        phone.device = of_the_phone;
        phone.registrar = registrar;
    });
    let (_, _, cx) = shown(true, shared, stack, cx);
    click("tab/account", cx);
    assert!(
        !drawn(FIRST, cx),
        "a phone that refuses nothing says it does"
    );

    click("tab/home", cx);
    *device.allowed.lock().unwrap() = Allowed::No;
    device.locked.store(true, Ordering::Relaxed);
    click("tab/account", cx);
    until(cx, |cx| drawn(SECOND, cx));
    assert!(drawn(FIRST, cx));
    assert!(
        !drawn("account/notifications/1/allow", cx),
        "a press that would not open the store"
    );
    click("account/notifications/0/allow", cx);
    assert_eq!(device.pressed.load(Ordering::Relaxed), 1);

    click("tab/home", cx);
    *device.allowed.lock().unwrap() = Allowed::Yes;
    device.locked.store(false, Ordering::Relaxed);
    click("tab/account", cx);
    until(cx, |cx| !drawn(FIRST, cx));
}
