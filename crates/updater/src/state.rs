//! The `state.json` codec: a `Phase`, whole, as pretty JSON. Around a switch one release writes it and another reads it,
//! forward and back, so its shape only grows: nothing an earlier release reads is renamed, retyped or dropped.
//! A phase this build cannot read keeps the release that runs and its pin as `Idle`; a file naming neither is an error.

use serde::Deserialize;

use crate::phase::{Idle, Phase};
use crate::sha::Sha;

/// The bytes to write.
pub fn encode(phase: &Phase) -> String {
    let mut text = serde_json::to_string_pretty(phase).expect("a Phase always serializes");
    text.push('\n');
    text
}

/// The phase a file holds.
pub fn decode(text: &str) -> Result<Phase, serde_json::Error> {
    serde_json::from_str(text).or_else(|unread| {
        serde_json::from_str::<Lasting>(text)
            .map(Lasting::idle)
            .map_err(|_| unread)
    })
}

/// What every phase says, whatever else a later release wrote in it.
#[derive(Deserialize)]
struct Lasting {
    current: Sha,
    #[serde(default)]
    previous: Option<Sha>,
    pinned_sequence: u64,
}

impl Lasting {
    fn idle(self) -> Phase {
        Phase::Idle(Idle {
            current: self.current,
            previous: self.previous,
            pinned_sequence: self.pinned_sequence,
            refused: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phase::{
        Downloading, PendingHealthy, RefusedRelease, RollbackReason, RolledBack, Staged, Swapping,
    };

    fn every_phase() -> Vec<Phase> {
        let a = Sha::digest(b"a");
        let b = Sha::digest(b"b");
        vec![
            Phase::Idle(Idle {
                current: a,
                previous: None,
                pinned_sequence: 0,
                refused: None,
            }),
            Phase::Idle(Idle {
                current: a,
                previous: Some(b),
                pinned_sequence: 17,
                refused: Some(RefusedRelease {
                    release: Sha::digest(b"c"),
                    display: "0.1.0+c".into(),
                    reason: "qualify_exit_3".into(),
                }),
            }),
            Phase::Downloading(Downloading {
                current: a,
                previous: Some(b),
                pinned_sequence: 17,
                target: Sha::digest(b"c"),
                size: 12345,
                sequence: 18,
                display: "0.1.0+abc".into(),
                channel: "stable".into(),
                asked: true,
            }),
            Phase::Staged(Staged {
                current: a,
                previous: None,
                pinned_sequence: 18,
                staged: b,
                sequence: 18,
                display: "0.1.0+abc".into(),
                channel: "development".into(),
                asked: true,
            }),
            Phase::Swapping(Swapping {
                from: a,
                to: b,
                pinned_sequence: 17,
                previous: Some(Sha::digest(b"z")),
                sequence: Some(18),
                rolls_back: false,
                display: "0.1.0+b".into(),
            }),
            Phase::Swapping(Swapping {
                from: b,
                to: a,
                pinned_sequence: 18,
                previous: None,
                sequence: None,
                rolls_back: true,
                display: "0.1.0+b".into(),
            }),
            Phase::PendingHealthy(PendingHealthy {
                current: b,
                previous: a,
                boots: 1,
                pinned_sequence: 18,
                display: "0.1.0+b".into(),
            }),
            Phase::RolledBack(RolledBack {
                current: a,
                failed: b,
                reason: RollbackReason::NeverRendered,
                pinned_sequence: 18,
                display: "0.1.0+b".into(),
            }),
        ]
    }

    #[test]
    fn every_phase_round_trips() {
        for phase in every_phase() {
            let text = encode(&phase);
            assert!(text.ends_with('\n'));
            assert_eq!(decode(&text).unwrap(), phase, "{text}");
        }
    }

    #[test]
    fn the_file_is_one_flat_object_tagged_by_phase() {
        let a = Sha::digest(b"a");
        let text = encode(&Phase::Swapping(Swapping {
            from: a,
            to: Sha::digest(b"b"),
            pinned_sequence: 3,
            previous: None,
            sequence: Some(4),
            rolls_back: false,
            display: "0.1.0+b".into(),
        }));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["phase"], "swapping");
        assert_eq!(value["from"], a.to_string());
        assert_eq!(value["pinned_sequence"], 3);
        assert!(value.get("version").is_none());
    }

    #[test]
    fn todays_code_reads_what_the_first_release_wrote() {
        for (name, text) in first_release::written() {
            let read = decode(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
            let written: serde_json::Value = serde_json::from_str(&text).unwrap();
            let reread: serde_json::Value = serde_json::from_str(&encode(&read)).unwrap();
            assert_eq!(reread["phase"], written["phase"], "{name}");
            assert_eq!(read.pinned_sequence(), 17, "{name}");
        }
    }

    #[test]
    fn the_first_release_reads_what_todays_code_writes() {
        for phase in every_phase() {
            let text = encode(&phase);
            let read = serde_json::from_str::<first_release::Phase>(&text);
            assert!(read.is_ok(), "{text}\n{read:?}");
        }
    }

    #[test]
    fn a_phase_a_later_release_added_keeps_what_runs() {
        let a = Sha::digest(b"a");
        let text = format!(r#"{{"phase":"warp","current":"{a}","pinned_sequence":18}}"#);
        let kept = Phase::Idle(Idle {
            current: a,
            previous: None,
            pinned_sequence: 18,
            refused: None,
        });
        assert_eq!(decode(&text).unwrap(), kept);
    }

    #[test]
    fn a_reason_a_later_release_added_keeps_what_runs() {
        let a = Sha::digest(b"a");
        let text = format!(
            r#"{{"phase":"rolled_back","current":"{a}","failed":"{}","reason":"from_a_later_release","pinned_sequence":18,"display":"b"}}"#,
            Sha::digest(b"b")
        );
        let read = decode(&text).unwrap();
        assert_eq!((read.current(), read.pinned_sequence()), (a, 18));
    }

    #[test]
    fn a_file_that_names_nothing_to_run_is_an_error() {
        assert!(decode(r#"{"phase":"warp","current":"00"}"#).is_err());
        assert!(decode("").is_err());
    }

    mod first_release {
        use serde::Deserialize;

        use crate::manifest::SuccessorKey;
        use crate::sha::Sha;

        #[derive(Debug, Deserialize)]
        #[serde(tag = "phase", rename_all = "snake_case")]
        #[expect(dead_code)]
        pub enum Phase {
            Idle {
                current: Sha,
                previous: Option<Sha>,
                pinned_sequence: u64,
            },
            Downloading {
                current: Sha,
                previous: Option<Sha>,
                pinned_sequence: u64,
                target: Sha,
                size: u64,
                sequence: u64,
                display: String,
                channel: String,
                successor_key: Option<SuccessorKey>,
                asked: bool,
            },
            Staged {
                current: Sha,
                previous: Option<Sha>,
                pinned_sequence: u64,
                staged: Sha,
                sequence: u64,
                display: String,
                channel: String,
                refused: Option<String>,
                asked: bool,
            },
            Swapping {
                from: Sha,
                to: Sha,
                pinned_sequence: u64,
                display: String,
            },
            PendingHealthy {
                current: Sha,
                previous: Sha,
                boots: u8,
                pinned_sequence: u64,
                display: String,
            },
            RolledBack {
                current: Sha,
                failed: Sha,
                reason: RollbackReason,
                pinned_sequence: u64,
                display: String,
            },
        }

        #[derive(Debug, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum RollbackReason {
            NeverRendered,
        }

        pub fn written() -> Vec<(&'static str, String)> {
            let a = Sha::digest(b"a");
            let b = Sha::digest(b"b");
            [
                (
                    "idle",
                    format!(r#""phase":"idle","current":"{a}","previous":null"#),
                ),
                (
                    "downloading",
                    format!(
                        r#""phase":"downloading","current":"{a}","previous":"{b}","target":"{b}","size":42,"sequence":18,"display":"0.1.0+b","channel":"stable","successor_key":null,"asked":false"#
                    ),
                ),
                (
                    "staged",
                    format!(
                        r#""phase":"staged","current":"{a}","previous":null,"staged":"{b}","sequence":18,"display":"0.1.0+b","channel":"stable","refused":"qualify_exit_3","asked":true"#
                    ),
                ),
                (
                    "swapping",
                    format!(r#""phase":"swapping","from":"{a}","to":"{b}","display":"0.1.0+b""#),
                ),
                (
                    "pending_healthy",
                    format!(
                        r#""phase":"pending_healthy","current":"{b}","previous":"{a}","boots":1,"display":"0.1.0+b""#
                    ),
                ),
                (
                    "rolled_back",
                    format!(
                        r#""phase":"rolled_back","current":"{a}","failed":"{b}","reason":"never_rendered","display":"0.1.0+b""#
                    ),
                ),
            ]
            .map(|(name, fields)| (name, format!(r#"{{{fields},"pinned_sequence":17}}"#)))
            .to_vec()
        }
    }
}
