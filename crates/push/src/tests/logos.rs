//! What a network wears in the app is kept for its notices, each time it moves there.
use super::*;
use ducktape_host::render::KeptPicture;
use ducktape_host::session::Wearer;

struct Shown {
    registrar: Entity<Registrar>,
    device: Arc<Handset>,
    known: KnownState,
    wearer: Wearer,
    chain: String,
}

impl Shown {
    fn of_one_network(cx: &mut TestAppContext) -> Shown {
        let (registrar, network, device) = registrar(vec![endpoint(NODE)], cx);
        let known = registrar.read_with(cx, |this, cx| this.shared.known.read(cx).get().clone());
        Shown {
            registrar,
            device,
            known,
            wearer: Wearer::Network(network.genesis.unwrap()),
            chain: network.chain().unwrap(),
        }
    }

    fn show(&self, known: KnownState, cx: &mut TestAppContext) {
        self.registrar.update(cx, |this, cx| {
            let of_the_app = this.shared.known.clone();
            of_the_app.update(cx, |entity, cx| entity.seed(known, cx));
        });
    }

    async fn kept(&self, known: KnownState, cx: &mut TestAppContext) -> Option<String> {
        self.show(known, cx);
        cx.run_until_parked();
        let wearing = self.registrar.update(cx, |this, _| {
            std::mem::replace(&mut this.wearing, Task::ready(None))
        });
        let worn = wearing.await;
        self.registrar
            .update(cx, |this, _| this.wearing = Task::ready(worn));
        let name = format!("push-logo/{}", self.chain);
        let kept = self.device.items.get(&name).await.unwrap()?;
        let logo: String = serde_json::from_slice(&kept).unwrap();
        (!logo.is_empty()).then_some(logo)
    }

    fn showing(&self, logo: &KeptPicture) -> KnownState {
        KnownState {
            pictures: [(self.wearer, logo.clone())].into(),
            ..self.known.clone()
        }
    }

    fn still_reading(&self) -> KnownState {
        KnownState {
            unread: [self.wearer].into(),
            ..self.known.clone()
        }
    }
}

#[gpui_kit::test]
async fn a_notice_wears_the_logo_the_app_shows_and_the_last_one_while_the_app_reads_it(
    cx: &mut TestAppContext,
) {
    let shown = Shown::of_one_network(cx);
    let [first, second] = [1, 2].map(KeptPicture::of_shade);
    let [as_first, as_second] = [&first, &second].map(|logo| logo.squared(180));
    assert!(as_first.is_some() && as_first != as_second);
    assert_eq!(shown.kept(shown.known.clone(), cx).await, None);
    assert_eq!(shown.kept(shown.showing(&first), cx).await, as_first);
    assert_eq!(shown.kept(shown.still_reading(), cx).await, as_first);
    assert_eq!(shown.kept(shown.showing(&second), cx).await, as_second);
    shown.show(shown.showing(&first), cx);
    assert_eq!(shown.kept(shown.showing(&second), cx).await, as_second);
    assert_eq!(
        shown.kept(shown.known.clone(), cx).await,
        None,
        "it has none"
    );
}

#[gpui_kit::test]
async fn a_logo_this_device_refused_to_keep_is_kept_the_next_time_the_app_is_told_of_its_networks(
    cx: &mut TestAppContext,
) {
    let shown = Shown::of_one_network(cx);
    let logo = KeptPicture::of_shade(1);
    shown.kept(shown.known.clone(), cx).await;
    *shown.device.items.store.writes.lock().unwrap() = Some(phone_locked());
    assert_eq!(shown.kept(shown.showing(&logo), cx).await, None);
    *shown.device.items.store.writes.lock().unwrap() = None;
    assert_eq!(
        shown.kept(shown.showing(&logo), cx).await,
        logo.squared(180)
    );
}
