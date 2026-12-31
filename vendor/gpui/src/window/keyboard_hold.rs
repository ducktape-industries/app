//! What is typed while the answer to a key is awaited. [`Window::hold_keyboard`] keeps every key, and
//! the text an input method or a paste writes, in the order it came until the answer has landed. Each
//! is then given to whatever has the focus by then, one update of the app each, as a platform gives it.
//! What a key does that nothing takes is its platform's to say ([`KeptKey`]). A phone goes on typing in the
//! field a finger's press or a key took the focus from until that is answered ([`Window::still_types`]).

use super::{DispatchEventResult, FocusId, InputModality, Window};
use crate::{
    AnyWindowHandle, App, AsyncApp, ClipboardItem, ClipboardReadError, FocusHandle, KeyDownEvent,
    Keystroke, Modifiers, PlatformInput, PlatformInputHandler, Task, TextInputStateChange,
    TouchPhase, UTF16Selection,
};
use futures::channel::oneshot;
use std::{collections::VecDeque, ops::Range, rc::Rc};

/// Keeps what is typed in a window from being given until it, and every clone of it, is dropped.
#[derive(Clone)]
#[must_use]
pub struct KeyboardHold {
    _ends: Rc<oneshot::Sender<()>>,
}

/// What a platform does for a key that waited, at its turn.
pub enum KeptKey {
    /// It writes this where nothing takes the key.
    Writes(Option<String>),
    /// It handles the press again from its start, outside any update, and dispatches by what it is given
    /// here. Its own callback may be running: a mouse press gives all that waits.
    IsPressedAgain(Box<dyn FnOnce(InputDispatch)>),
}

impl KeptKey {
    /// The key writes its character, unless a modifier other than Shift makes a chord of it.
    pub fn writing_its_character(key: &KeyDownEvent) -> Self {
        let is_chord = !key.keystroke.modifiers.is_subset_of(&Modifiers::shift());
        let text = key.keystroke.key_char.clone();
        Self::Writes(text.filter(|_| !is_chord))
    }
}

/// Dispatches what a platform has read of an input in its window.
pub type InputDispatch = Box<dyn FnMut(PlatformInput) -> DispatchEventResult>;

#[derive(Default)]
pub(crate) struct Keyboard {
    last_hold: u64,
    holds: Vec<u64>,
    waiting: VecDeque<Waiting>,
    /// What is given has its effect now, and so has what its handlers dispatch themselves.
    giving: bool,
    pending_paste: Option<Read>,
    pub(super) pasting: Pasting,
    /// Something took the key given last.
    taken: bool,
    moves: Vec<oneshot::Sender<()>>,
    /// The tap a finger makes now, until all have heard it land and lift, and the holds a finger's press
    /// or a key took, each until it is dropped: a press after it ends only what it keeps.
    pressed: Vec<u64>,
    /// What the platform types by in the field the focus left, while a frame is drawn.
    pub(super) left: Option<PlatformInputHandler>,
}

type Read = Task<Result<Option<ClipboardItem>, ClipboardReadError>>;

pub(super) struct Paste {
    focus: Option<FocusId>,
    read: Read,
}

/// What a paste key brings is read as it goes down: the clipboard may hold something else by the
/// time a key that waited is given.
fn read_of(key: &KeyDownEvent, cx: &App) -> Option<Read> {
    key.keystroke
        .is_paste()
        .then(|| cx.read_from_clipboard_async())
}

#[derive(Default)]
pub(super) enum Pasting {
    #[default]
    None,
    Key(Option<Paste>),
}

enum Waiting {
    Key(KeyDownEvent, KeptKey, Option<Read>),
    /// A key that came up, or a modifier that moved.
    Moved(PlatformInput),
    Written(Written),
    Pasted {
        item: ClipboardItem,
        by_key: bool,
    },
}

/// Text that came without a key, and the composition still open in it. All a platform's text system
/// can read or change of a document while the keyboard waits.
#[derive(Clone, Default)]
pub(crate) struct Written {
    text: Vec<u16>,
    marked: Option<Range<usize>>,
    selected: Range<usize>,
}

