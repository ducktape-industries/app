//! What a view hears of its call's path: `Reconnecting` and the `Connected` that ends it reach only a
//! view whose wire reads them (level 41 on); an older view hears its call as before.
use ducktape_voice_call::Heard;

use super::*;

const READS_RECONNECTING: u32 = 41;

pub(super) struct CallPath {
    reads: bool,
    lost: bool,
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
            Heard::Microphone(problem) => Some(methods::VoiceItem::Microphone { problem }),
            Heard::Closed(reason) => Some(methods::VoiceItem::Closed { reason }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
