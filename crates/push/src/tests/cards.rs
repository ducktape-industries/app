//! The cards of this device's lock screen, against an OS that keeps each it is handed and a network that moves them.
use super::*;
use abi::open::{Later, Open};
use ducktape_host::contract::{CardOf, CardRefused, os};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use store::progress::{Over, Progress, StageMark, Tone};

#[derive(Default)]
pub(super) struct Shelf {
    denied: AtomicBool,
    up: Mutex<Vec<(Up, Shown)>>,
    ended: Mutex<Vec<Option<Last>>>,
    most: Mutex<usize>,
}

fn reached_by(token: &str) -> Option<Address> {
    let token = token.into();
    let sandbox = false;
    Some(Address::AppleCard { token, sandbox })
}

impl Cards for Shelf {
    fn allowed(&self) -> bool {
        !self.denied.load(Ordering::Relaxed)
    }

    fn up(&self) -> Vec<Up> {
        let up = self.up.lock().unwrap();
        up.iter().map(|(up, _)| up.clone()).collect()
    }

    fn raise(
        &self,
        card: wake::Card,
        shown: Shown,
        most: usize,
        _: Option<PathBuf>,
    ) -> rt::Fut<'static, Result<Up, Phrase>> {
        let up = Up {
            id: card.address.clone(),
            card,
            address: reached_by("c1"),
        };
        *self.most.lock().unwrap() = most;
        self.up.lock().unwrap().push((up.clone(), shown));
        Box::pin(std::future::ready(Ok(up)))
    }

    fn show(&self, id: &str, shown: Shown) {
        let mut up = self.up.lock().unwrap();
        up.iter_mut()
            .filter(|(up, _)| up.id == id)
            .for_each(|(_, now)| *now = shown.clone());
    }

    fn lower(&self, id: &str, last: Option<Last>) {
        self.up.lock().unwrap().retain(|(up, _)| up.id != id);
        self.ended.lock().unwrap().push(last);
    }
}

struct Played {
    device: Handset,
    network: Arc<Mutex<played::Played>>,
    url: String,
    want: Want,
    of: CardOf,
}

async fn enrolled(keyring: &str, address: &str) -> Played {
    let key = os().make_device_key(keyring).await;
    let (url, network) = played::started();
    let chain = played::chain();
    let want = Want {
        keyring: keyring.into(),
        ..want(&chain, 15, &hex_encode(&key.unwrap().public_key()))
    };
    let device = Handset {
        reads_unwoken: true,
        cards: Some(Shelf::default()),
        ..Handset::default()
    };
    network.lock().unwrap().progress = Some(progress(0));
    let of = CardOf {
        chain,
        address: address.into(),
        asks: [played::ASKS.query, played::ASKS.reply],
    };
    let played = Played {
        device,
        network,
        url,
        want,
        of,
    };
    assert_eq!(played.settled().await, Ok(Enrolled::On));
    played.took();
    played
}

fn progress(at: u32) -> Progress {
    let stage = |name: &str| StageMark {
        name: name.into(),
        icon: None,
        color: None,
    };
    Progress {
        title: "출시 노트 쓰기".into(),
        who: None,
        line: "자료를 읽습니다".into(),
        stages: vec![stage("읽기"), stage("초안")],
        at,
        running: None,
        over: None,
        drawn: Later(None),
    }
}

fn over(stays: u64) -> Progress {
    Progress {
        over: Some(Over {
            word: "Done".into(),
            tone: Tone::Good,
            stays,
        }),
        ..progress(2)
    }
}

impl Played {
    fn shelf(&self) -> &Shelf {
        self.device.cards.as_ref().unwrap()
    }

    fn took(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.network.lock().unwrap().took)
    }

    async fn settled(&self) -> Settled<Enrolled> {
        self.settles(&self.want).await
    }

    async fn settles(&self, want: &Want) -> Settled<Enrolled> {
        let rows = Rows::new(self.device.items());
        let (url, tongue) = (Some(self.url.clone()), Tongue::English);
        enroll::settle(&self.device, &rows, want, url, tongue).await
    }

    async fn raised(&self) -> Result<(), CardRefused> {
        raise(&self.device, self.shelf(), &self.of).await
    }

    fn is_up(&self) -> bool {
        !self.shelf().up.lock().unwrap().is_empty()
    }

    fn says(&self, progress: Option<Progress>) {
        self.network.lock().unwrap().progress = progress;
    }
}