impl Written {
    fn replace(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        let end = self.text.len();
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone());
        let start = range.start.min(end);
        let replaced = start..range.end.clamp(start, end);
        self.text.splice(replaced, text.encode_utf16());
        let put = start..start + text.encode_utf16().count();
        self.marked = None;
        self.selected = put.end..put.end;
        put
    }

    fn mark(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) {
        let put = self.replace(range, text);
        if let Some(selected) = selected {
            self.selected =
                (put.start + selected.start).min(put.end)..(put.start + selected.end).min(put.end);
        }
        self.marked = Some(put).filter(|put| !put.is_empty());
    }

    fn part(&self, range: Range<usize>) -> (Range<usize>, String) {
        let start = range.start.min(self.text.len());
        let range = start..range.end.clamp(start, self.text.len());
        let text = String::from_utf16_lossy(&self.text[range.clone()]);
        (range, text)
    }

    /// The text outside the composition.
    pub(crate) fn settled(&self) -> String {
        let marked = self.marked.clone().unwrap_or_default();
        self.part(0..marked.start).1 + &self.part(marked.end..self.text.len()).1
    }

    /// The composition, and what is selected in it.
    pub(crate) fn composed(&self) -> Option<(String, Range<usize>)> {
        let marked = self.marked.clone()?;
        let selected = self.selected.start.saturating_sub(marked.start)
            ..self.selected.end.saturating_sub(marked.start);
        Some((self.part(marked).1, selected))
    }
}

impl Keyboard {
    pub(crate) fn waits(&self) -> bool {
        !self.giving && !(self.holds.is_empty() && self.waiting.is_empty())
    }

    /// A finger lands and lifts, which is told one after the other. The landing moves the focus and the lift
    /// takes the hold, and a frame drawn between the two asks what the platform types in. [`Window::ends`]
    /// ends it.
    pub(super) fn tap(&mut self) -> u64 {
        self.last_hold += 1;
        self.pressed.push(self.last_hold);
        self.last_hold
    }

    fn hold(&mut self, is_a_pointer: bool) -> u64 {
        self.last_hold += 1;
        self.holds.push(self.last_hold);
        if !is_a_pointer {
            self.pressed.push(self.last_hold);
        }
        self.last_hold
    }

    fn keep_key(&mut self, key: KeyDownEvent, kept: KeptKey, cx: &App) {
        if !self.repeats(&key, &kept) {
            let read = read_of(&key, cx);
            self.waiting.push_back(Waiting::Key(key, kept, read));
        }
    }

    /// Whether this only says once more that the key that waits last is down. Such repeats would go
    /// on being given long after the key came up.
    fn repeats(&self, key: &KeyDownEvent, kept: &KeptKey) -> bool {
        let Some(Waiting::Key(last, _, _)) = self.waiting.back() else {
            return false;
        };
        let writes = matches!(kept, KeptKey::Writes(Some(_)));
        key.is_held && last.keystroke == key.keystroke && !writes
    }

    /// Where the text that waits last is, while no key and no paste came after it. A key that comes
    /// up, or a modifier that moves, does not end it: an input method writes on in it.
    fn last_written(&self) -> Option<usize> {
        let ends_it = |waiting: &Waiting| !matches!(waiting, Waiting::Moved(_));
        let last = self.waiting.iter().rposition(ends_it)?;
        matches!(self.waiting[last], Waiting::Written(_)).then_some(last)
    }

    fn written(&self) -> Option<&Written> {
        match &self.waiting[self.last_written()?] {
            Waiting::Written(written) => Some(written),
            _ => None,
        }
    }

    fn written_mut(&mut self) -> Option<&mut Written> {
        let last = self.last_written()?;
        match &mut self.waiting[last] {
            Waiting::Written(written) => Some(written),
            _ => None,
        }
    }

    fn write(&mut self, change: impl FnOnce(&mut Written)) {
        if let Some(written) = self.written_mut() {
            change(written);
            return;
        }
        let mut written = Written::default();
        change(&mut written);
        if !written.text.is_empty() {
            self.waiting.push_back(Waiting::Written(written));
        }
    }

    pub(crate) fn selected(&self) -> UTF16Selection {
        UTF16Selection {
            range: self
                .written()
                .map_or(0..0, |written| written.selected.clone()),
            reversed: false,
        }
    }

    pub(crate) fn marked(&self) -> Option<Range<usize>> {
        self.written()?.marked.clone()
    }

    pub(crate) fn length(&self) -> usize {
        self.written().map_or(0, |written| written.text.len())
    }

