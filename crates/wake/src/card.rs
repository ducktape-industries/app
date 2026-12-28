//! A card of a lock screen, showing how far along one thing of a network is: all the OS keeps with it, which is all
//! this device knows of it, and what it draws of each move the network's sender makes. It is drawn on a locked phone
//! with the one seed it carries, so nothing here asks for an item or a network.
use std::path::Path;

use noded_client::hex::hex_decode;
use serde::{Deserialize, Serialize};
use store::progress::{Over, Progress, ProgressAsk, StageMark, Tone, share};

use crate::{Face, Network, panels, read};

const FIRST: usize = 700;
const READS_ON_BLACK: f32 = 0.175;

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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doer {
    pub account: u64,
    pub name: String,
    pub agent: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Drawn {
    pub title: String,
    pub line: String,
    pub who: Option<Doer>,
    pub stages: Vec<DrawnStage>,
    pub count: String,
    pub share: f32,
    pub color: String,
    pub lit: String,
    pub icon: String,
    pub since: Option<f64>,
    pub over: &'static str,
    pub link: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct DrawnStage {
    pub name: String,
    pub icon: String,
    pub reached: bool,
}

impl Card {
    pub fn of(
        (chain, address): (&str, &str),
        asks: ProgressAsk,
        seed: String,
        progress: &Progress,
        who: Option<Doer>,
    ) -> Card {
        let mut first = progress.clone();
        first.line.clear();
        let first = first.within(FIRST);
        Card {
            chain: chain.to_owned(),
            address: address.to_owned(),
            asks: [asks.query, asks.reply],
            seed,
            title: first.title,
            stages: first.stages.into_iter().map(|stage| stage.name).collect(),
            who,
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
        }
    }
}

pub fn drawn(card: &str, at: u32, words: &str) -> Option<Drawn> {
    let card: Card = serde_json::from_str(card).ok()?;
    let progress = card.said(words).unwrap_or_else(|| card.first(at));
    let who = card.who.filter(|who| Some(who.account) == progress.who);
    let link = ducklink::on_chain(&card.chain, &card.address).unwrap_or_default();
    Some(told(progress, who, link))
}

/// How far along a thing is, as a shell draws it.
pub(crate) fn told(progress: Progress, who: Option<Doer>, link: String) -> Drawn {
    let at = usize::try_from(progress.at).unwrap_or(usize::MAX);
    let count = match progress.over {
        None if progress.running.is_none() && !progress.stages.is_empty() => {
            let many = progress.stages.len();
            format!("{}/{many}", at.saturating_add(1).min(many))
        }
        _ => String::new(),
    };
    let under_way = progress.stages.get(at);
    let color = under_way.and_then(|stage| stage.color);
    let icon = under_way.and_then(|stage| stage.icon.clone());
    let stages = progress.stages.iter().enumerate();
    let stages = stages.map(|(place, stage)| DrawnStage {
        name: stage.name.clone(),
        icon: stage.icon.clone().unwrap_or_default(),
        reached: place <= at,
    });
    Drawn {
        who,
        stages: stages.collect(),
        count,
        share: share(progress.at, progress.stages.len()),
        color: color.map_or_else(String::new, hex),
        lit: color.map(lit).map_or_else(String::new, hex),
        icon: icon.unwrap_or_default(),
        since: progress.running.map(|since| since as f64 / 1000.),
        over: progress.over.as_ref().map_or("", ended),
        link,
        line: line(progress.line, progress.over),
        title: progress.title,
    }
}

fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("{red:02X}{green:02X}{blue:02X}")
}

fn lit(color: [u8; 3]) -> [u8; 3] {
    let linear = color.map(|part| (f32::from(part) / 255.).powf(2.2));
    let [red, green, blue] = linear;
    let luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    let lift = ((READS_ON_BLACK - luminance) / (1. - luminance)).max(0.);
    linear.map(|part| ((part + (1. - part) * lift).powf(1. / 2.2) * 255.).round() as u8)
}

fn line(said: String, over: Option<Over>) -> String {
    match over {
        Some(over) if said.is_empty() => over.word,
        _ => said,
    }
}

fn ended(over: &Over) -> &'static str {
    match over.tone {
        Tone::Quiet => "quiet",
        Tone::Good => "good",
        Tone::Warning => "warning",
        Tone::Danger => "danger",
    }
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
    use abi::open::Open;
    use noded_client::hex::hex_encode;

    const SEED: [u8; 32] = [7; 32];
    const ASKS: ProgressAsk = ProgressAsk {
        query: 33,
        reply: 25,
    };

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
        }
    }

    fn kept(progress: &Progress) -> String {
        let doer = Doer {
            account: 21,
            name: "tech".into(),
            agent: true,
        };
        let of = ("net#00000001", "@org/task/7");
        let card = Card::of(of, ASKS, hex_encode(&SEED), progress, Some(doer));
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

    #[test]
    fn a_card_draws_the_words_sealed_to_it() {
        let card = kept(&progress(0));
        let now = drawn(&card, 0, &said(&progress(1))).unwrap();
        assert_eq!(
            (now.title.as_str(), now.line.as_str()),
            ("출시 노트 쓰기", "그림을 붙입니다")
        );
        assert_eq!((now.count.as_str(), now.share), ("2/2", 0.75));
        assert_eq!((now.color.as_str(), now.icon.as_str()), ("6D3F0A", "🎨"));
        assert_eq!(
            now.stages
                .iter()
                .map(|stage| stage.reached)
                .collect::<Vec<_>>(),
            [true, true]
        );
        assert_eq!(now.who.unwrap().name, "tech");
        assert_eq!((now.over, now.since), ("", None));
        assert_eq!(
            now.link,
            ducklink::on_chain("net#00000001", "@org/task/7").unwrap()
        );
    }

    #[test]
    fn a_dark_color_is_lifted_until_it_reads_on_black_and_a_light_one_is_left() {
        assert_eq!(hex(lit([0x6d, 0x3f, 0xd0])), "7F5FD4");
        assert_eq!(hex(lit([0, 0, 0])), "737373");
        assert_eq!(lit([0x5b, 0xd1, 0x6b]), [0x5b, 0xd1, 0x6b]);
        assert_eq!(lit([255; 3]), [255; 3]);
    }

    #[test]
    fn a_card_whose_thing_is_over_says_how_it_ended() {
        let ended = |line: &str, tone| Progress {
            line: line.into(),
            over: Some(Over {
                word: "Done".into(),
                tone,
                stays: 900_000,
            }),
            ..progress(2)
        };
        let card = kept(&progress(0));
        let done = drawn(&card, 2, &said(&ended("", Tone::Good))).unwrap();
        assert_eq!((done.over, done.line.as_str()), ("good", "Done"));
        assert_eq!((done.count.as_str(), done.share), ("", 1.));
        let left = drawn(&card, 2, &said(&ended("그만둡니다", Tone::Quiet))).unwrap();
        assert_eq!((left.over, left.line.as_str()), ("quiet", "그만둡니다"));
    }

    #[test]
    fn a_thing_that_runs_is_told_by_its_time_and_a_face_is_drawn_for_its_own_account_alone() {
        let call = Progress {
            who: Some(5),
            running: Some(1_798_000_000_500),
            ..progress(1)
        };
        let now = drawn(&kept(&progress(0)), 1, &said(&call)).unwrap();
        assert_eq!((now.since, now.count.as_str()), (Some(1_798_000_000.5), ""));
        assert_eq!(now.who, None);
    }

    #[test]
    fn words_that_do_not_open_leave_the_stage_said_in_the_clear() {
        let card = kept(&progress(0));
        let another_s = sealed(&abi::encode(&Open::of(&progress(1))), [8; 32]);
        let grown = sealed(&abi::encode(&Open::<Progress>::carried(vec![9])), SEED);
        for words in ["", "not base64!", &another_s, &grown] {
            let now = drawn(&card, 1, words).unwrap();
            assert_eq!(
                (now.title.as_str(), now.line.as_str()),
                ("출시 노트 쓰기", "")
            );
            assert_eq!((now.count.as_str(), now.stages.len()), ("2/2", 2));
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
