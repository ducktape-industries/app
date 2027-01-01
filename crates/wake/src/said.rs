//! What a push says on this device, spelled for its shell: the notice, the ring or the end of either,
//! its name in the OS's list, and its words, which are its network's. The app's own say only what this device
//! could not open or read, and that a notice was taken back.
use abi::ProgramId;
use ducktape_locale::{Phrase, Tongue, Words};
use notifications_role::{Object, Said, Sealed, Source};
use push_role::Says;
use sealed_notice::Opened;
use serde::Serialize;

use crate::read::Untold;
use crate::{Network, pictures};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A notice, its words read.
    Notice,
    /// A ring, until its end is heard.
    Ring,
    /// What `id` names is over: it leaves the OS's list. A shell that has to show something for each
    /// push shows these words, without a sound.
    Over,
    /// A notice came and its words could not be read.
    #[default]
    Unread,
}

/// Why a notice stands here without its words. Each reason has a sentence of its own, so that what a person sees, or
/// tells of later, says what went wrong.
pub(crate) enum Wordless {
    /// Its letter had no words, and its network was not asked yet or is being asked.
    Awaited,
    /// Its network was asked, and nothing came back.
    Unanswered,
    /// Its network was asked, and what came back gave no words, for this reason.
    Ungiven(Phrase),
    /// It came in a shape this app does not know.
    Unknown,
}

impl From<Untold> for Wordless {
    fn from(untold: Untold) -> Self {
        match untold {
            Untold::Unread => Wordless::Unknown,
            untold if untold.unanswered() => Wordless::Unanswered,
            untold => Wordless::Ungiven(untold.said()),
        }
    }
}

/// How this device says what a network sent: the language it speaks, and the name it tells that network
/// apart by, none where it knows no other.
pub(crate) struct Voice {
    pub(crate) tongue: Tongue,
    pub(crate) called: Option<String>,
}

impl Voice {
    fn names<'a>(&'a self, network: &'a Network) -> &'a str {
        self.called.as_deref().unwrap_or(&network.network)
    }
}

/// Every field is handed on as a string, empty where there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Woken {
    pub kind: Kind,
    /// `<chain>/<number>`: what the OS's list knows it by, and what its end names.
    pub id: String,
    pub chain: String,
    pub program: String,
    /// What it is about, and the place it was said in, each as the app's own list names it.
    pub tag: String,
    pub group: String,
    pub title: Words,
    pub body: Words,
    pub link: String,
    pub by: String,
    pub room: String,
    pub text: String,
    pub picture: String,
    pub answers: String,
    /// The network it came from, for the shell to say on a line of its own. Empty where the device knows no
    /// other network, and where the title is the network's name.
    pub network: String,
    /// Nobody said it, so it is its network's own. Not where somebody did whom `by` has no account for, such as who
    /// wrote a mail, nor of a ring. For Rust alone: a shell reads it as [`crate::Message::logo`].
    #[serde(skip)]
    pub nobody_said_it: bool,
}

fn about(program: &str, object: &Object) -> String {
    format!("{program}/{}/{}", object.kind(), object.id())
}

impl Woken {
    fn at(network: &Network, change: u64, kind: Kind, voice: &Voice) -> Self {
        Woken {
            kind,
            id: format!("{}/{change}", network.chain),
            chain: network.chain.clone(),
            title: Words::as_is(voice.names(network).to_owned()),
            ..Self::default()
        }
    }

    fn of_no_network(body: Words) -> Self {
        Woken {
            id: "unread".into(),
            title: Words::as_is("Ducktape"),
            body,
            ..Self::default()
        }
    }

    /// One that nothing this device keeps opens.
    pub(crate) fn from_no_network(tongue: Tongue) -> Self {
        Self::of_no_network(say!(tongue, notice_came_that_this_device))
    }

    /// One that came while what this device keeps could not be read, as before a phone's first unlock.
    pub(crate) fn from_a_locked_device(tongue: Tongue) -> Self {
        Self::of_no_network(say!(tongue, notice_came_but_keys_kept))
    }

    pub(crate) fn unread(
        network: &Network,
        change: Option<u64>,
        why: Wordless,
        voice: &Voice,
    ) -> Self {
        let body = match why {
            Wordless::Awaited => say!(voice.tongue, something_new_but_it_came),
            Wordless::Unanswered => say!(voice.tongue, something_new_but_this_device),
            Wordless::Ungiven(why) => say!(voice.tongue, something_new_but_its_words, why),
            Wordless::Unknown => say!(voice.tongue, something_new_in_form_this),
        };
        let id = match change {
            Some(change) => format!("{}/{change}", network.chain),
            None => format!("{}/unread", network.chain),
        };
        Woken {
            id,
            body,
            nobody_said_it: true,
            ..Self::at(network, 0, Kind::Unread, voice)
        }
    }