#[tokio::test]
async fn a_card_put_up_is_moved_by_its_network_until_it_is_down() {
    let played = enrolled("cards-up", "@org/job/1").await;
    assert_eq!(played.raised().await, Ok(()));
    assert_eq!(played.took(), ["raise"]);
    let held = played.network.lock().unwrap().cards["@org/job/1"].clone();
    assert_eq!(held.asks, played::ASKS);
    for _ in 0..2 {
        assert_eq!(played.raised().await, Ok(()));
        assert_eq!(played.settled().await, Ok(Enrolled::On));
    }
    assert_eq!(played.took(), [""; 0], "what stood was sent again");
    assert_eq!(played.shelf().up().len(), 1);

    played.shelf().up.lock().unwrap()[0].0.address = reached_by("c2");
    played.settled().await.unwrap();
    assert_eq!(played.took(), ["raise"], "its token moved");
    {
        let mut network = played.network.lock().unwrap();
        network.cards.get_mut("@org/job/1").unwrap().stands = false;
    }
    played.settled().await.unwrap();
    assert_eq!(played.took(), ["raise"], "its network moved it no more");

    lower(played.shelf(), &played.of.chain, "@org/job/2");
    assert!(played.is_up(), "another's was taken down");
    lower(played.shelf(), &played.of.chain, &played.of.address);
    assert!(!played.is_up());
    for _ in 0..2 {
        played.settled().await.unwrap();
    }
    assert_eq!(played.took(), ["lower"]);
}

#[tokio::test]
async fn a_card_no_network_moves_is_not_left_up_and_the_person_hears_why() {
    let played = enrolled("cards-refused", "@org/job/3").await;
    let refused = async |why: &str| {
        let refused = played.raised().await;
        assert!(
            matches!(refused, Err(CardRefused::Failed(_))),
            "{why}: {refused:?}"
        );
        assert!(!played.is_up(), "{why}");
        assert_eq!(played.took(), [""; 0], "{why}");
    };
    played.network.lock().unwrap().refuses = true;
    refused("its network said no").await;
    played.network.lock().unwrap().refuses = false;
    played.says(None);
    refused("nothing says how far along it is").await;
    played.says(Some(over(0)));
    refused("it is over").await;
    played.says(Some(progress(0)));
    played.network.lock().unwrap().routed = false;
    refused("the network wakes nothing").await;
    played.network.lock().unwrap().routed = true;
    let elsewhere = CardOf {
        chain: AWAY.into(),
        ..played.of.clone()
    };
    let unknown = raise(&played.device, played.shelf(), &elsewhere).await;
    assert!(matches!(unknown, Err(CardRefused::Failed(_))));
    played.shelf().denied.store(true, Ordering::Relaxed);
    let denied = played.raised().await;
    assert!(matches!(denied, Err(CardRefused::NotAllowed(_))));
    played.shelf().denied.store(false, Ordering::Relaxed);
    assert_eq!(played.raised().await, Ok(()), "a press after them all");
}

#[tokio::test]
async fn a_second_press_while_the_first_goes_up_puts_up_no_other() {
    let played = enrolled("cards-twice", "@org/job/10").await;
    let pressed = futures::join!(played.raised(), played.raised());
    assert_eq!(pressed, (Ok(()), Ok(())));
    assert_eq!(played.shelf().up().len(), 1);
    assert_eq!(played.took(), ["raise"]);
    lower(played.shelf(), &played.of.chain, &played.of.address);
    assert_eq!(played.raised().await, Ok(()), "a press after them both");
    assert!(played.is_up());
}

