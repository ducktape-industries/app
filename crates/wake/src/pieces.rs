//! A look a program drew (the store crate's `drawn`), of a panel, a card or one thing, spelled for a shell that
//! draws it: every piece by its name, its words in the language the app speaks, its faces and pictures
//! as files. A piece this build has no name for is left out with all it holds, and so is whatever stands
//! deeper or after more pieces than the contract lets a drawing have.
use std::collections::{BTreeMap, BTreeSet};

use abi::BlobId;
use abi::open::Open;
use ducktape_locale::Tongue;
use serde::{Deserialize, Serialize};
use store::drawn::{
    DEEPEST, MOST, PanelAt, PanelDrawn, PanelFrame, PanelGraph, PanelInk, PanelPiece, PanelStyle,
    PanelTime, PanelTone, PanelTongue, PanelWay,
};
use store::progress::{Progress, look};

use crate::panels::{Face, Faces, Press, pressed};
use crate::said::linked;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub ground: Option<Ink>,
    pub piece: Piece,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ink {
    pub tone: String,
    pub own: Option<Own>,
}

/// Colours as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub light: u32,
    pub dark: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    pub size: u8,
    pub bold: bool,
    pub ink: Ink,
    pub lines: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Piece {
    Group {
        way: String,
        at: String,
        gap: u8,
        inset: u8,
        fills: bool,
        round: u8,
        ground: Option<Ink>,
        of: Vec<Piece>,
    },
    Words {
        text: String,
        style: Style,
    },
    /// In seconds.
    Time {
        at: f64,
        how: String,
        style: Style,
    },
    Face {
        who: Face,
        side: u8,
    },
    Picture {
        picture: String,
        side: u8,
        round: u8,
    },
    /// `part` of a whole of 1.
    Bar {
        part: f64,
        ink: Ink,
        thick: u8,
    },
    Ring {
        part: f64,
        ink: Ink,
        thick: u8,
        of: Option<Box<Piece>>,
    },
    Graph {
        values: Vec<u32>,
        line: bool,
        ink: Ink,
    },
    Space,
    Fits {
        of: Vec<Piece>,
    },
    Press {
        press: Press,
        of: Box<Piece>,
    },
    Opens {
        link: String,
        of: Box<Piece>,
    },
}

/// A piece read with those it holds, within what a drawing may have.
pub(crate) struct Read {
    piece: PanelPiece,
    of: Vec<Read>,
}

/// A drawing read, and the frame it is for.
pub(crate) struct Sketch {
    frame: &'static str,
    ground: Option<PanelInk>,
    piece: Read,
}

/// By the frame each is for, one at most.
pub(crate) type Sketches = BTreeMap<&'static str, Sketch>;

/// The first of `drawn` for each frame.
pub(crate) fn sketched<'a>(drawn: impl IntoIterator<Item = &'a Open<PanelDrawn>>) -> Sketches {
    let mut sketches = Sketches::new();
    for sketch in drawn.into_iter().filter_map(Sketch::of) {
        sketches.entry(sketch.frame).or_insert(sketch);
    }
    sketches
}

/// How a thing that moves looks: as its program drew it, and in each frame it drew none for as is usual. `name` is
/// that of the one who does it.
pub(crate) fn moving(progress: &Progress, name: Option<&str>) -> Sketches {
    let usual = look(progress, name);
    let own = progress.drawn.0.iter().flatten();
    sketched(own.chain(&usual))
}

pub(crate) fn drawn(sketches: Sketches, by: &Drawer<'_>) -> BTreeMap<String, Look> {
    let looks = sketches.into_iter();
    looks
        .filter_map(|(frame, sketch)| Some((frame.to_owned(), sketch.drawn(by)?)))
        .collect()
}

impl Sketch {
    fn of(drawn: &Open<PanelDrawn>) -> Option<Sketch> {
        let drawn = drawn.read()?;
        let frame = match drawn.frame {
            PanelFrame::Small => "small",
            PanelFrame::Medium => "medium",
            PanelFrame::Large => "large",
            PanelFrame::Circle => "circle",
            PanelFrame::Strip => "strip",
            PanelFrame::Line => "line",
            PanelFrame::Card => "card",
            PanelFrame::Sign => "sign",
            PanelFrame::Tail => "tail",
            PanelFrame::Other(_) => return None,
        };
        Some(Sketch {
            frame,
            ground: drawn.ground,
            piece: Read::of(&drawn.piece, DEEPEST, &mut { MOST })?,
        })
    }

    pub(crate) fn shows(&self, accounts: &mut BTreeSet<u64>, pictures: &mut BTreeSet<Vec<BlobId>>) {
        self.piece.shows(accounts, pictures);
    }

    fn drawn(self, by: &Drawer<'_>) -> Option<Look> {
        Some(Look {
            ground: self.ground.map(ink),
            piece: self.piece.drawn(by)?,
        })
    }
}

