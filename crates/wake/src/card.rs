//! A card of a lock screen, showing how far along one thing of a network is: all the OS keeps with it, which is all
//! this device knows of it, and the look its program gives each move the network's sender makes. It is drawn on a
//! locked phone with the one seed it carries, so nothing here asks for an item or a network.
use std::collections::BTreeMap;
use std::path::Path;

use abi::open::Later;
use ducktape_locale::Tongue;
use noded_client::hex::hex_decode;
use serde::{Deserialize, Serialize};
use store::progress::{Progress, ProgressAsk, StageMark};

use crate::panels::Faces;
use crate::pieces::{Drawer, Look, drawn as looks, moving};
use crate::said::linked;
use crate::{Face, Network, Own, panels, read};

const FIRST: usize = 700;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub chain: String,
    pub address: String,
    pub asks: [u8; 2],
    pub seed: String,
    pub title: String,
    pub stages: Vec<String>,
    #[serde(default)]
    pub who: Option<Doer>,
    /// The language the app spoke as it was put up, by its tag.
    #[serde(default)]
    pub tongue: String,
    #[serde(default)]
    pub highlight: Option<Own>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doer {
    pub account: u64,
    pub name: String,
    pub agent: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Drawn {
    pub link: String,
    /// By the frame each is for. The picture of a face stands with the card and not here.
    pub drawn: BTreeMap<String, Look>,
    pub highlight: Option<Own>,
}

impl Card {
    pub fn of(
        (chain, address): (&str, &str),
        asks: ProgressAsk,
        seed: String,
        progress: &Progress,
        who: Option<Doer>,
        tongue: Tongue,
        highlight: Option<Own>,
    ) -> Card {
        let mut first = progress.clone();
        first.line.clear();
        let first = first.within(FIRST, false);
        Card {
            chain: chain.to_owned(),
            address: address.to_owned(),
            asks: [asks.query, asks.reply],
            seed,
            title: first.title,
            stages: first.stages.into_iter().map(|stage| stage.name).collect(),
            who,
            tongue: tongue.language().to_owned(),
            highlight,
        }
    }

    pub fn asks(&self) -> ProgressAsk {
        let [query, reply] = self.asks;
        ProgressAsk { query, reply }
    }

    pub fn seed(&self) -> Option<[u8; 32]> {
        hex_decode(&self.seed).ok()?.try_into().ok()
    }

    fn said(&self, words: &str) -> Option<Progress> {
        push_contract::words(self.seed()?, &push_contract::uncarried(words)?)
    }

    fn first(&self, at: u32) -> Progress {
        let stages = self.stages.iter().map(|name| StageMark {
            name: name.clone(),
            icon: None,
            color: None,
        });
        Progress {
            title: self.title.clone(),
            who: self.who.as_ref().map(|who| who.account),
            line: String::new(),
            stages: stages.collect(),
            at,
            running: None,
            over: None,
            drawn: Later(None),
        }
    }
}

pub fn drawn(card: &str, at: u32, words: &str) -> Option<Drawn> {
    let card: Card = serde_json::from_str(card).ok()?;
    let progress = card.said(words).unwrap_or_else(|| card.first(at));
    let program = ducklink::parts(&card.address).map(|(program, _)| program);
    let who = card.who.as_ref();
    let who = who.filter(|who| Some(who.account) == progress.who);
    let sketches = moving(&progress, who.map(|who| who.name.as_str()));
    let faces = card.who.iter().map(|who| {
        let face = Face {
            name: who.name.clone(),
            picture: String::new(),
            agent: who.agent,
        };
        (who.account, face)
    });
    let by = Drawer {
        chain: &card.chain,
        program: &program.unwrap_or_default(),
        tongue: Tongue::among([&card.tongue]),
        faces: &Faces::from_iter(faces),
        pictures: &BTreeMap::new(),
    };
    Some(Drawn {
        link: linked(&card.chain, Some(&card.address)),
        drawn: looks(sketches, &by),
        highlight: card.highlight,
    })
}

pub async fn face(network: &Network, account: u64, folder: &Path) -> Option<Face> {
    let client = read::client(network);
    let who = read::who(&client, network, account).await?;
    Some(panels::face(&client, folder, who).await)
}

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    reason = "a test fails where one of these is none"
)]
mod tests {
    use super::*;
    use crate::Piece;
    use abi::open::Open;
    use noded_client::hex::hex_encode;
    use store::drawn::{PanelDrawn, PanelFrame, PanelPiece, PanelStyle, PanelTongue};

    const SEED: [u8; 32] = [7; 32];
    const DRAWN_IN: Own = Own { light: 1, dark: 2 };
    const ASKS: ProgressAsk = ProgressAsk {
        query: 33,
        reply: 25,
    };

    fn in_korean(text: &str) -> Vec<PanelTongue> {
        vec![PanelTongue {
            tag: "ko".into(),
            text: text.into(),
        }]
    }

