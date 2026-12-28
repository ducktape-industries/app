//! What a push says on this device, spelled for its shell: the notice, the ring or the end of either,
//! its name in the OS's list, and its words, which are its network's. The app's own say only what this device
//! could not open or read, and that a notice was taken back.
use ducktape_locale::{Tongue, Words};
use notifications_contract::{Object, Said, Sealed, Source};
use push_contract::Says;
use serde::Serialize;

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

    pub(crate) fn from_no_network(tongue: Tongue) -> Self {
        Woken {
            id: "unread".into(),
            title: Words::as_is("Ducktape"),
            body: tongue.says(
                "A notice came that this device could not open. Open Ducktape to see it.",
                "이 기기에서 열지 못한 알림이 왔습니다. Ducktape를 열어 확인하세요.",
            ),
            ..Self::default()
        }
    }

    pub(crate) fn unread(network: &Network, change: Option<u64>, voice: &Voice) -> Self {
        let body = voice.tongue.says(
            "A new notice. Open Ducktape to read it.",
            "새 알림이 왔습니다. Ducktape를 열어 확인하세요.",
        );
        let id = match change {
            Some(change) => format!("{}/{change}", network.chain),
            None => format!("{}/unread", network.chain),
        };
        Woken {
            id,
            body,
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
            body: voice
                .tongue
                .says("A notice was taken back.", "알림 하나가 취소되었습니다."),
            ..Self::at(network, added, Kind::Over, voice)
        }
    }

    pub(crate) fn worded(
        network: &Network,
        change: u64,
        says: Option<&Says>,
        voice: &Voice,
    ) -> Self {
        let Some(says) = says else {
            return Self::over(network, change, voice);
        };
        let (Some(notice), Some(words)) = (says.notice.read(), says.words.read()) else {
            return Self::unread(network, Some(change), voice);
        };
        let said = says.said.as_ref().and_then(|(_, said)| said.read());
        let plain = Woken {
            network: voice.called.clone().unwrap_or_default(),
            ..Self::at(network, change, Kind::Notice, voice)
        };
        let worded = plain.with(network, &notice.change.source, &words);
        match said {
            Some(said) => worded.drawn(said),
            None => worded,
        }
    }

    /// `words` in the place of the text its network gave, which only said that something came.
    pub(crate) fn opened(self, words: String) -> Self {
        let line = words.lines().next().unwrap_or_default();
        let body = match self.body.as_str().strip_suffix(self.text.as_str()) {
            Some(before) => format!("{before}{line}"),
            None => line.to_owned(),
        };
        Woken {
            body: Words::as_is(body),
            text: words,
            ..self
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

    fn with(
        self,
        network: &Network,
        source: &Source,
        words: &notifications_contract::Words,
    ) -> Self {
        let filed = words.filed.as_ref();
        let program = filed.map_or(&source.program, |filed| &filed.program);
        let place = filed.and_then(|filed| filed.conversation.as_deref());
        Woken {
            program: program.to_string(),
            tag: about(program.as_str(), &source.object),
            group: place.map_or_else(String::new, |place| format!("{program}/{place}")),
            title: Words::as_is(words.title.clone()),
            body: Words::as_is(words.body.clone()),
            link: linked(network, words.link.as_deref()),
            ..self
        }
    }
}

/// What a notice carries sealed, who said it and as what.
pub(crate) fn sealed(says: &Says) -> Option<(Sealed, u64, String)> {
    let notice = says.notice.read()?;
    let said = says.said.as_ref()?.1.read()?;
    let item = notice.change.source.object.id().to_owned();
    Some((said.sealed.0?, said.by?, item))
}

pub(crate) fn linked(network: &Network, path: Option<&str>) -> String {
    path.and_then(|path| ducklink::on_chain(&network.chain, path))
        .unwrap_or_default()
}