impl Read {
    fn of(open: &Open<PanelPiece>, deep: usize, left: &mut usize) -> Option<Read> {
        let within = deep.checked_sub(1)?;
        *left = left.checked_sub(1)?;
        let piece = open.read()?;
        let held = match &piece {
            PanelPiece::Group(group) => group.of.as_slice(),
            PanelPiece::Fits(of) => of,
            PanelPiece::Ring { of: Some(of), .. }
            | PanelPiece::Press { of, .. }
            | PanelPiece::Opens { of, .. } => std::slice::from_ref(of),
            _ => &[],
        };
        let held = held.iter().filter_map(|held| Read::of(held, within, left));
        let of = held.collect();
        Some(Read { piece, of })
    }

    fn shows(&self, accounts: &mut BTreeSet<u64>, pictures: &mut BTreeSet<Vec<BlobId>>) {
        match &self.piece {
            PanelPiece::Face { account, .. } => drop(accounts.insert(*account)),
            PanelPiece::Picture { blobs, .. } => drop(pictures.insert(blobs.clone())),
            _ => {}
        }
        for held in &self.of {
            held.shows(accounts, pictures);
        }
    }

    fn drawn(self, by: &Drawer<'_>) -> Option<Piece> {
        let mut of = self.of.into_iter().filter_map(|held| held.drawn(by));
        Some(match self.piece {
            PanelPiece::Group(group) => Piece::Group {
                way: match group.way {
                    PanelWay::Across => "across",
                    PanelWay::Over => "over",
                    PanelWay::Down | PanelWay::Other(_) => "down",
                }
                .into(),
                at: match group.at {
                    PanelAt::Middle => "middle",
                    PanelAt::End => "end",
                    PanelAt::Start | PanelAt::Other(_) => "start",
                }
                .into(),
                gap: group.gap,
                inset: group.inset,
                fills: group.fills,
                round: group.round,
                ground: group.ground.map(ink),
                of: of.collect(),
            },
            PanelPiece::Words { text, also, style } => Piece::Words {
                text: in_tongue(by.tongue, text, &also),
                style: styled(style),
            },
            PanelPiece::Time { at, how, style } => Piece::Time {
                at: seconds(at),
                how: match how {
                    PanelTime::Counts => "counts",
                    PanelTime::Runs => "runs",
                    PanelTime::Said | PanelTime::Other(_) => "said",
                }
                .into(),
                style: styled(style),
            },
            PanelPiece::Face { account, side } => Piece::Face {
                who: by.faces.get(&account)?.clone(),
                side,
            },
            PanelPiece::Picture { blobs, side, round } => Piece::Picture {
                picture: by.pictures.get(&blobs)?.clone(),
                side,
                round,
            },
            PanelPiece::Bar {
                part,
                ink: of,
                thick,
            } => Piece::Bar {
                part: share(part),
                ink: ink(of),
                thick,
            },
            PanelPiece::Ring {
                part,
                ink: drawn_in,
                thick,
                ..
            } => Piece::Ring {
                part: share(part),
                ink: ink(drawn_in),
                thick,
                of: of.next().map(Box::new),
            },
            PanelPiece::Graph {
                mut values,
                how,
                ink: drawn_in,
            } => {
                values.truncate(MOST);
                Piece::Graph {
                    values,
                    line: how == PanelGraph::Line,
                    ink: ink(drawn_in),
                }
            }
            PanelPiece::Space => Piece::Space,
            PanelPiece::Fits(_) => Piece::Fits { of: of.collect() },
            PanelPiece::Press { press, .. } => Piece::Press {
                press: pressed(by.chain, by.program, press),
                of: Box::new(of.next()?),
            },
            PanelPiece::Opens { link, .. } => Piece::Opens {
                link: linked(by.chain, Some(&link)),
                of: Box::new(of.next()?),
            },
        })
    }
}

/// What a drawing is spelled with: whose it is, and what was read of whom and what it shows.
pub(crate) struct Drawer<'a> {
    pub(crate) chain: &'a str,
    pub(crate) program: &'a str,
    pub(crate) tongue: Tongue,
    pub(crate) faces: &'a Faces,
    pub(crate) pictures: &'a BTreeMap<Vec<BlobId>, String>,
}

/// `text` as its program says it in `tongue`, where it does.
pub(crate) fn in_tongue(tongue: Tongue, text: String, also: &[PanelTongue]) -> String {
    let same = also.iter().find(|also| also.tag == tongue.language());
    same.map_or(text, |also| also.text.clone())
}

pub(crate) fn seconds(at: u64) -> f64 {
    at as f64 / 1000.
}

fn share(part: u32) -> f64 {
    f64::from(part.min(1_000_000)) / 1_000_000.
}

fn styled(style: PanelStyle) -> Style {
    Style {
        size: style.size,
        bold: style.bold,
        ink: ink(style.ink),
        lines: style.lines,
    }
}

fn ink(ink: PanelInk) -> Ink {
    let tone = match ink.tone {
        PanelTone::Quiet => "quiet",
        PanelTone::Accent => "accent",
        PanelTone::Good => "good",
        PanelTone::Warning => "warning",
        PanelTone::Danger => "danger",
        PanelTone::Plain | PanelTone::Other(_) => "plain",
    };
    let hex = |[red, green, blue]: [u8; 3]| u32::from_be_bytes([0, red, green, blue]);
    Ink {
        tone: tone.into(),
        own: ink.own.map(|own| Own {
            light: hex(own.light),
            dark: hex(own.dark),
        }),
    }
}
