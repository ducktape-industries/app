//! What a view whose page died is revived from (SPEC §6.5): the last snapshot it handed over, and
//! the place it was sent to since, which that snapshot knows nothing of. A new one is due once the
//! view ticked on something the person did or on such a place, and waits while a finger is mid-way
//! through a scroll or a pinch, which always says when it ends. A place waits for the view's next
//! tick before the view knows it, and no snapshot asked before that tick does.
use super::*;
use crate::runtime::Destination;
use wire::interactivity::TouchPhase;

#[derive(Default)]
pub struct Kept {
    pub snapshot: Option<Vec<u8>>,
    sent_since: Option<Destination>,
    still_to_hear: bool,
    acted: bool,
    mid_gesture: bool,
    asked_at_tick: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Done,
    MidGesture,
}

impl Kept {
    pub fn if_kept() -> Option<Self> {
        crate::contract::os().limits().revives.then(Self::default)
    }

    pub fn ticked_on(&mut self, events: &[wire::Event]) {
        let last = events.iter().filter_map(by_the_person).next_back();
        self.acted |= last.is_some() || std::mem::take(&mut self.still_to_hear);
        self.mid_gesture = last == Some(Act::MidGesture);
    }

    /// The view's next tick tells it a place, `owed` to the view taken up after it until a snapshot knows it.
    /// None where it is sent there again: a page that dies of the place itself would die of it for ever.
    pub fn sent(&mut self, owed: Option<Destination>) {
        self.sent_since = owed;
        self.still_to_hear = true;
    }

    pub fn owes(&mut self) -> Option<Destination> {
        self.sent_since.take()
    }

    pub fn due(&self, tick: u64) -> bool {
        self.acted && !self.mid_gesture && self.asked_at_tick != Some(tick)
    }

    pub fn asked(&mut self, tick: u64) {
        self.acted = false;
        self.asked_at_tick = Some(tick);
    }

    pub fn answered(&mut self, taken: Option<Vec<u8>>) {
        match taken {
            Some(state) => {
                self.snapshot = Some(state);
                if !self.still_to_hear {
                    self.sent_since = None;
                }
            }
            None => self.acted = true,
        }
    }
}

fn by_the_person(event: &wire::Event) -> Option<Act> {
    use wire::Event as E;
    let gesture = |phase| match phase {
        TouchPhase::Started | TouchPhase::Moved => Act::MidGesture,
        TouchPhase::Ended | TouchPhase::Cancelled => Act::Done,
    };
    match event {
        E::ScrollWheel { event, .. } => Some(gesture(event.touch_phase)),
        E::Pinch { event, .. } => Some(gesture(event.phase)),
        E::MouseMove { event, .. } => event.pressed_button.map(|_| Act::Done),
        E::Message(_)
        | E::Click { .. }
        | E::AuxClick { .. }
        | E::MouseDown { .. }
        | E::MouseUp { .. }
        | E::MouseDownOut { .. }
        | E::MouseUpOut { .. }
        | E::MousePressure { .. }
        | E::KeyDown { .. }
        | E::KeyUp { .. }
        | E::Text { .. }
        | E::Select { .. }
        | E::Drag { .. }
        | E::Back { .. }
        | E::A11yAction { .. }
        | E::PressCancel { .. }
        | E::FileDrop { .. }
        | E::FileDropExit { .. } => Some(Act::Done),
        E::MouseExit { .. }
        | E::ModifiersChanged { .. }
        | E::Hover { .. }
        | E::FocusWithin { .. }
        | E::RichTextHover { .. }
        | E::TooltipRequest { .. }
        | E::Theme { .. }
        | E::Pointer { .. }
        | E::InCard
        | E::Viewport { .. }
        | E::Offset { .. }
        | E::Drawn { .. }
        | E::Keys { .. }
        | E::Locale { .. }
        | E::Bounds { .. }
        | E::ScrollOffset { .. }
        | E::UniformListRange { .. }
        | E::UniformListState { .. }
        | E::ListRequest { .. }
        | E::ListScroll { .. }
        | E::Response { .. }
        | E::Resync
        | E::Web { .. }
        | E::WebSocket { .. }
        | E::RetiredWebOpen { .. }
        | E::Media { .. }
        | E::Level { .. }
        | E::AnimationFrame { .. }
        | E::FrameAsked { .. }
        | E::FrameStopped { .. }
        | E::Unknown { .. } => None,
    }
}