#[tokio::test]
async fn what_a_lost_push_said_is_drawn_as_the_app_looks_again() {
    let played = enrolled("cards-lost", "@org/job/4").await;
    played.raised().await.unwrap();
    played.says(Some(progress(1)));
    played.settled().await.unwrap();
    let (up, shown) = played.shelf().up.lock().unwrap()[0].clone();
    assert_eq!(shown.at, 1);
    let words = push_contract::uncarried(&shown.words).unwrap();
    let opened = delivery::Pending::from_seed(up.card.seed().unwrap()).accept(&words);
    let read: Open<Progress> = abi::decode(&opened.unwrap()).unwrap();
    assert_eq!(read.read(), Some(progress(1)));

    let ended = || played.shelf().ended.lock().unwrap().pop().unwrap();
    played.took();
    played.says(Some(over(900_000)));
    played.settled().await.unwrap();
    assert!(!played.is_up());
    assert_eq!(ended().map(|last| last.stays), Some(900));
    assert_eq!(played.took(), ["lower"]);

    for gone in [Some(over(0)), None] {
        played.says(Some(progress(0)));
        played.raised().await.unwrap();
        played.says(gone);
        played.settled().await.unwrap();
        assert_eq!((ended(), played.is_up()), (None, false));
    }
}

#[tokio::test]
async fn a_network_that_wakes_nothing_or_is_left_has_no_card_up() {
    let played = enrolled("cards-left", "@org/job/5").await;
    played.raised().await.unwrap();
    played.network.lock().unwrap().routed = false;
    assert_eq!(played.settled().await, Ok(Enrolled::Off(Off::NoPush)));
    assert!(!played.is_up());

    played.network.lock().unwrap().routed = true;
    played.settled().await.unwrap();
    played.raised().await.unwrap();
    let leaves = Want {
        leaves: true,
        ..played.want.clone()
    };
    played.settles(&leaves).await.unwrap();
    assert!(!played.is_up());
}

#[tokio::test]
async fn a_node_that_serves_another_network_is_told_nothing_of_this_one() {
    let played = enrolled("cards-elsewhere", "@org/job/10").await;
    let away = Want {
        chain: AWAY.into(),
        ..played.want.clone()
    };
    let elsewhere = Err(Failed::Stopped(ELSEWHERE.into()));
    assert_eq!(played.settles(&away).await, elsewhere);
    let leaves = Want {
        leaves: true,
        ..away
    };
    assert_eq!(played.settles(&leaves).await, elsewhere);
    assert_eq!(played.took(), [""; 0]);
}

#[tokio::test]
async fn a_card_its_network_refuses_later_comes_down_and_holds_up_no_other() {
    let played = enrolled("cards-later", "@org/job/6").await;
    let next = CardOf {
        address: "@org/job/7".into(),
        ..played.of.clone()
    };
    played.raised().await.unwrap();
    raise(&played.device, played.shelf(), &next).await.unwrap();
    played.took();
    {
        let mut network = played.network.lock().unwrap();
        network.cards.clear();
        network.refuses_card = Some(played.of.address.clone());
    }
    assert_eq!(played.settled().await, Ok(Enrolled::On));
    let up = played.shelf().up();
    let up: Vec<&str> = up.iter().map(|up| up.card.address.as_str()).collect();
    assert_eq!(up, [next.address.as_str()]);
    assert_eq!(played.took(), ["raise"]);
}

#[tokio::test]
async fn a_network_left_while_its_node_is_down_has_no_card_up() {
    let mut played = enrolled("cards-dead", "@org/job/8").await;
    played.raised().await.unwrap();
    played.url = "http://127.0.0.1:1".into();
    assert!(played.settled().await.is_err());
    assert!(played.is_up(), "a node that does not answer took it down");
    let leaves = Want {
        leaves: true,
        ..played.want.clone()
    };
    assert!(played.settles(&leaves).await.is_err());
    assert!(!played.is_up());
}

#[tokio::test]
async fn what_a_card_carries_and_the_most_it_says_fit_what_ios_takes_of_both() {
    let played = enrolled("cards-room", "@org/job/9").await;
    let long = Progress {
        title: "제목 ".repeat(900),
        line: "말 ".repeat(900),
        ..progress(0)
    };
    played.says(Some(long));
    played.raised().await.unwrap();
    let (up, shown) = played.shelf().up.lock().unwrap()[0].clone();
    let most = *played.shelf().most.lock().unwrap();
    assert!(shown.words.len() <= most, "{} {most}", shown.words.len());
    let card = serde_json::to_string(&up.card).unwrap();
    let carries = serde_json::json!({ "card": card, "face": "" }).to_string();
    let says = serde_json::json!({ "at": u32::MAX, "wake": "A".repeat(most) }).to_string();
    let both = carries.len() + says.len();
    assert!(both <= 4096, "{both}");
}