    /// Who rings, else what the program that rings says of it, else the network it rings on.
    pub(crate) fn ring(
        network: &Network,
        change: u64,
        by: Option<&str>,
        says: Option<&Says>,
        voice: &Voice,
    ) -> Self {
        let ring = Self::at(network, change, Kind::Ring, voice);
        let words = says.and_then(|says| says.words.read());
        let title = by.map(str::to_owned).or(words.map(|words| words.title));
        match title {
            Some(title) => Woken {
                title: Words::as_is(title),
                network: voice.called.clone().unwrap_or_default(),
                ..ring
            },
            None => ring,
        }
    }

    pub(crate) fn over(network: &Network, added: u64, voice: &Voice) -> Self {
        Woken {
            body: say!(voice.tongue, notice_was_taken_back),
            nobody_said_it: true,
            ..Self::at(network, added, Kind::Over, voice)
        }
    }

    /// What was said sealed in the words `opened` has, where something here opened it.
    pub(crate) fn worded(
        network: &Network,
        change: u64,
        says: Option<&Says>,
        opened: Option<Opened>,
        voice: &Voice,
    ) -> Self {
        let Some(says) = says else {
            return Self::over(network, change, voice);
        };
        let nobody_said_it = says.said.is_none() && says.by.is_none();
        let (Some(notice), Some(mut words)) = (says.notice.read(), says.words.read()) else {
            return Self {
                nobody_said_it,
                ..Self::unread(network, Some(change), Wordless::Unknown, voice)
            };
        };
        let mut said = says.said.as_ref().and_then(|(_, said)| said.read());
        if let (Some(said), Some(Opened { by, text })) = (&mut said, opened) {
            words = words.opened(&said.text, by, &text);
            said.text = text;
        }
        let plain = Woken {
            network: voice.called.clone().unwrap_or_default(),
            nobody_said_it,
            ..Self::at(network, change, Kind::Notice, voice)
        };
        let worded = plain.with(network, &notice.change.source, &words);
        match said {
            Some(said) => worded.drawn(said),
            None => worded,
        }
    }

    fn drawn(self, said: Said) -> Self {
        let by = said.by.map(|account| account.to_string());
        let picture = said.picture.map(|sent| pictures::spelled(&sent.chunks));
        let answers = said.answer.map(|_| "yes".to_owned());
        Woken {
            room: said.room.unwrap_or_default(),
            text: said.text,
            picture: picture.unwrap_or_default(),
            answers: answers.unwrap_or_default(),
            by: by.unwrap_or_default(),
            ..self
        }
    }

    fn with(self, network: &Network, source: &Source, words: &notifications_role::Words) -> Self {
        let program = program(source, words);
        let filed = words.filed.as_ref();
        let place = filed.and_then(|filed| filed.conversation.as_deref());
        Woken {
            program: program.to_string(),
            tag: about(program.as_str(), &source.object),
            group: place.map_or_else(String::new, |place| format!("{program}/{place}")),
            title: Words::as_is(words.title.clone()),
            body: Words::as_is(words.body.clone()),
            link: leads(network, source, words),
            ..self
        }
    }
}

/// What a notice carries sealed, the account that said it, where one did, and as what.
pub(crate) fn sealed(says: &Says) -> Option<(Sealed, Option<u64>, String)> {
    let notice = says.notice.read()?;
    let said = says.said.as_ref()?.1.read()?;
    let item = notice.change.source.object.id().to_owned();
    Some((said.sealed.0?, said.by, item))
}

/// The program a notice is filed under, and with none said the one it came from.
fn program<'a>(source: &'a Source, words: &'a notifications_role::Words) -> &'a ProgramId {
    let filed = words.filed.as_ref();
    filed.map_or(&source.program, |filed| &filed.program)
}

/// What a notice opens: the link its program gave it, and with none that program.
pub(crate) fn leads(
    network: &Network,
    source: &Source,
    words: &notifications_role::Words,
) -> String {
    let own = linked(&network.chain, words.link.as_deref());
    if !own.is_empty() {
        return own;
    }
    ducklink::mint(&network.chain, program(source, words).as_str(), &[]).unwrap_or_default()
}

pub(crate) fn linked(chain: &str, path: Option<&str>) -> String {
    path.and_then(|path| ducklink::on_chain(chain, path))
        .unwrap_or_default()
}