    fn progress(at: u32) -> Progress {
        let stage = |name: &str, icon: Option<&str>, color| StageMark {
            name: name.into(),
            icon: icon.map(str::to_owned),
            color,
        };
        Progress {
            title: "출시 노트 쓰기".into(),
            who: Some(21),
            line: "그림을 붙입니다".into(),
            stages: vec![
                stage("읽기", None, None),
                stage("그림", Some("🎨"), Some([0x6d, 0x3f, 0x0a])),
            ],
            at,
            running: None,
            over: None,
            drawn: Later(None),
        }
    }

    fn kept(progress: &Progress) -> String {
        let doer = Doer {
            account: 21,
            name: "tech".into(),
            agent: true,
        };
        let of = ("net#00000001", "@org/task/7");
        let card = Card::of(
            of,
            ASKS,
            hex_encode(&SEED),
            progress,
            Some(doer),
            Tongue::brought("ko"),
            Some(DRAWN_IN),
        );
        assert_eq!((card.asks(), card.seed()), (ASKS, Some(SEED)));
        serde_json::to_string(&card).unwrap()
    }

    fn sealed(words: &[u8], seed: [u8; 32]) -> String {
        let seeds = delivery::Seeds {
            ephemeral: [1; 32],
            file_key: [2; 16],
            nonce: [3; 16],
        };
        let own = delivery::Pending::from_seed(seed).recipient();
        push_contract::carried(&delivery::seal(own, &seeds, words).unwrap())
    }

    fn said(progress: &Progress) -> String {
        sealed(&abi::encode(&Open::of(progress)), SEED)
    }

    /// The words of the look `now` has for `frame`, one after another, and the faces.
    fn says(now: &Drawn, frame: &str) -> Vec<String> {
        fn read(piece: &Piece, said: &mut Vec<String>) {
            match piece {
                Piece::Group { of, .. } => of.iter().for_each(|piece| read(piece, said)),
                Piece::Words { text, .. } => said.push(text.clone()),
                Piece::Face { who, .. } => said.push(format!("@{}", who.name)),
                Piece::Time { at, how, .. } => said.push(format!("{how} {at}")),
                _ => {}
            }
        }
        let mut said = Vec::new();
        if let Some(look) = now.drawn.get(frame) {
            read(&look.piece, &mut said);
        }
        said
    }

    #[test]
    fn a_card_draws_what_its_program_drew_and_as_usual_for_one_that_drew_nothing() {
        let card = kept(&progress(0));
        let now = drawn(&card, 0, &said(&progress(1))).unwrap();
        let usual = [
            "@tech",
            "출시 노트 쓰기",
            "그림을 붙입니다",
            "2/2",
            "읽기",
            "🎨 그림",
        ];
        assert_eq!(says(&now, "card"), usual);
        assert_eq!(says(&now, "sign"), ["🎨"]);
        assert_eq!(says(&now, "tail"), ["2/2"]);
        assert_eq!(now.highlight, Some(DRAWN_IN));
        let link = ducklink::on_chain("net#00000001", "@org/task/7").unwrap();
        assert_eq!(now.link, link);

        let own = PanelPiece::said("Being drawn", in_korean("그리는 중"), PanelStyle::sized(14));
        let own = Progress {
            drawn: Later(Some(vec![PanelDrawn::of(PanelFrame::Card, own)])),
            ..progress(1)
        };
        let now = drawn(&card, 0, &said(&own.within(900, true))).unwrap();
        assert_eq!(says(&now, "card"), ["그리는 중"]);
        assert_eq!(says(&now, "sign"), ["🎨"]);
        assert_eq!(says(&now, "tail"), ["2/2"]);
    }

    #[test]
    fn a_face_is_drawn_for_its_own_account_alone() {
        let another = Progress {
            who: Some(5),
            ..progress(1)
        };
        let now = drawn(&kept(&progress(0)), 1, &said(&another)).unwrap();
        assert!(!says(&now, "card").contains(&"@tech".to_owned()));
    }

    #[test]
    fn words_that_do_not_open_leave_the_stage_said_in_the_clear() {
        let card = kept(&progress(0));
        let another_s = sealed(&abi::encode(&Open::of(&progress(1))), [8; 32]);
        let grown = sealed(&abi::encode(&Open::<Progress>::carried(vec![9])), SEED);
        for words in ["", "not base64!", &another_s, &grown] {
            let now = drawn(&card, 1, words).unwrap();
            let still = ["@tech", "출시 노트 쓰기", "2/2", "읽기", "그림"];
            assert_eq!(says(&now, "card"), still);
        }
        assert!(drawn("{}", 1, "").is_none());
    }

    #[test]
    fn a_long_thing_is_cut_to_what_an_os_keeps_of_a_card() {
        let long = Progress {
            title: "긴 제목 ".repeat(400),
            ..progress(0)
        };
        assert!(kept(&long).len() < 1200);
    }
}