    pub(crate) fn text(&self, range: Range<usize>) -> (Range<usize>, String) {
        self.written()
            .map_or_else(|| (0..0, String::new()), |written| written.part(range))
    }

    pub(crate) fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        self.write(|written| {
            written.replace(range, text);
        });
    }

    pub(crate) fn mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        self.write(|written| written.mark(range, text, selected));
    }

    pub(crate) fn unmark(&mut self) {
        if let Some(written) = self.written_mut() {
            written.marked = None;
        }
    }

    pub(crate) fn select(&mut self, range: Range<usize>) {
        if let Some(written) = self.written_mut() {
            written.selected = written.part(range).0;
        }
    }

    /// Keeps what is pasted. A browser pastes for a key it was left with, so the paste is part of
    /// what that key does.
    pub(crate) fn paste(&mut self, item: ClipboardItem) {
        let last = self.waiting.iter().rev().find_map(|waiting| match waiting {
            Waiting::Key(key, _, _) => Some(key.keystroke.pastes()),
            Waiting::Moved(_) => None,
            Waiting::Written(_) | Waiting::Pasted { .. } => Some(false),
        });
        self.waiting.push_back(Waiting::Pasted {
            item,
            by_key: last.unwrap_or_default(),
        });
    }

    fn next(&mut self) -> Option<Waiting> {
        if self.holds.is_empty() {
            self.waiting.pop_front()
        } else {
            None
        }
    }
}

impl Keystroke {
    /// The paste bindings used by the app, with no extra modifiers.
    pub fn is_paste(&self) -> bool {
        let command = if cfg!(target_os = "macos") {
            Modifiers::super_key()
        } else {
            Modifiers::control()
        };
        match self.key.as_str() {
            "v" => self.modifiers == command,
            "insert" => !cfg!(target_os = "macos") && self.modifiers == Modifiers::shift(),
            _ => false,
        }
    }

    /// Whether a browser pastes at this keystroke by itself where nothing takes it.
    pub fn pastes(&self) -> bool {
        match self.key.as_str() {
            "v" => self.modifiers.control || self.modifiers.platform,
            "insert" => self.modifiers.shift,
            _ => false,
        }
    }
}

impl Window {
    pub(super) fn begin_paste(&mut self, event: &PlatformInput, cx: &App) -> Pasting {
        let next = match event {
            PlatformInput::KeyDown(key) if key.keystroke.is_paste() => {
                let read = match self.keyboard.giving {
                    true => self.keyboard.pending_paste.take(),
                    false => read_of(key, cx),
                };
                // The key goes to what has the keys now, one that waited too, and so does its paste.
                let focus = self.focus;
                Pasting::Key(read.map(|read| Paste { focus, read }))
            }
            _ => Pasting::None,
        };
        std::mem::replace(&mut self.keyboard.pasting, next)
    }

    pub(super) fn end_paste(&mut self, outer: Pasting, cx: &mut App) {
        if matches!(self.keyboard.pasting, Pasting::Key(None)) {
            cx.stop_propagation();
        }
        self.keyboard.pasting = outer;
    }

    /// Take this paste key's item, once, by what had the keys as the key was given.
    pub fn take_key_paste(
        &mut self,
    ) -> Option<Task<Result<Option<ClipboardItem>, ClipboardReadError>>> {
        let Pasting::Key(paste) = &mut self.keyboard.pasting else {
            return None;
        };
        let paste = paste.take()?;
        (self.focus == paste.focus).then_some(paste.read)
    }

    /// A field's Paste may also be chosen from a menu, without a key.
    pub fn read_paste(
        &mut self,
        cx: &App,
    ) -> Task<Result<Option<ClipboardItem>, ClipboardReadError>> {
        if matches!(self.keyboard.pasting, Pasting::None) {
            return cx.read_from_clipboard_async();
        }
        self.take_key_paste()
            .unwrap_or_else(|| Task::ready(Ok(None)))
    }

    /// Keeps what is typed from now on until the hold, and every clone of it, is dropped. Take one as
    /// a key is handed to code that answers later and may move the focus: the keys after it then go
    /// where that answer leaves the focus, in the order they were pressed. A press, or the window
    /// going to the back, gives what waits at once.
    pub fn hold_keyboard(&mut self, cx: &App) -> KeyboardHold {
        let (ends, ended) = oneshot::channel();
        let is_a_pointer = self.last_input_modality == InputModality::Mouse;
        let hold = self.keyboard.hold(is_a_pointer);
        let handle = self.handle;
        self.spawn(cx, async move |cx| {
            ended.await.ok();
            cx.update(|window, _| window.ends(hold)).ok();
            while give_next(handle, cx) {}
        })
        .detach();
        KeyboardHold {
            _ends: Rc::new(ends),
        }
    }

