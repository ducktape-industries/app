//! A push as this phone's launchers hear it: what it says, a ring it brought followed by its name until
//! it is over, answered or left, and what a person typed on a notice or pressed on a widget sent. The
//! launchers keep nothing of a ring but that name (`Woken::id`).
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use ducktape_host::locale::Phrase;
use futures::executor::block_on;
use wake::{Items, Kind, Woken};

/// The rings followed now, each let go as its end here is dropped.
static FOLLOWED: Mutex<BTreeMap<String, tokio::sync::oneshot::Sender<()>>> =
    Mutex::new(BTreeMap::new());

/// What leaves each ring answered here.
static LEAVES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn waited<T>(work: impl Future<Output = T>) -> std::io::Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(runtime.block_on(work))
}

/// What a push says, no network asked; `languages` as `wake::opened` takes them.
pub(crate) fn opened(items: &dyn Items, carried: &str, languages: &str) -> Woken {
    named_here(block_on(wake::opened(items, carried, languages)))
}

/// The end a push handed to the app says; none where it ends nothing.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn ended(items: &dyn Items, carried: &str) -> Option<Woken> {
    block_on(wake::over(items, carried)).map(named_here)
}

/// The end of a notice this phone bannered itself names that banner too.
fn named_here(mut woken: Woken) -> Woken {
    if woken.kind == Kind::Over {
        woken.tag = crate::os::over(&woken.id).unwrap_or_default();
    }
    woken
}

/// The ring `id` rings here now: waits until its network says it is over. False once it is `settled`
/// here, or where that network cannot be followed, so its end comes as a push.
pub(crate) fn over(items: &dyn Items, id: &str) -> bool {
    crate::os::rings(id);
    let Some((network, ring)) = block_on(wake::item_of(items, id)) else {
        return false;
    };
    let (rings, mut settled) = tokio::sync::oneshot::channel::<()>();
    followed().insert(id.to_owned(), rings);
    let heard = waited(async {
        tokio::select! {
            over = wake::ended(&network, ring) => Some(over),
            _ = &mut settled => None,
        }
    });
    match heard {
        Ok(Some(over)) => {
            followed().remove(id);
            if over {
                crate::os::over(id);
            }
            over
        }
        Ok(None) => false,
        Err(error) => {
            tracing::error!(target: "ducktape::phone", %error, "a ring was not followed");
            false
        }
    }
}

/// The ring `id` rings here no more: nothing waits for its end.
#[cfg(target_os = "ios")]
pub(crate) fn settled(id: &str) {
    followed().remove(id);
}

/// The link that answers the ring `id`, the one that leaves it kept for `left`.
pub(crate) fn answered(items: &dyn Items, id: &str) -> Result<String, Phrase> {
    let (network, ring) =
        block_on(wake::item_of(items, id)).ok_or(phrase!(this_phone_no_longer_knows))?;
    let links = waited(wake::links(&network, ring))
        .map_err(|error| phrase!(this_phone_could_not_ask, error))??;
    if links.answer.is_empty() {
        return Err(phrase!(network_gave_call_no_link));
    }
    leaves().insert(id.to_owned(), links.leave);
    Ok(links.answer)
}

/// What the notice `id` opens, one whose words could not be read here as it came; where its push had no
/// handler to name it, the one its `letter` tells.
pub(crate) fn leads(items: &dyn Items, id: &str, letter: &str) -> Result<String, Phrase> {
    let read = match id {
        "" => opened(items, letter, ""),
        id => Woken {
            id: id.to_owned(),
            ..Woken::default()
        },
    };
    if !read.link.is_empty() {
        return Ok(read.link);
    }
    let asked = waited(wake::leads(items, &read.id));
    asked.map_err(|error| phrase!(this_phone_could_not_ask, error))?
}

/// The link that leaves the ring `id`, answered here; none where its program gave none. Only iOS has a
/// call screen of its own to hang up on.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn left(id: &str) -> Option<String> {
    leaves().remove(id).filter(|link| !link.is_empty())
}

/// What a launcher shows where what a person typed on a notice or pressed on a widget was not sent: that, and why.
#[cfg(any(target_os = "ios", test))]
#[derive(serde::Serialize)]
pub(crate) struct Unsent {
    pub title: String,
    pub why: String,
}

