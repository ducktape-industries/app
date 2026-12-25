//! What both of a view's calls share (`voice.rs`, in a browser `voice_page.rs`): `Reconnecting` and
//! the `Connected` that ends it told only to a view whose wire reads them (level 41 on), a device's
//! trouble told as the view reads it, and `voice.output`.
use ducktape_av::{Status, speaker_problem, voice};
use ducktape_locale::{Tongue, phrase};
use ducktape_voice_call::Heard;
use futures::channel::oneshot;

use super::node::spawn_reply;
use super::*;
use crate::runtime::wire_line;

const READS_RECONNECTING: u32 = 41;

pub(super) struct CallPath {
    reads: bool,
    lost: bool,
}

/// A call's items as its view reads them: what is wrong with the speaker is told as it changes, to
/// a view from before `Speaker` as a microphone's problem that names the speaker.
pub(super) struct Worded {
    reads_speaker: bool,
    speaker: String,
}

impl Worded {
    pub(super) fn of(wire: &str) -> Self {
        Self {
            reads_speaker: crate::runtime::view::level(wire) >= wire::VOICE_SPEAKER_LEVEL,
            speaker: String::new(),
        }
    }

    pub(super) fn told(&mut self, item: methods::VoiceItem) -> Option<methods::VoiceItem> {
        let methods::VoiceItem::Speaker { problem } = item else {
            return Some(item);
        };
        if problem == self.speaker {
            return None;
        }
        self.speaker.clone_from(&problem);
        match (self.reads_speaker, problem.is_empty()) {
            (true, _) => Some(methods::VoiceItem::Speaker { problem }),
            (false, false) => Some(methods::VoiceItem::Microphone { problem }),
            (false, true) => None,
        }
    }
}

impl CallPath {
    pub(super) fn of(wire: &str) -> Self {
        Self {
            reads: crate::runtime::view::level(wire) >= READS_RECONNECTING,
            lost: false,
        }
    }

    pub(super) fn told(&mut self, heard: Heard) -> Option<methods::VoiceItem> {
        match heard {
            Heard::Reconnecting => {
                self.lost = true;
                self.reads.then_some(methods::VoiceItem::Reconnecting)
            }
            Heard::Connected if std::mem::take(&mut self.lost) => {
                self.reads.then_some(methods::VoiceItem::Connected)
            }
            Heard::Connected => Some(methods::VoiceItem::Connected),
            Heard::Event(event) => Some(methods::VoiceItem::Event(event)),
            Heard::Closed(reason) => Some(methods::VoiceItem::Closed { reason }),
        }
    }
}

/// Moves the app's calls to the speaker `output`, answering `id` once they play there.
pub(super) fn move_speaker(view: &mut View, id: u64, output: Option<String>) {
    let t = view.tongue();
    let (routed, moved) = oneshot::channel();
    voice::route_output(output, move |result| {
        let _ = routed.send(result);
    });
    spawn_reply(view, id, async move {
        match moved.await {
            Ok(Ok(())) => done(),
            Ok(Err(Status::NoDevice)) => Err(host_fault(t.says(
                "That speaker isn't there now.",
                "그 스피커가 지금 연결되어 있지 않습니다.",
            ))),
            Ok(Err(status)) => Err(host_fault(speaker_problem(&status).of(t))),
            Err(_) => Err(host_fault(
                "the call's audio stopped before its speaker moved",
            )),
        }
    });
}

/// What a call's voice heard of the speaker, for its view.
pub(super) fn speaker_item(played: voice::Played, t: Tongue) -> Option<methods::VoiceItem> {
    let problem = match played {
        voice::Played::Speaker(speaker) => speaker.problem(),
        voice::Played::Undecoded(why) => phrase(
            format!("The voice can't be played: {why}"),
            format!("음성을 재생하지 못합니다: {why}"),
        ),
        voice::Played::Speaking(_) => return None,
    };
    let problem = wire_line(problem.of(t));
    Some(methods::VoiceItem::Speaker { problem })
}

/// What is wrong with a call's microphone, `None` while nothing is.
pub(super) fn microphone_item(status: Status, t: Tongue) -> Option<methods::VoiceItem> {
    let problem = match status {
        Status::Starting | Status::Live => return None,
        Status::Denied => phrase(
            "The system refused the microphone.",
            "시스템이 마이크 사용을 거부했습니다.",
        ),
        Status::Busy => phrase(
            "Another app is using the microphone.",
            "다른 앱이 마이크를 사용하고 있습니다.",
        ),
        Status::NoDevice => phrase("No microphone found.", "마이크를 찾지 못했습니다."),
        Status::Gone(why) if why.is_empty() => {
            phrase("The microphone is gone.", "마이크 연결이 끊어졌습니다.")
        }
        Status::Gone(why) | Status::Paused(why) | Status::Failed(why) => why,
    };
    let problem = wire_line(problem.of(t));
    Some(methods::VoiceItem::Microphone { problem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_wrong_with_the_speaker_is_told_as_it_changes_in_what_the_view_reads() {
        let speaker = |problem: &str| methods::VoiceItem::Speaker {
            problem: problem.into(),
        };
        let microphone = |problem: &str| methods::VoiceItem::Microphone {
            problem: problem.into(),
        };
        let gone = "No speaker found.";
        let mut newer = Worded::of(&wire::WIRE_LEVEL.to_string());
        let mut older = Worded::of(&(wire::VOICE_SPEAKER_LEVEL - 1).to_string());
        for view in [&mut newer, &mut older] {
            assert_eq!(view.told(speaker("")), None, "nothing was wrong");
        }
        assert_eq!(newer.told(speaker(gone)), Some(speaker(gone)));
        assert_eq!(older.told(speaker(gone)), Some(microphone(gone)));
        for view in [&mut newer, &mut older] {
            assert_eq!(view.told(speaker(gone)), None, "it is told already");
        }
        assert_eq!(newer.told(speaker("")), Some(speaker("")));
        assert_eq!(older.told(speaker("")), None);
        let refused = microphone("The system refused the microphone.");
        assert_eq!(newer.told(refused.clone()), Some(refused));
    }

    #[test]
    fn a_microphone_the_system_refused_is_told_in_the_readers_language_and_a_live_one_is_not() {
        assert_eq!(microphone_item(Status::Live, Tongue::English), None);
        for (t, problem) in [
            (Tongue::English, "The system refused the microphone."),
            (Tongue::Korean, "시스템이 마이크 사용을 거부했습니다."),
        ] {
            let problem = problem.into();
            assert_eq!(
                microphone_item(Status::Denied, t),
                Some(methods::VoiceItem::Microphone { problem })
            );
        }
    }

    #[test]
    fn a_lost_path_reaches_a_view_that_reads_it_and_never_an_older_one() {
        let mut older = CallPath {
            reads: false,
            lost: false,
        };
        let mut newer = CallPath {
            reads: true,
            lost: false,
        };
        let connected = Some(methods::VoiceItem::Connected);
        for path in [&mut older, &mut newer] {
            assert_eq!(path.told(Heard::Connected), connected);
        }
        assert_eq!(older.told(Heard::Reconnecting), None);
        assert_eq!(older.told(Heard::Connected), None);
        let reconnecting = Some(methods::VoiceItem::Reconnecting);
        assert_eq!(newer.told(Heard::Reconnecting), reconnecting);
        assert_eq!(newer.told(Heard::Connected), connected);
        let closed = Heard::Closed("the network was gone for 30 s".into());
        assert!(matches!(
            older.told(closed),
            Some(methods::VoiceItem::Closed { .. })
        ));
    }
}