    pub(super) fn ends(&mut self, hold: u64) {
        self.keyboard.holds.retain(|held| *held != hold);
        self.keyboard.pressed.retain(|held| *held != hold);
        if self.keyboard.pressed.is_empty() && self.focus_left_the_field() {
            self.ask_again();
        }
    }

    /// Whether the focus is elsewhere than in the field the platform types in.
    pub(super) fn focus_left_the_field(&self) -> bool {
        (self.focused_text_input).is_some_and(|field| self.focus != Some(field))
    }

    /// Whether the platform goes on typing in the field a finger's press or a key took the focus from, since
    /// the answer to that may give the field the focus back, or another. A phone's keyboard goes down with its
    /// field, with every letter after it, and a browser brings it up again for a finger on a field alone.
    /// Whoever takes the keyboard down for a field that lost the focus asks this first: where it is so, the
    /// platform is told once nothing is awaited.
    pub fn still_types(&self) -> bool {
        !self.keyboard.pressed.is_empty() && self.focus_left_the_field()
    }

    /// The focus moved, and a frame may be drawn right now that has the field the platform types in no more.
    /// What it types by there is taken out of the frame before, which goes with this one.
    pub(super) fn keep_the_field_typed_in(&mut self) {
        if self.still_types() {
            let of_the_frame = &mut self.rendered_frame.input_handlers;
            let typed_by = of_the_frame.iter_mut().rev().find_map(Option::take);
            self.keyboard.left = typed_by.or(self.keyboard.left.take());
        }
    }

    /// Whether what the platform types goes to the field of `focus`: the field has the focus, or a finger's press
    /// or a key that is not answered yet took it ([`Window::still_types`]). A field that tells the platform by
    /// its focus alone whether it takes text has a phone put its keyboard down at each such press, and throw
    /// away what is typed between the answer that moves the focus and the frame that shows it.
    pub fn types_in(&self, focus: &FocusHandle) -> bool {
        let is_typed_in_yet = self.focused_text_input == Some(focus.id) && self.still_types();
        focus.is_focused(self) || is_typed_in_yet
    }

    /// Hears the next hold that ends or key that is given; `None` where nothing typed waits.
    pub fn keyboard_moves(&mut self) -> Option<oneshot::Receiver<()>> {
        self.keyboard.waits().then(|| {
            let (moves, heard) = oneshot::channel();
            self.keyboard.moves.push(moves);
            heard
        })
    }

    /// Keeps a key while the keyboard waits, which no platform then acts on itself, and answers what
    /// its platform is told. One pressed inside a composition is the input method's own, and it writes
    /// what comes of it.
    pub(super) fn keep(&mut self, event: &PlatformInput, cx: &App) -> Option<DispatchEventResult> {
        if !self.keyboard.waits() {
            return None;
        }
        match event {
            PlatformInput::KeyDown(_) if self.keyboard.marked().is_some() => {
                return Some(DispatchEventResult {
                    propagate: true,
                    ..Default::default()
                });
            }
            PlatformInput::KeyDown(key) => {
                let kept = self.platform_window.keep_key(key)?;
                self.keyboard.keep_key(key.clone(), kept, cx);
            }
            PlatformInput::KeyUp(_) | PlatformInput::ModifiersChanged(_) => {
                self.keyboard
                    .waiting
                    .push_back(Waiting::Moved(event.clone()));
            }
            _ => return None,
        }
        Some(DispatchEventResult {
            propagate: false,
            default_prevented: true,
            held: true,
        })
    }

    /// Keeps a key the app presses itself while the keyboard waits, and says whether it did.
    pub(super) fn keep_pressed_by_app(&mut self, key: &KeyDownEvent, cx: &App) -> bool {
        let waits = self.keyboard.waits();
        if waits {
            let writes = KeptKey::Writes(key.keystroke.key_char.clone());
            self.keyboard.keep_key(key.clone(), writes, cx);
        }
        waits
    }