/// Sends the words `typed` on the notice `id`.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn sent(items: &dyn Items, id: &str, typed: &str, languages: &str) -> Option<Unsent> {
    let title = phrase!(your_reply_was_not_sent);
    unsent(items, push::answer(items, id, typed), title, languages)
}

/// Sends what one press on a widget does: `op` (hex) to `program` of the network `chain`.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn pressed(
    items: &dyn Items,
    (chain, program, op): (&str, &str, &str),
    languages: &str,
) -> Option<Unsent> {
    let title = phrase!(what_you_pressed_was_not);
    unsent(
        items,
        push::press(items, chain, program, op),
        title,
        languages,
    )
}

#[cfg(any(target_os = "ios", test))]
fn unsent(
    items: &dyn Items,
    sending: impl Future<Output = Result<(), Phrase>>,
    title: Phrase,
    languages: &str,
) -> Option<Unsent> {
    let why = block_on(rt::task::entered(sending)).err()?;
    let error = why.english();
    tracing::error!(target: "ducktape::phone", %error, "what a person sent with the app closed was not sent");
    let tongue = block_on(wake::tongue(items, languages));
    Some(Unsent {
        title: title.said(tongue).to_string(),
        why: why.said(tongue).to_string(),
    })
}

fn followed() -> std::sync::MutexGuard<'static, BTreeMap<String, tokio::sync::oneshot::Sender<()>>>
{
    FOLLOWED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn leaves() -> std::sync::MutexGuard<'static, BTreeMap<String, String>> {
    LEAVES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The ring `id` answered on this phone: its link opens once its network gave it. `failed` hears why
/// nothing opens.
#[cfg(target_os = "ios")]
pub(crate) fn answer(id: String, failed: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || match answered(&*crate::device::items(), &id) {
        Ok(link) => crate::os::link(link),
        Err(why) => {
            let error = why.english();
            tracing::error!(target: "ducktape::phone", id, %error, "an answered call did not open");
            crate::os::say(phrase!(call_did_not_open, why));
            failed();
        }
    });
}

/// A notice pressed before its words were read here, as `leads` names it: what it opens once its network
/// said it, or why nothing does.
#[cfg(target_os = "ios")]
pub(crate) fn opens(id: String, letter: String) {
    std::thread::spawn(move || {
        let why = match leads(&*crate::device::items(), &id, &letter) {
            Ok(link) => return crate::os::link(link),
            Err(why) => why,
        };
        let error = why.english();
        tracing::error!(target: "ducktape::phone", id, %error, "a pressed notice did not open");
        crate::os::say(phrase!(notice_did_not_open, why));
    });
}

