//! Notices the push server carried here marked to open on this device: each goes to its program's
//! notifier here (`notify.opening`), whose words for it (`notify.opened`) are what its banner says.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use tokio::sync::mpsc;

use super::super::View;
use super::super::kernel::spawn_host_subscription;
use super::super::wire::methods::{self, NoticeWorded, Notification, refusal};
use super::{attend, center};
use crate::push::Carried;

type Notifier = (String, String);

/// A carried notice handed to a notifier, by what its words come back under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Asked {
    chain: String,
    program: String,
    tag: String,
    link: String,
}

/// What becomes of a carried notice handed here.
#[derive(Debug, PartialEq, Eq)]
enum Handed {
    /// Raise it as it came.
    Raise(Carried),
    /// Its notifier here words it first.
    Asked,
}

/// The notifiers here that open carried notices, and the notices each was asked to word.
#[derive(Default)]
struct Openings {
    openers: HashMap<Notifier, (u64, mpsc::UnboundedSender<Notification>)>,
    asked: HashMap<Asked, (u64, Carried)>,
    serial: u64,
}

impl Openings {
    fn open(&mut self, notifier: Notifier, opener: mpsc::UnboundedSender<Notification>) -> u64 {
        self.serial += 1;
        self.openers.insert(notifier, (self.serial, opener));
        self.serial
    }

    fn hand(&mut self, chain: &str, carried: Carried) -> Handed {
        if !carried.opens_on_device {
            return Handed::Raise(carried);
        }
        let notifier = (chain.to_owned(), carried.program.clone());
        let tag = program_tag(&carried);
        let asking = Notification {
            title: center::program_title(&carried.title, chain).to_owned(),
            body: carried.body.clone(),
            tag: tag.clone(),
            link: carried.link.clone(),
            ..Notification::default()
        };
        let sent = (self.openers.get(&notifier))
            .and_then(|(serial, opener)| opener.send(asking).is_ok().then_some(*serial));
        let Some(serial) = sent else {
            return Handed::Raise(carried);
        };
        let asked = Asked {
            chain: notifier.0,
            program: notifier.1,
            tag,
            link: carried.link.clone(),
        };
        self.asked.insert(asked, (serial, carried));
        Handed::Asked
    }

    fn opened(&mut self, chain: &str, program: &str, worded: NoticeWorded) -> Option<Carried> {
        let asked = Asked {
            chain: chain.to_owned(),
            program: program.to_owned(),
            tag: worded.tag,
            link: worded.link,
        };
        let (_, carried) = self.asked.remove(&asked)?;
        Some(match worded.notice {
            Some(notice) => Carried {
                title: center::headline(&notice.title, chain),
                body: notice.body,
                opens_on_device: false,
                ..carried
            },
            None => carried,
        })
    }

    fn gone(&mut self, notifier: &Notifier, serial: u64) -> Vec<Carried> {
        let still_this_one = (self.openers.get(notifier)).is_some_and(|(held, _)| *held == serial);
        if still_this_one {
            self.openers.remove(notifier);
        }
        let theirs: Vec<Asked> = (self.asked.iter())
            .filter(|(asked, (by, _))| *by == serial && asked.chain == notifier.0)
            .map(|(asked, _)| asked.clone())
            .collect();
        (theirs.iter())
            .filter_map(|asked| self.asked.remove(asked))
            .map(|(_, carried)| carried)
            .collect()
    }
}

fn program_tag(carried: &Carried) -> String {
    let prefix = format!("{}/", carried.program);
    let tag = carried.tag.strip_prefix(&prefix);
    tag.unwrap_or(&carried.tag).to_owned()
}

fn openings() -> MutexGuard<'static, Openings> {
    static OPENINGS: OnceLock<Mutex<Openings>> = OnceLock::new();
    let openings = OPENINGS.get_or_init(Mutex::default);
    openings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn hand(chain: &str, carried: Carried) -> Option<Carried> {
    match openings().hand(chain, carried) {
        Handed::Raise(carried) => Some(carried),
        Handed::Asked => None,
    }
}

/// A notifier's `notify.opening`, open until it drops it or ends.
struct Opener {
    notifier: Notifier,
    serial: u64,
}

impl Drop for Opener {
    fn drop(&mut self) {
        let unworded = openings().gone(&self.notifier, self.serial);
        for carried in unworded {
            attend::raise(&self.notifier.0, carried);
        }
    }
}