    /// What has waited longest, now to be given where the focus is, which a frame not yet drawn may
    /// have moved.
    fn take_waiting(&mut self, cx: &mut App) -> Option<Waiting> {
        self.keyboard.moves.clear();
        let Some(mut next) = self.keyboard.next() else {
            self.tells_of_the_field_again();
            return None;
        };
        self.keyboard.giving = true;
        if self.invalidator.is_dirty() {
            self.draw(cx).clear(cx);
        }
        if let Waiting::Key(_, _, paste) = &mut next {
            self.keyboard.pending_paste = paste.take();
        }
        Some(next)
    }

    /// A platform's text system reads what waits in place of the field while anything does, so where nothing
    /// waits any more it reads another text, which it is told as it is told of any the app changes.
    fn tells_of_the_field_again(&mut self) {
        let types_in_the_field = self.focused_text_input.is_some() && !self.focus_left_the_field();
        if types_in_the_field && !self.keyboard.waits() {
            self.platform_window
                .text_input_state_changed(TextInputStateChange::ContentChanged);
        }
    }

    fn give(&mut self, waiting: Waiting, cx: &mut App) {
        match waiting {
            Waiting::Key(key, kept, _) => {
                let result = self.give_event(PlatformInput::KeyDown(key), cx);
                if let KeptKey::Writes(Some(text)) = kept
                    && result.propagate
                {
                    self.write_given(cx, |handler, window, cx| {
                        handler.dispatch_input(&text, window, cx);
                    });
                }
            }
            Waiting::Moved(event) => {
                self.give_event(event, cx);
            }
            Waiting::Written(written) => self.write_given(cx, |handler, window, cx| {
                handler.write_kept(&written, window, cx);
            }),
            Waiting::Pasted { item, by_key } => {
                if !(by_key && self.keyboard.taken) {
                    self.write_given(cx, |handler, window, cx| {
                        handler.paste_during_update(item, window, cx);
                    });
                }
            }
        }
        self.keyboard.pending_paste = None;
        self.keyboard.giving = false;
    }

    fn give_event(&mut self, event: PlatformInput, cx: &mut App) -> DispatchEventResult {
        let is_key = matches!(event, PlatformInput::KeyDown(_));
        let result = self.dispatch_event(event, cx);
        if is_key {
            self.keyboard.taken = !result.propagate;
        }
        result
    }

    fn write_given(
        &mut self,
        cx: &mut App,
        write: impl FnOnce(&mut PlatformInputHandler, &mut Window, &mut App),
    ) {
        if let Some(mut handler) = self.platform_window.take_input_handler() {
            write(&mut handler, self, cx);
            self.platform_window.set_input_handler(handler);
        }
    }
}

/// Gives what has waited longest, and says whether anything had.
fn give_next(window: AnyWindowHandle, cx: &mut AsyncApp) -> bool {
    let next = window
        .update(cx, |_, window, cx| window.take_waiting(cx))
        .ok()
        .flatten();
    match next {
        None => return false,
        Some(Waiting::Key(_, KeptKey::IsPressedAgain(press), _)) => {
            press(dispatch_given(window, cx));
            window
                .update(cx, |_, window, _| {
                    window.keyboard.pending_paste = None;
                    window.keyboard.giving = false;
                })
                .ok();
        }
        Some(waiting) => {
            window
                .update(cx, |_, window, cx| window.give(waiting, cx))
                .ok();
        }
    }
    true
}

fn dispatch_given(window: AnyWindowHandle, cx: &AsyncApp) -> InputDispatch {
    let mut cx = cx.clone();
    Box::new(move |event| {
        window
            .update(&mut cx, |_, window, cx| window.give_event(event, cx))
            .unwrap_or_default()
    })
}

/// Whether what is typed after this goes where it landed, whatever a key before it is still answered.
pub(super) fn says_where_keys_go(event: &PlatformInput) -> bool {
    match event {
        PlatformInput::MouseDown(_) => true,
        PlatformInput::Touch(touch) => touch.phase == TouchPhase::Started,
        _ => false,
    }
}

/// Ends every hold of the window and gives all that waits, to whatever has the focus now.
pub(super) fn give_all(window: AnyWindowHandle, cx: &mut AsyncApp) {
    let ends_holds = |cx: &mut AsyncApp| {
        window
            .update(cx, |_, window, _| window.keyboard.holds.clear())
            .is_ok()
    };
    while ends_holds(cx) && give_next(window, cx) {}
}