/// `said`, a push no handler could read, read now: it takes the place of its first words once who said it is read too.
#[cfg(target_os = "ios")]
pub(crate) fn again(said: Woken) {
    std::thread::spawn(move || {
        let (items, folder) = (crate::device::items(), crate::os::ios::ffi::pictured());
        let told = wake::told_again(&*items, said, &folder);
        crate::os::show(&block_on(rt::task::entered(told)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Shelf(Mutex<HashMap<String, Vec<u8>>>);

    impl wake::Store for Shelf {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
            Ok(self.0.lock().unwrap().get(name).cloned())
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
            self.0.lock().unwrap().insert(name.into(), value.to_vec());
            Ok(())
        }
    }

    fn enrolled() -> wake::OneByOne<Shelf> {
        let items = wake::OneByOne::<Shelf>::default();
        let network = wake::Network {
            chain: "net#00000001".into(),
            network: "net".into(),
            url: "http://127.0.0.1:1".into(),
            account: 18,
            key: "03".repeat(32),
            keyring: "net".into(),
            generation: 7,
            letters: [19; 32],
            reader: [29; 32],
            sealed: None,
        };
        block_on(wake::keep(&items, "net#00000001", |_| network)).unwrap();
        items
    }

    fn carried(plain: &[u8]) -> String {
        let random = delivery::Seeds {
            ephemeral: [1; delivery::KEY],
            file_key: [2; delivery::FILE_KEY],
            nonce: [3; delivery::PAYLOAD_NONCE],
        };
        let to = delivery::Pending::from_seed([19; 32]).recipient();
        push_role::carried(&delivery::seal(to, &random, plain).unwrap())
    }

    fn letter(change: u64, what: push_role::What) -> String {
        let holder = push_role::Holder {
            network: b"net".to_vec(),
            account: 18,
            key: vec![3; 32],
            generation: 7,
        };
        let letter = push_role::Letter::Told(push_role::Told::new(holder, change, what));
        carried(&letter.written())
    }

    /// What the launchers read of a push: every field there, and text.
    fn handed(woken: Woken) -> serde_json::Value {
        let said = serde_json::to_value(&woken).unwrap();
        for name in [
            "kind", "id", "chain", "program", "tag", "group", "title", "body", "link", "by",
            "room", "text", "picture", "answers", "network",
        ] {
            assert!(said[name].is_string(), "{name} is not handed on");
        }
        said
    }

    #[test]
    fn a_launcher_hears_a_ring_its_end_and_a_push_that_does_not_read() {
        use push_role::What;
        let items = enrolled();
        let ring = handed(opened(
            &items,
            &letter(
                43,
                What::Ring {
                    by: Some("ada".to_owned()),
                },
            ),
            "ko-KR,en",
        ));
        assert_eq!(
            (&ring["kind"], &ring["title"]),
            (&"ring".into(), &"ada".into())
        );
        assert_eq!(ring["id"], "net#00000001/43");
        let end = handed(opened(&items, &letter(44, What::Over { added: 43 }), "en"));
        assert_eq!((&end["kind"], &end["id"]), (&"over".into(), &ring["id"]));
        let without_words = [
            (
                letter(43, What::Notice),
                "새 알림에 내용이 빠져 있고 워크스페이스에서도 아직 내용을 받지 못했습니다.",
            ),
            (
                carried(&[250, 1]),
                "현재 버전에서는 새 알림의 내용을 표시할 수 없습니다. Ducktape를 업데이트하세요.",
            ),
        ];
        for (unread, why) in without_words {
            let shown = handed(opened(&items, &unread, "ko-KR,en"));
            assert_eq!(
                (&shown["kind"], &shown["title"]),
                (&"unread".into(), &"net".into())
            );
            assert_eq!(shown["body"], why);
        }
        let nobodys = handed(opened(&items, "not a letter", "en"));
        assert_eq!(
            (&nobodys["kind"], &nobodys["chain"]),
            (&"unread".into(), &"".into())
        );
    }

    #[test]
    fn a_ring_no_network_answers_for_rings_on_and_does_not_open() {
        let items = enrolled();
        for id in ["net#00000001/43", "gone#00000002/43", "call"] {
            assert!(!over(&items, id));
            assert!(answered(&items, id).is_err());
            assert_eq!(left(id), None);
        }
    }

    #[test]
    fn a_pressed_notice_that_opens_nothing_says_why() {
        let items = enrolled();
        let why = |id: &str, letter: &str| {
            let why = leads(&items, id, letter).unwrap_err();
            why.english().to_string()
        };
        let unknown = "this device cannot tell which notice it was";
        let known = letter(43, push_role::What::Notice);
        for (id, letter) in [("net#00000001/43", ""), ("", known.as_str())] {
            assert_ne!(why(id, letter), unknown, "its network was not asked");
        }
        for id in ["net#00000001/unread", "gone#00000002/43", "unread"] {
            assert_eq!(why(id, &known), unknown);
        }
        assert_eq!(why("", "not a letter"), unknown);
    }

    #[test]
    fn words_typed_on_a_notice_whose_network_does_not_answer_are_said_to_be_unsent() {
        let items = enrolled();
        for id in ["net#00000001/43", "gone#00000002/43", "call"] {
            let unsent = sent(&items, id, "on my way", "ko-KR,en").unwrap();
            assert_eq!(unsent.title, "답장을 보내지 못했습니다");
            assert!(!unsent.why.is_empty());
        }
    }

    #[test]
    fn a_press_on_a_widget_whose_network_does_not_answer_is_said_to_be_unsent() {
        let items = enrolled();
        for chain in ["net#00000001", "gone#00000002"] {
            let unsent = pressed(&items, (chain, "org/work", "0701"), "ko-KR,en").unwrap();
            assert_eq!(unsent.title, "선택한 답변을 보내지 못했습니다");
            assert!(!unsent.why.is_empty());
        }
    }

    fn said(tag: &str, change: u64) -> ducktape_host::runtime::notify::Notice {
        ducktape_host::runtime::notify::Notice {
            chain: "net#00000001".into(),
            tag: tag.into(),
            change: Some(change),
            ..Default::default()
        }
    }

    #[test]
    fn a_notice_whose_push_came_while_the_app_was_behind_is_not_bannered_as_it_comes_back() {
        let items = enrolled();
        let raised = |change: u64| {
            crate::os::BANNERED.with(|bannered| bannered.borrow_mut().clear());
            let notice = said("org/talk/message/8", change);
            crate::os::posted(Some(&items), &notice, true, true, None);
            crate::os::BANNERED.with(|bannered| bannered.borrow().len())
        };
        let folder = tempfile::tempdir().unwrap();
        let push = letter(65, push_role::What::Notice);
        waited(wake::message(&items, &push, "en", folder.path(), &|_| {})).unwrap();
        assert_eq!(raised(65), 0, "told by its push and by the app");
        assert_eq!(raised(66), 1, "silent for a push that never came");
    }

    #[test]
    fn what_the_apps_own_banner_shows_is_read_wherever_that_tells_the_notice() {
        let items = enrolled();
        let folder = tempfile::tempdir().unwrap();
        let id = |change: u64| format!("net#00000001/{change}");
        let reads = |change: u64, front| crate::os::tells_itself(&items, &id(change), front);
        let comes = |change: u64| {
            let push = letter(change, push_role::What::Notice);
            waited(wake::message(&items, &push, "en", folder.path(), &|_| {})).unwrap();
        };
        let shows = |change: u64| crate::os::push_tells(&id(change), "org/talk", true);

        assert!(reads(70, true), "nothing told it");
        assert!(!reads(70, false), "behind, its push tells it");

        comes(71);
        assert!(!shows(71), "a push in front beside the app's banner");
        assert!(reads(71, true), "bannered with no face, for its push came");
        assert!(reads(71, false), "and as the app went behind");

        comes(72);
        assert!(!reads(72, true), "read for nothing: its push tells it");
        assert!(shows(72), "neither its push nor the app's banner tells it");
    }

    #[test]
    fn a_push_that_comes_once_the_person_left_takes_the_place_of_the_banner_that_told_it() {
        let items = enrolled();
        let notice = |change: u64| said(&format!("org/talk/message/{change}"), change);
        let banner = |change: u64| {
            let id = format!("net#00000001/{change}");
            block_on(wake::bannered(&items, &id))
        };
        for change in [67, 68] {
            crate::os::posted(Some(&items), &notice(change), true, true, None);
        }
        assert_eq!(banner(67), None, "taken down under the eyes of its person");
        let came = serde_json::json!({ "kind": "notice", "id": "net#00000001/68", "chain": "net#00000001" });
        assert!(!crate::os::os_notice(&came.to_string(), 5, true, false));
        crate::os::leaves(&items);
        assert_eq!(banner(67), Some(notice(67).os_id()), "it would ring again");
        assert_eq!(banner(68), None, "its push came in front");
        assert_eq!(banner(69), None, "nothing told it");
        crate::os::withdraw_notices("net#00000001", &[notice(67).tag]);
        crate::os::leaves(&items);
        assert!(banner(67).is_some(), "read here, it would ring again");
    }

    #[test]
    fn the_end_of_a_notice_bannered_here_names_the_banner() {
        let items = enrolled();
        let notice = said("org/talk/message/7", 61);
        crate::os::posted(None, &notice, true, true, None);
        let end = letter(62, push_role::What::Over { added: 61 });
        assert_eq!(ended(&items, &end).unwrap().tag, "org/talk/message/7");
        assert_eq!(opened(&items, &end, "en").tag, "");
        for ends_nothing in [carried(&[250, 1]), letter(63, push_role::What::Notice)] {
            assert_eq!(ended(&items, &ends_nothing), None);
        }
    }
}