pub(super) fn opening(view: &mut View, id: u64) {
    if view.recipient.is_some() {
        let carried_elsewhere = "a recipient's notifier is carried no notice to open";
        return view.refuse(id, refusal::UNKNOWN_REQUEST, carried_elsewhere);
    }
    let notifier = (view.connection.chain.clone(), view.program.to_owned());
    let (opener, mut asking) = mpsc::unbounded_channel();
    let serial = openings().open(notifier.clone(), opener);
    spawn_host_subscription(view, id, move |mut items| async move {
        let _open = Opener { notifier, serial };
        while let Some(notification) = asking.recv().await {
            if !items.send(Ok(methods::encode(&notification))).await {
                break;
            }
        }
    });
}

pub(super) fn opened(view: &mut View, id: u64, payload: &[u8]) {
    let worded = match methods::decode::<NoticeWorded>(payload) {
        Ok(worded) => worded,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let chain = view.connection.chain.clone();
    let carried = openings().opened(&chain, view.program, worded);
    view.reply(id, Ok(methods::encode(&())));
    if let Some(carried) = carried {
        attend::raise(&chain, carried);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sealed() -> Carried {
        Carried {
            title: "bo (net)".into(),
            body: "🔒 Sealed message".into(),
            tag: "chat/@bo".into(),
            program: "chat".into(),
            link: "duck://net-1/chat/dm-7-8/3".into(),
            opens_on_device: true,
            ..Carried::default()
        }
    }

    fn notifier() -> Notifier {
        ("net#1".into(), "chat".into())
    }

    #[test]
    fn a_marked_notice_is_worded_by_its_notifier_here_before_it_is_raised() {
        let mut openings = Openings::default();
        let (opener, mut asking) = mpsc::unbounded_channel();
        openings.open(notifier(), opener);
        assert_eq!(openings.hand("net#1", sealed()), Handed::Asked);
        let asked = asking.try_recv().expect("the notifier is asked");
        assert_eq!(asked.tag, "@bo");
        assert_eq!(asked.title, "bo");
        let worded = NoticeWorded {
            tag: asked.tag,
            link: asked.link,
            notice: Some(Notification {
                title: asked.title,
                body: "see you at six".into(),
                ..Notification::default()
            }),
        };
        let raised = openings
            .opened("net#1", "chat", worded)
            .expect("it was asked");
        assert_eq!(raised.body, "see you at six");
        assert_eq!(raised.title, "bo (net)");
        assert!(!raised.opens_on_device);
        assert_eq!(raised.tag, "chat/@bo");
    }

    #[test]
    fn a_notice_its_notifier_leaves_unworded_is_raised_as_it_came() {
        let mut openings = Openings::default();
        let (opener, _asking) = mpsc::unbounded_channel();
        openings.open(notifier(), opener);
        assert_eq!(openings.hand("net#1", sealed()), Handed::Asked);
        let unworded = NoticeWorded {
            tag: "@bo".into(),
            link: sealed().link,
            notice: None,
        };
        assert_eq!(openings.opened("net#1", "chat", unworded), Some(sealed()));
    }

    #[test]
    fn with_no_notifier_here_to_open_it_a_marked_notice_is_raised_as_it_came() {
        let mut openings = Openings::default();
        assert_eq!(openings.hand("net#1", sealed()), Handed::Raise(sealed()));
        let unmarked = Carried {
            opens_on_device: false,
            ..sealed()
        };
        let (opener, _asking) = mpsc::unbounded_channel();
        openings.open(notifier(), opener);
        assert_eq!(
            openings.hand("net#1", unmarked.clone()),
            Handed::Raise(unmarked)
        );
    }

    #[test]
    fn a_notifier_that_ends_leaves_what_it_was_asked_raised_as_it_came() {
        let mut openings = Openings::default();
        let (first, _first_asking) = mpsc::unbounded_channel();
        let ended = openings.open(notifier(), first);
        assert_eq!(openings.hand("net#1", sealed()), Handed::Asked);
        let (second, _second_asking) = mpsc::unbounded_channel();
        let started = openings.open(notifier(), second);
        let later = Carried {
            link: "duck://net-1/chat/dm-7-8/4".into(),
            ..sealed()
        };
        assert_eq!(openings.hand("net#1", later.clone()), Handed::Asked);
        assert_eq!(openings.gone(&notifier(), ended), vec![sealed()]);
        assert!(openings.openers.contains_key(&notifier()));
        assert_eq!(openings.gone(&notifier(), started), vec![later]);
        assert!(openings.openers.is_empty());
    }
}
