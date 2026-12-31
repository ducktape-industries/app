use super::window::{IosWindowState, WindowReference};
use crate::{EditItem, Keyboard, KeyboardKind, TextFrame};
use gpui::{
    Autocapitalize, PlatformInputHandler, TextInputAction, TextInputConfiguration,
    TextInputStateChange, px,
};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSAttributedStringKey, NSComparisonResult, NSCopying, NSDictionary,
    NSObjectNSDelayedPerforming, NSObjectProtocol, NSRange, NSString,
};
use objc2_ui_kit::*;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

struct TextPositionIvars {
    offset: usize,
    session: Rc<()>,
}

define_class!(
    #[unsafe(super = UITextPosition)]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITextPosition"]
    #[ivars = TextPositionIvars]
    struct TextPosition;
    unsafe impl NSObjectProtocol for TextPosition {}
);

impl TextPosition {
    fn new(
        offset: usize,
        session: Rc<()>,
        main_thread: MainThreadMarker,
    ) -> Retained<UITextPosition> {
        let this = Self::alloc(main_thread).set_ivars(TextPositionIvars { offset, session });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.into_super()
    }
}

struct TextRangeIvars {
    range: Range<usize>,
    session: Rc<()>,
}

define_class!(
    #[unsafe(super = UITextRange)]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITextRange"]
    #[ivars = TextRangeIvars]
    struct TextRange;
    unsafe impl NSObjectProtocol for TextRange {}
    impl TextRange {
        #[unsafe(method_id(start))]
        fn start(&self) -> Retained<UITextPosition> {
            TextPosition::new(self.ivars().range.start, self.ivars().session.clone(), self.mtm())
        }
        #[unsafe(method_id(end))]
        fn end(&self) -> Retained<UITextPosition> {
            TextPosition::new(self.ivars().range.end, self.ivars().session.clone(), self.mtm())
        }
        #[unsafe(method(isEmpty))]
        fn is_empty(&self) -> bool { self.ivars().range.is_empty() }
    }
);

impl TextRange {
    fn new(
        range: Range<usize>,
        session: Rc<()>,
        main_thread: MainThreadMarker,
    ) -> Retained<UITextRange> {
        let this = Self::alloc(main_thread).set_ivars(TextRangeIvars { range, session });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.into_super()
    }
}

struct SelectionRectIvars {
    rect: CGRect,
    contains_start: bool,
    contains_end: bool,
}

define_class!(
    #[unsafe(super = UITextSelectionRect)]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITextSelectionRect"]
    #[ivars = SelectionRectIvars]
    struct SelectionRect;
    unsafe impl NSObjectProtocol for SelectionRect {}
    impl SelectionRect {
        #[unsafe(method(rect))]
        fn rect(&self) -> CGRect { self.ivars().rect }
        #[unsafe(method(containsStart))]
        fn contains_start(&self) -> bool { self.ivars().contains_start }
        #[unsafe(method(containsEnd))]
        fn contains_end(&self) -> bool { self.ivars().contains_end }
        #[unsafe(method(isVertical))]
        fn is_vertical(&self) -> bool { false }
        #[unsafe(method(writingDirection))]
        fn writing_direction(&self) -> NSWritingDirection { NSWritingDirection::Natural }
    }
);

pub(super) struct TextInputIvars {
    window: WindowReference,
    input_field: Cell<Option<gpui::FocusId>>,
    session: RefCell<Rc<()>>,
    configuration: RefCell<TextInputConfiguration>,
    keyboard: Cell<Keyboard>,
    held_secret: Cell<bool>,
    delegate: RefCell<Weak<ProtocolObject<dyn UITextInputDelegate>>>,
    marked_style: RefCell<Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>>>,
    keyboard_desired: Cell<bool>,
    keyboard_eligible: Cell<bool>,
    reconciling_responder: Cell<bool>,
    update_pending: Cell<bool>,
    configuration_changed: Cell<bool>,
    /// Something changed what UIKit reads, or may have, since the two were last compared.
    text_changed: Cell<bool>,
    /// What UIKit has of the text.
    known: RefCell<Option<Document>>,
    /// The text is another field's, or waits to go into one, and may read otherwise there than UIKit has it.
    text_moves: Cell<bool>,
    frame: Cell<Option<TextFrame>>,
    /// A shown selection is drawn elsewhere now.
    selection_moved: Cell<bool>,
    /// The end of the selection that the handle under the latest touch does not move.
    far_end: Cell<Option<usize>>,
    interaction: RefCell<Retained<UITextInteraction>>,
    no_keyboard: Retained<UIView>,
}

define_class!(
    #[unsafe(super = UIView)]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITextInputView"]
    #[ivars = TextInputIvars]
    pub(super) struct TextInputView;

    unsafe impl NSObjectProtocol for TextInputView {}

    impl TextInputView {
        /// UIKit asks a text view for this, though no protocol of its names it.
        #[unsafe(method_id(insertionPointColor))]
        fn insertion_point_color(&self) -> Retained<UIColor> {
            UIColor::clearColor()
        }
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            self.ivars().keyboard_eligible.get()
        }

        /// UIKit brings its keyboard up for a view that answers none here.
        #[unsafe(method_id(inputView))]
        fn input_view(&self) -> Option<Retained<UIView>> {
            self.is_read_only().then(|| self.ivars().no_keyboard.clone())
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let became: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if became {
                self.ivars().keyboard_desired.set(true);
                self.ivars().window.with_window(|window| window.accessibility.edits(Some(self)));
            }
            became
        }

        #[unsafe(method(pointInside:withEvent:))]
        fn point_inside(&self, point: CGPoint, _event: Option<&UIEvent>) -> bool {
            let editing = self.ivars().keyboard_eligible.get();
            let field = self.ivars().frame.get().map(|frame| native_rect(frame.field));
            let in_field = field.is_some_and(|field| holds(field, point));
            // UIKit keeps a handle's touch to itself, so being asked here is all this view hears of it.
            let far_end = self.far_end_at(point);
            self.ivars().far_end.set(far_end);
            editing && (in_field || far_end.is_some())
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            let was_first_responder = self.isFirstResponder();
            let resigned: bool = unsafe { msg_send![super(self), resignFirstResponder] };
            if resigned && was_first_responder && !self.ivars().reconciling_responder.get() {
                // UIKit can end native editing or transfer it to another view
                // without changing GPUI focus. A repaint must not reclaim it.
                self.ivars().keyboard_desired.set(false);
            }
            if resigned && was_first_responder {
                self.ivars().window.with_window(|window| window.accessibility.edits(None));
            }
            resigned
        }

        #[unsafe(method_id(accessibilityValue))]
        fn accessibility_value(&self) -> Option<Retained<NSString>> {
            let secure = self.ivars().keyboard.get().secure;
            self.with_handler(|handler| {
                let document = document_range(handler)?;
                match secure {
                    true => Some(NSString::from_str(&"•".repeat(document.len()))),
                    false => read_text(handler, document),
                }
            }).flatten()
        }

        #[unsafe(method(accessibilityElementDidBecomeFocused))]
        fn accessibility_element_did_become_focused(&self) {
            let focused: bool = unsafe { msg_send![self, accessibilityElementIsFocused] };
            if focused {
                self.ivars().window.with_window(|window| window.accessibility.focus_the_edited_field());
            }
        }

        #[unsafe(method(reconcileTextInput))]
        fn reconcile_text_input(&self) {
            self.ivars().update_pending.set(false);
            let eligible = self.with_handler(|handler| {
                    if !handler.query_accepts_focused_text_input() { return false; }
                    let Some(document) = document_range(handler) else { return false; };
                    handler.selected_text_range(false)
                        .is_some_and(|selection| contains_range(&document, &selection.range))
                }).unwrap_or(false);
            self.ivars().keyboard_eligible.set(eligible);
            self.follow_whether_it_is_only_read();
            let wanted = eligible && self.ivars().keyboard_desired.get();
            if wanted {
                self.leave_the_secret();
                if !self.isFirstResponder() { self.becomeFirstResponder(); }
            } else if self.isFirstResponder() {
                let previous = self.ivars().reconciling_responder.replace(true);
                self.resignFirstResponder();
                self.ivars().reconciling_responder.set(previous);
                // A hardware keyboard's keys go on to the window.
                if let Some(window) = self.superview() { window.becomeFirstResponder(); }
            }
            if self.ivars().configuration_changed.replace(false) && self.isFirstResponder() {
                self.reloadInputViews();
            }
            // GPUI only reports post-edit invalidation. Defer until its
            // Window borrow is released before UIKit queries the handler.
            self.tell_of_what_changed();
        }

        #[unsafe(method(canPerformAction:withSender:))]
        fn can_perform_action(&self, action: Sel, sender: Option<&AnyObject>) -> bool {
            let Some(standard) = standard_action(action) else {
                return unsafe { msg_send![super(self), canPerformAction: action, withSender: sender] };
            };
            let keyboard = self.ivars().keyboard.get();
            let pasteable = standard == Standard::Paste && copied_for(keyboard);
            let secure = keyboard.secure;
            let is_read_only = self.is_read_only();
            self.with_handler(|handler| {
                Some(FieldFacts {
                    editable: handler.query_accepts_focused_text_input() && !is_read_only,
                    secure,
                    selection: handler.selected_text_range(false)?.range,
                    document: document_range(handler)?,
                    pasteable,
                })
            })
            .flatten()
            .is_some_and(|field| field.offers(standard))
        }

        #[unsafe(method(cut:))]
        fn edit_cut(&self, _sender: Option<&AnyObject>) {
            edited(EditItem::Cut);
        }

        #[unsafe(method(copy:))]
        fn edit_copy(&self, _sender: Option<&AnyObject>) {
            edited(EditItem::Copy);
        }

        #[unsafe(method(paste:))]
        fn edit_paste(&self, _sender: Option<&AnyObject>) {
            edited(EditItem::Paste);
        }

        #[unsafe(method(select:))]
        fn edit_select(&self, _sender: Option<&AnyObject>) {
            if let Some(word) = self.word_at_caret() {
                self.choose(&word);
            }
        }

        #[unsafe(method(selectAll:))]
        fn edit_select_all(&self, _sender: Option<&AnyObject>) {
            if let Some(document) = self.document_range() {
                self.choose(&self.new_range(document));
            }
        }
    }

    unsafe impl UIKeyInput for TextInputView {
        #[unsafe(method(hasText))]
        fn has_text(&self) -> bool {
            self.document_range().is_some_and(|range| !range.is_empty())
        }
        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: &NSString) {
            let text = text.to_string();
            if text == "\n" && self.press("enter") {
                return;
            }
            self.edit(|handler| handler.replace_text_in_range(None, &text));
        }
        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            // What waits was given to nothing yet, so it is the keyboard's own to take back.
            let is_kept = self.keyboard_waits() && self.hasText();
            if !is_kept && self.press("backspace") {
                return;
            }
            self.edit(|handler| {
                let Some(selection) = handler.selected_text_range(false) else { return; };
                let mut range = selection.range;
                if range.is_empty() {
                    let start = handler.text_input_editable_range().map_or(0, |range| range.start);
                    if range.start <= start { return; }
                    let Some(text) = read_text(handler, start..range.start) else { return; };
                    let Some(character) = composed_character_range(&text, text.length().saturating_sub(1)) else { return; };
                    range.start = start + character.start;
                }
                if allowed_range(handler, &range) {
                    handler.replace_text_in_range(Some(range), "");
                }
            });
        }
    }

    unsafe impl UITextInputTraits for TextInputView {
        #[unsafe(method(keyboardType))]
        fn keyboard_type(&self) -> UIKeyboardType {
            match self.ivars().keyboard.get().kind {
                KeyboardKind::Text => UIKeyboardType::Default,
                KeyboardKind::Numeric => UIKeyboardType::NumberPad,
                KeyboardKind::Decimal => UIKeyboardType::DecimalPad,
                KeyboardKind::Tel => UIKeyboardType::PhonePad,
                KeyboardKind::Email => UIKeyboardType::EmailAddress,
                KeyboardKind::Url => UIKeyboardType::URL,
                KeyboardKind::Search => UIKeyboardType::WebSearch,
            }
        }
        #[unsafe(method(isSecureTextEntry))]
        fn is_secure_text_entry(&self) -> bool { self.ivars().keyboard.get().secure }
        /// UIKit takes a field that says nothing of itself for one to sign in at, and offers Passwords over the keyboard.
        #[unsafe(method_id(textContentType))]
        fn text_content_type(&self) -> Option<Retained<UITextContentType>> {
            match self.ivars().keyboard.get() {
                Keyboard { secure: true, .. } => None,
                Keyboard { kind: KeyboardKind::Url, .. } => Some(unsafe { UITextContentTypeURL }.retain()),
                _ => Some(NSString::new()),
            }
        }
        #[unsafe(method(autocorrectionType))]
        fn autocorrection_type(&self) -> UITextAutocorrectionType {
            let secure = self.ivars().keyboard.get().secure;
            if self.ivars().configuration.borrow().autocorrect && !secure { UITextAutocorrectionType::Yes } else { UITextAutocorrectionType::No }
        }
        #[unsafe(method(autocapitalizationType))]
        fn autocapitalization_type(&self) -> UITextAutocapitalizationType {
            if self.ivars().keyboard.get().secure { return UITextAutocapitalizationType::None; }
            match self.ivars().configuration.borrow().autocapitalize {
                Autocapitalize::None => UITextAutocapitalizationType::None,
                Autocapitalize::Words => UITextAutocapitalizationType::Words,
                Autocapitalize::Sentences => UITextAutocapitalizationType::Sentences,
                Autocapitalize::Characters => UITextAutocapitalizationType::AllCharacters,
            }
        }
        #[unsafe(method(spellCheckingType))]
        fn spell_checking_type(&self) -> UITextSpellCheckingType {
            let secure = self.ivars().keyboard.get().secure;
            if self.ivars().configuration.borrow().suggestions && !secure { UITextSpellCheckingType::Yes } else { UITextSpellCheckingType::No }
        }
        #[unsafe(method(inlinePredictionType))]
        fn inline_prediction_type(&self) -> UITextInlinePredictionType {
            UITextInlinePredictionType::No
        }
        #[unsafe(method(smartQuotesType))]
        fn smart_quotes_type(&self) -> UITextSmartQuotesType {
            if self.takes_text_as_typed() { UITextSmartQuotesType::No } else { UITextSmartQuotesType::Yes }
        }
        #[unsafe(method(smartDashesType))]
        fn smart_dashes_type(&self) -> UITextSmartDashesType {
            if self.takes_text_as_typed() { UITextSmartDashesType::No } else { UITextSmartDashesType::Yes }
        }
        #[unsafe(method(smartInsertDeleteType))]
        fn smart_insert_delete_type(&self) -> UITextSmartInsertDeleteType {
            if self.takes_text_as_typed() { UITextSmartInsertDeleteType::No } else { UITextSmartInsertDeleteType::Yes }
        }
        #[unsafe(method(returnKeyType))]
        fn return_key_type(&self) -> UIReturnKeyType {
            match self.ivars().configuration.borrow().input_action {
                TextInputAction::Unspecified | TextInputAction::Enter | TextInputAction::Previous => UIReturnKeyType::Default,
                TextInputAction::Done => UIReturnKeyType::Done,
                TextInputAction::Go => UIReturnKeyType::Go,
                TextInputAction::Next => UIReturnKeyType::Next,
                TextInputAction::Search => UIReturnKeyType::Search,
                TextInputAction::Send => UIReturnKeyType::Send,
            }
        }
    }

    unsafe impl UITextInput for TextInputView {
        #[unsafe(method_id(textInRange:))]
        fn text_in_range(&self, range: &UITextRange) -> Option<Retained<NSString>> {
            (|| {
            let range = self.validated_range(range)?;
            self.with_handler(|handler| read_text(handler, range)).flatten()
            })()
        }
        #[unsafe(method(replaceRange:withText:))]
        fn replace_range(&self, range: &UITextRange, text: &NSString) {
            if let Some(range) = self.validated_range(range) {
                self.edit(|handler| {
                    if allowed_range(handler, &range) {
                        handler.replace_text_in_range(Some(range), &text.to_string());
                    }
                });
            }
        }
        #[unsafe(method_id(selectedTextRange))]
        fn selected_text_range(&self) -> Option<Retained<UITextRange>> {
            self.with_handler(|handler| {
                let selection = handler.selected_text_range(false)?;
                allowed_range(handler, &selection.range).then_some(selection)
            }).flatten().map(|selection| self.new_range(selection.range))
        }
        #[unsafe(method(setSelectedTextRange:))]
        fn set_selected_text_range(&self, range: Option<&UITextRange>) {
            if let Some(range) = range.and_then(|range| self.validated_range(range)) {
                let far_end = self.cut_far_end(&range);
                let range = reaching(range, far_end);
                self.edit(|handler| {
                    if allowed_range(handler, &range) { handler.set_selected_text_range(range); }
                });
            }
        }
        #[unsafe(method_id(markedTextRange))]
        fn marked_text_range(&self) -> Option<Retained<UITextRange>> {
            self.with_handler(|handler| {
                let range = handler.marked_text_range()?;
                allowed_range(handler, &range).then_some(range)
            }).flatten().map(|range| self.new_range(range))
        }
        #[unsafe(method_id(markedTextStyle))]
        fn marked_text_style(&self) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
            self.ivars().marked_style.borrow().clone()
        }
        #[unsafe(method(setMarkedTextStyle:))]
        unsafe fn set_marked_text_style(&self, style: Option<&NSDictionary<NSAttributedStringKey, AnyObject>>) {
            *self.ivars().marked_style.borrow_mut() = style.map(|style| style.copy());
        }
        #[unsafe(method(setMarkedText:selectedRange:))]
        fn set_marked_text(&self, text: Option<&NSString>, selection: NSRange) {
            let text = text.map(|text| text.to_string()).unwrap_or_default();
            let selection = checked_range(selection.location, selection.length, text.encode_utf16().count());
            self.edit(|handler| handler.replace_and_mark_text_in_range(None, &text, selection));
        }
        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) { self.edit(PlatformInputHandler::unmark_text); }
        #[unsafe(method_id(beginningOfDocument))]
        fn beginning_of_document(&self) -> Retained<UITextPosition> {
            self.new_position(self.document_range().map_or(0, |range| range.start))
        }
        #[unsafe(method_id(endOfDocument))]
        fn end_of_document(&self) -> Retained<UITextPosition> {
            self.new_position(self.document_range().map_or(0, |range| range.end))
        }
        #[unsafe(method_id(textRangeFromPosition:toPosition:))]
        fn text_range(&self, start: &UITextPosition, end: &UITextPosition) -> Option<Retained<UITextRange>> {
            (|| {
            let start = self.validated_offset(start)?;
            let end = self.validated_offset(end)?;
            Some(self.new_range(start.min(end)..start.max(end)))
            })()
        }
        #[unsafe(method_id(positionFromPosition:offset:))]
        fn position_offset(&self, position: &UITextPosition, offset: isize) -> Option<Retained<UITextPosition>> {
            (|| {
            let position = self.validated_offset(position)?;
            let range = self.document_range()?;
            let offset = checked_offset(position, offset, range.end)?;
            (offset >= range.start).then(|| self.new_position(offset))
            })()
        }
        #[unsafe(method_id(positionFromPosition:inDirection:offset:))]
        fn position_direction(&self, position: &UITextPosition, direction: UITextLayoutDirection, offset: isize) -> Option<Retained<UITextPosition>> {
            (|| {
            self.validated_offset(position)?;
            if direction == UITextLayoutDirection::Left {
                return self.positionFromPosition_offset(position, offset.checked_neg()?);
            }
            if direction == UITextLayoutDirection::Right {
                return self.positionFromPosition_offset(position, offset);
            }
            let rectangle = self.caretRectForPosition(position);
            let sign = if direction == UITextLayoutDirection::Up { -1.0 } else { 1.0 };
            self.closestPositionToPoint(CGPoint::new(rectangle.origin.x, rectangle.origin.y + rectangle.size.height * (0.5 + sign * offset as f64)))
            })()
        }
        #[unsafe(method(comparePosition:toPosition:))]
        fn compare_position(&self, position: &UITextPosition, other: &UITextPosition) -> NSComparisonResult {
            let (Some(position), Some(other)) = (self.validated_offset(position), self.validated_offset(other)) else {
                return NSComparisonResult::Same;
            };
            match position.cmp(&other) {
                std::cmp::Ordering::Less => NSComparisonResult::Ascending,
                std::cmp::Ordering::Equal => NSComparisonResult::Same,
                std::cmp::Ordering::Greater => NSComparisonResult::Descending,
            }
        }
        #[unsafe(method(offsetFromPosition:toPosition:))]
        fn offset_from_position(&self, start: &UITextPosition, end: &UITextPosition) -> isize {
            let (Some(start), Some(end)) = (
                self.validated_offset(start).and_then(|offset| isize::try_from(offset).ok()),
                self.validated_offset(end).and_then(|offset| isize::try_from(offset).ok()),
            ) else { return 0; };
            end.saturating_sub(start)
        }
        #[unsafe(method_id(inputDelegate))]
        fn input_delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> { self.ivars().delegate.borrow().load() }
        #[unsafe(method(setInputDelegate:))]
        fn set_input_delegate(&self, delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>) {
            *self.ivars().delegate.borrow_mut() = delegate.map(Weak::new).unwrap_or_default();
        }
        #[unsafe(method_id(tokenizer))]
        fn input_tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
            let tokenizer = unsafe { UITextInputStringTokenizer::initWithTextInput(UITextInputStringTokenizer::alloc(self.mtm()), self) };
            ProtocolObject::from_retained(tokenizer)
        }
        #[unsafe(method_id(positionWithinRange:farthestInDirection:))]
        fn farthest_position(&self, range: &UITextRange, direction: UITextLayoutDirection) -> Option<Retained<UITextPosition>> {
            (|| {
            let range = self.validated_range(range)?;
            let offset = if direction == UITextLayoutDirection::Left || direction == UITextLayoutDirection::Up { range.start } else { range.end };
            Some(self.new_position(offset))
            })()
        }
        #[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
        fn extending_range(&self, position: &UITextPosition, direction: UITextLayoutDirection) -> Option<Retained<UITextRange>> {
            (|| {
            let offset = self.validated_offset(position)?;
            let backwards = direction == UITextLayoutDirection::Left || direction == UITextLayoutDirection::Up;
            self.character_range(if backwards { offset.checked_sub(1)? } else { offset })
            })()
        }
        #[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
        fn base_writing_direction(&self, position: &UITextPosition, _direction: UITextStorageDirection) -> NSWritingDirection {
            if self.validated_offset(position).is_none() { return NSWritingDirection::Natural; }
            NSWritingDirection::Natural
        }
        #[unsafe(method(setBaseWritingDirection:forRange:))]
        fn set_base_writing_direction(&self, direction: NSWritingDirection, range: &UITextRange) {
            if self.validated_range(range).is_none() { return; }
            if direction != NSWritingDirection::Natural {
                log::warn!("GPUI input handlers do not support overriding paragraph writing direction");
            }
        }
        #[unsafe(method(firstRectForRange:))]
        fn first_rect(&self, range: &UITextRange) -> CGRect {
            self.ivars().window.draw_pending_frame();
            self.validated_range(range).and_then(|range| self.bounds(range)).unwrap_or(CGRect::ZERO)
        }
        #[unsafe(method(caretRectForPosition:))]
        fn caret_rect(&self, position: &UITextPosition) -> CGRect {
            self.ivars().window.draw_pending_frame();
            self.validated_offset(position)
                .and_then(|offset| self.bounds(offset..offset))
                .map(nonempty_caret_rect)
                .unwrap_or(CGRect::ZERO)
        }
        #[unsafe(method_id(selectionRectsForRange:))]
        fn selection_rects(&self, range: &UITextRange) -> Retained<NSArray<UITextSelectionRect>> {
            self.ivars().window.draw_pending_frame();
            (|| {
            let Some(range) = self.validated_range(range) else { return NSArray::new(); };
            let rectangles = self.shown_rows(range).into_iter().map(|row| {
                    let this = SelectionRect::alloc(self.mtm()).set_ivars(SelectionRectIvars {
                        rect: native_rect(row.bounds),
                        contains_start: row.contains_start,
                        contains_end: row.contains_end,
                    });
                    let this: Retained<SelectionRect> = unsafe { msg_send![super(this), init] };
                    this.into_super()
            }).collect::<Vec<_>>();
            NSArray::from_retained_slice(&rectangles)
            })()
        }
        #[unsafe(method_id(closestPositionToPoint:))]
        fn closest_position(&self, point: CGPoint) -> Option<Retained<UITextPosition>> {
            self.ivars().window.draw_pending_frame();
            self.with_handler(|handler| {
                let offset = handler.character_index_for_point(gpui::point(px(point.x as f32), px(point.y as f32)))?;
                allowed_range(handler, &(offset..offset)).then_some(offset)
            }).flatten()
                .map(|offset| self.new_position(offset))
        }
        #[unsafe(method_id(closestPositionToPoint:withinRange:))]
        fn closest_position_within_range(&self, point: CGPoint, range: &UITextRange) -> Option<Retained<UITextPosition>> {
            self.ivars().window.draw_pending_frame();
            (|| {
            let range = self.validated_range(range)?;
            let position = self.closestPositionToPoint(point)?;
            Some(self.new_position(self.validated_offset(&position)?.clamp(range.start, range.end)))
            })()
        }
        #[unsafe(method_id(characterRangeAtPoint:))]
        fn character_range_at_point(&self, point: CGPoint) -> Option<Retained<UITextRange>> {
            (|| {
                let position = self.closestPositionToPoint(point)?;
                self.character_range(self.validated_offset(&position)?)
            })()
        }
        #[unsafe(method_id(textInputView))]
        fn text_input_view(&self) -> Retained<UIView> {
            let view: &UIView = self;
            view.retain()
        }
    }

);

impl TextInputView {
    pub(super) fn new(frame: CGRect, main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(TextInputIvars {
            window: WindowReference::default(),
            input_field: Cell::new(None),
            session: RefCell::new(Rc::new(())),
            configuration: RefCell::new(TextInputConfiguration::default()),
            keyboard: Cell::new(Keyboard::default()),
            held_secret: Cell::new(false),
            delegate: RefCell::new(Weak::default()),
            marked_style: RefCell::new(None),
            keyboard_desired: Cell::new(false),
            keyboard_eligible: Cell::new(false),
            reconciling_responder: Cell::new(false),
            update_pending: Cell::new(false),
            configuration_changed: Cell::new(false),
            text_changed: Cell::new(false),
            known: RefCell::new(None),
            text_moves: Cell::new(false),
            frame: Cell::new(None),
            selection_moved: Cell::new(false),
            far_end: Cell::new(None),
            interaction: RefCell::new(UITextInteraction::textInteractionForMode(
                UITextInteractionMode::Editable,
                main_thread,
            )),
            no_keyboard: UIView::new(main_thread),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.attach_interaction();
        this
    }

    fn attach_interaction(&self) {
        let interaction = self.ivars().interaction.borrow().clone();
        let input: &UIResponder = self;
        unsafe { interaction.setTextInput(Some(input)) };
        self.addInteraction(ProtocolObject::from_ref(&*interaction));
    }

    fn is_read_only(&self) -> bool {
        self.ivars().configuration.borrow().read_only
    }

    /// UIKit's touch editing for the field as it is now. In text that is only read it selects and
    /// lays its handles, and offers nothing that would change it.
    fn follow_whether_it_is_only_read(&self) {
        let mode = match self.is_read_only() {
            true => UITextInteractionMode::NonEditable,
            false => UITextInteractionMode::Editable,
        };
        let laid = self.ivars().interaction.borrow().clone();
        if laid.textInteractionMode() == mode {
            return;
        }
        self.removeInteraction(ProtocolObject::from_ref(&*laid));
        self.ivars()
            .interaction
            .replace(UITextInteraction::textInteractionForMode(mode, self.mtm()));
        self.attach_interaction();
    }

    pub(super) fn set_window(&self, window: std::rc::Weak<IosWindowState>) {
        *self.ivars().window.0.borrow_mut() = window;
    }

    fn validated_offset(&self, position: &UITextPosition) -> Option<usize> {
        let position = position.downcast_ref::<TextPosition>()?;
        Rc::ptr_eq(&position.ivars().session, &self.session()).then_some(position.ivars().offset)
    }

    fn validated_range(&self, range: &UITextRange) -> Option<Range<usize>> {
        let range = range.downcast_ref::<TextRange>()?;
        Rc::ptr_eq(&range.ivars().session, &self.session()).then(|| range.ivars().range.clone())
    }

    fn new_position(&self, offset: usize) -> Retained<UITextPosition> {
        TextPosition::new(offset, self.session(), self.mtm())
    }

    fn new_range(&self, range: Range<usize>) -> Retained<UITextRange> {
        TextRange::new(range, self.session(), self.mtm())
    }

    /// What the positions UIKit is given hold on to. They stay good in another field only where that took
    /// over the very text UIKit has, which nobody can say while the text still waits to go into it.
    fn session(&self) -> Rc<()> {
        if self.ivars().text_moves.get() {
            let is_the_same = self.knows_the_text();
            if !is_the_same {
                self.invalidate_session();
            }
            self.ivars()
                .text_moves
                .set(is_the_same && self.keyboard_waits());
        }
        self.ivars().session.borrow().clone()
    }

    fn invalidate_session(&self) {
        // Retaining the token in native objects prevents identity reuse, even
        // after returning to a field or destroying and recreating a responder.
        *self.ivars().session.borrow_mut() = Rc::new(());
    }

    fn with_handler<R>(&self, callback: impl FnOnce(&mut PlatformInputHandler) -> R) -> Option<R> {
        self.ivars()
            .window
            .with_window(|window| window.with_input_handler(callback))
            .flatten()
    }

    fn document(&self) -> Option<Document> {
        self.ivars()
            .window
            .with_window(IosWindowState::document)
            .flatten()
    }

    /// Whether the text UIKit reads waits for the answer to a key, to go where that puts the focus.
    fn keyboard_waits(&self) -> bool {
        self.ivars()
            .window
            .with_window(IosWindowState::keyboard_waits)
            .unwrap_or(false)
    }

    fn knows_the_text(&self) -> bool {
        if self.ivars().known.borrow().is_none() {
            return false;
        }
        let now = self.document();
        *self.ivars().known.borrow() == now
    }

    /// Runs an edit of UIKit's own, which has the text as it leaves it, if it had it before.
    fn native<R>(&self, edit: impl FnOnce() -> R) -> R {
        let knew = self.knows_the_text();
        let result = edit();
        if knew {
            let edited = self.document();
            *self.ivars().known.borrow_mut() = edited;
            if self.keyboard_waits() {
                self.ivars().text_moves.set(true);
            }
        }
        result
    }

    /// Tells UIKit of the text where it has another. What its keyboard typed it has, also in the field that
    /// takes that over once a key is answered. Told of it again, the keyboard starts anew in the middle of a
    /// word: a syllable comes apart, and the correction of the first letters is laid over all that follows.
    fn tell_of_the_text(&self) {
        self.session();
        let now = self.document();
        let had = self.ivars().known.replace(now.clone());
        let (Some(now), Some(delegate)) = (now, self.inputDelegate()) else {
            return;
        };
        if had.as_ref() == Some(&now) {
            return;
        }
        let is_another = had.is_none_or(|had| had.editable != now.editable || had.text != now.text);
        let input = Some(ProtocolObject::from_ref(self));
        if is_another {
            delegate.textWillChange(input);
        }
        delegate.selectionWillChange(input);
        delegate.selectionDidChange(input);
        if is_another {
            delegate.textDidChange(input);
        }
    }

    fn edit(&self, callback: impl FnOnce(&mut PlatformInputHandler)) {
        self.native(|| {
            self.with_handler(|handler| {
                let selected = handler.selected_text_range(false);
                let marked = handler.marked_text_range();
                let selection_allowed =
                    selected.is_some_and(|selection| allowed_range(handler, &selection.range));
                let marked_allowed = marked.is_none_or(|range| allowed_range(handler, &range));
                if handler.query_accepts_focused_text_input() && selection_allowed && marked_allowed
                {
                    callback(handler);
                }
            })
        });
    }

    fn press(&self, key: &str) -> bool {
        let typing = self.with_handler(|handler| {
            handler.query_accepts_focused_text_input() && handler.marked_text_range().is_none()
        });
        if typing != Some(true) {
            return false;
        }
        self.native(|| {
            self.ivars()
                .window
                .with_window(|window| window.press(key))
                .unwrap_or(false)
        })
    }

    fn document_range(&self) -> Option<Range<usize>> {
        self.with_handler(document_range).flatten()
    }

    fn bounds(&self, range: Range<usize>) -> Option<CGRect> {
        self.with_handler(|handler| {
            if !allowed_range(handler, &range) {
                return None;
            }
            handler.bounds_for_range(range)
        })
        .flatten()
        .map(native_rect)
    }

    pub(super) fn set_text_frame(&self, frame: TextFrame) {
        let moved = self.ivars().frame.replace(Some(frame)) != Some(frame);
        if moved && self.shows_a_selection() {
            self.ivars().selection_moved.set(true);
            self.refresh_keyboard();
        }
    }

    fn tell_of_what_changed(&self) {
        if self.ivars().text_changed.replace(false) {
            self.tell_of_the_text();
        }
        if self.ivars().selection_moved.replace(false) {
            self.tell_of_the_move();
        }
        self.show_the_selection();
    }

    /// UIKit shows a selection only after a touch in the view. One that a program made in a field
    /// that is only read stays unshown until its display is turned on.
    fn show_the_selection(&self) {
        if !self.isFirstResponder() {
            return;
        }
        if !self.is_read_only() {
            return;
        }
        if !self.shows_a_selection() {
            return;
        }
        // The class is new in iOS 17, and naming it where there is none panics.
        if AnyClass::get(c"UITextSelectionDisplayInteraction").is_none() {
            return;
        }
        for interaction in self.interactions() {
            let object: &AnyObject = (*interaction).as_ref();
            if let Some(display) = object.downcast_ref::<UITextSelectionDisplayInteraction>() {
                display.setActivated(true);
            }
        }
    }

    /// Text being composed is the keyboard's, and a caret is not a selection.
    fn shows_a_selection(&self) -> bool {
        self.ivars()
            .known
            .borrow()
            .as_ref()
            .is_some_and(|text| !text.selected.is_empty() && text.marked.is_none())
    }

    /// UIKit draws a selection where it last asked for it, and asks again only when told of one.
    fn tell_of_the_move(&self) {
        if self.shows_a_selection() {
            self.telling_of_the_selection(|| {});
        }
    }

    fn telling_of_the_selection(&self, change: impl FnOnce()) {
        let input = Some(ProtocolObject::from_ref(self));
        let delegate = self.inputDelegate();
        if let Some(delegate) = &delegate {
            delegate.selectionWillChange(input);
        }
        change();
        if let Some(delegate) = &delegate {
            delegate.selectionDidChange(input);
        }
    }

    fn shown_rows(&self, range: Range<usize>) -> Vec<SelectedRow> {
        self.with_handler(|handler| {
            if !allowed_range(handler, &range) {
                return Vec::new();
            }
            let rows = handler.selection_bounds_for_range(range);
            rows_in_sight(rows, self.ivars().frame.get().map(|frame| frame.field))
        })
        .unwrap_or_default()
    }

    fn far_end_at(&self, point: CGPoint) -> Option<usize> {
        let selected = self
            .with_handler(|handler| handler.selected_text_range(false))
            .flatten()?
            .range;
        if selected.is_empty() {
            return None;
        }
        far_end(&self.shown_rows(selected.clone()), &selected, point)
    }

    /// The far end of the touched handle, where `read` has there only UIKit's reading of the other
    /// handle at the edge the field cuts the selection at. With both ends in sight UIKit reads both,
    /// and its answer stands as it is.
    fn cut_far_end(&self, read: &Range<usize>) -> Option<usize> {
        let far = self.ivars().far_end.get()?;
        if !self.shown_rows(far..far).is_empty() {
            return None;
        }
        let selected = self
            .with_handler(|handler| handler.selected_text_range(false))
            .flatten()?
            .range;
        let below = far > read.end;
        let end = if below { read.end } else { read.start };
        at_the_cut(
            &self.shown_rows(end..end),
            &self.shown_rows(selected),
            below,
        )
        .then_some(far)
    }

    fn character_range(&self, offset: usize) -> Option<Retained<UITextRange>> {
        let (document_range, text) = self.document_text()?;
        let character = composed_character_range(&text, offset.checked_sub(document_range.start)?)?;
        Some(self.new_range(
            (document_range.start + character.start)..(document_range.start + character.end),
        ))
    }

    fn document_text(&self) -> Option<(Range<usize>, Retained<NSString>)> {
        self.with_handler(|handler| {
            let range = document_range(handler)?;
            let text = read_text(handler, range.clone())?;
            Some((range, text))
        })
        .flatten()
    }

    fn word_at_caret(&self) -> Option<Retained<UITextRange>> {
        let caret = self
            .with_handler(|handler| handler.selected_text_range(false))
            .flatten()?
            .range
            .start;
        let caret = self.new_position(caret);
        let tokenizer = self.tokenizer();
        [
            UITextStorageDirection::Backward,
            UITextStorageDirection::Forward,
        ]
        .into_iter()
        .find_map(|direction| {
            tokenizer.rangeEnclosingPosition_withGranularity_inDirection(
                &caret,
                UITextGranularity::Word,
                direction.0,
            )
        })
    }

    fn choose(&self, range: &UITextRange) {
        self.telling_of_the_selection(|| self.setSelectedTextRange(Some(range)));
    }

    pub(super) fn set_keyboard_visible(&self, visible: bool) {
        self.ivars().keyboard_desired.set(visible);
        self.refresh_keyboard();
    }

    pub(super) fn set_input_field(&self, field: Option<gpui::FocusId>) {
        // Taking the handler during draw must not clear this identity: the
        // replacement adapter can still represent the same focused document.
        if self.ivars().input_field.replace(field) != field {
            self.ivars().far_end.set(None);
            self.ivars().text_moves.set(true);
            if field.is_some() {
                self.ivars().text_changed.set(true);
                self.set_keyboard_visible(true);
            }
        }
    }

    pub(super) fn refresh_keyboard(&self) {
        if self.ivars().update_pending.replace(true) {
            return;
        }
        // Draw temporarily takes the handler and owns the GPUI Window borrow.
        // A single deferred reconciliation observes its final state, never a
        // stale queued request to become first responder after focus was lost.
        unsafe {
            self.performSelector_withObject_afterDelay(sel!(reconcileTextInput), None, 0.0);
        }
    }

    /// A secret, and text its field takes no correction in, such as code.
    fn takes_text_as_typed(&self) -> bool {
        self.ivars().keyboard.get().secure || !self.ivars().configuration.borrow().autocorrect
    }

    pub(super) fn set_configuration(&self, configuration: &TextInputConfiguration) {
        if *self.ivars().configuration.borrow() == *configuration {
            return;
        }
        *self.ivars().configuration.borrow_mut() = configuration.clone();
        self.ivars().configuration_changed.set(true);
        self.refresh_keyboard();
    }

    pub(super) fn set_keyboard(&self, keyboard: Keyboard) {
        if self.ivars().keyboard.replace(keyboard) == keyboard {
            return;
        }
        if keyboard.secure {
            self.ivars().held_secret.set(true);
        }
        self.ivars().configuration_changed.set(true);
        self.refresh_keyboard();
    }

    /// UIKit takes a view that held a secret for a place to sign in until it leaves its window, and
    /// keeps Passwords over the keyboard, in place of suggestions, for every field after. It comes
    /// back beneath the web pages the app lays over the window. A stand-in types for it meanwhile, or
    /// the keyboard goes down and comes up again.
    fn leave_the_secret(&self) {
        let Some(parent) = self.superview() else {
            return;
        };
        if self.ivars().keyboard.get().secure || !self.ivars().held_secret.replace(false) {
            return;
        }
        let previous = self.ivars().reconciling_responder.replace(true);
        let stand_in = self.isFirstResponder().then(|| {
            let stand_in = Self::new(CGRect::ZERO, self.mtm());
            stand_in.ivars().keyboard_eligible.set(true);
            parent.addSubview(&stand_in);
            stand_in.becomeFirstResponder();
            stand_in
        });
        self.removeFromSuperview();
        parent.insertSubview_atIndex(self, 0);
        if let Some(stand_in) = stand_in {
            self.becomeFirstResponder();
            stand_in.removeFromSuperview();
        }
        self.ivars().reconciling_responder.set(previous);
    }

    pub(super) fn state_changed(&self, change: TextInputStateChange) {
        match change {
            TextInputStateChange::FocusGained => {
                self.ivars().text_changed.set(true);
                self.set_keyboard_visible(true);
            }
            TextInputStateChange::FocusLost => {
                self.invalidate_session();
                *self.ivars().known.borrow_mut() = None;
                self.ivars().input_field.set(None);
                self.set_keyboard_visible(false);
            }
            TextInputStateChange::SelectionChanged | TextInputStateChange::ContentChanged => {
                self.ivars().text_changed.set(true);
                self.refresh_keyboard();
            }
        }
    }
}

#[derive(Debug, PartialEq)]
struct SelectedRow {
    bounds: gpui::Bounds<gpui::Pixels>,
    contains_start: bool,
    contains_end: bool,
}

fn rows_in_sight(
    rows: Vec<gpui::Bounds<gpui::Pixels>>,
    field: Option<gpui::Bounds<gpui::Pixels>>,
) -> Vec<SelectedRow> {
    let in_sight = |row: gpui::Bounds<gpui::Pixels>| {
        let Some(field) = field else { return Some(row) };
        let shown = row.intersect(&field);
        let is_beside = row.right() < field.left() || row.left() > field.right();
        (!is_beside && shown.size.height > px(0.)).then_some(shown)
    };
    let mut visible: Vec<_> = rows
        .into_iter()
        .filter_map(in_sight)
        .map(|bounds| SelectedRow {
            bounds,
            contains_start: false,
            contains_end: false,
        })
        .collect();
    if let Some(first) = visible.first_mut() {
        first.contains_start = true;
    }
    if let Some(last) = visible.last_mut() {
        last.contains_end = true;
    }
    visible
}

/// The end of `selected` that a drag of the handle at `point` leaves where it is, or none where no
/// handle is there. A handle's knob is drawn past its row, above the first and below the last.
fn far_end(rows: &[SelectedRow], selected: &Range<usize>, point: CGPoint) -> Option<usize> {
    const TARGET: f64 = 44.;
    let away = |x: f64, y: f64| {
        let origin = CGPoint::new(x - TARGET / 2., y - TARGET / 2.);
        holds(CGRect::new(origin, CGSize::new(TARGET, TARGET)), point)
            .then(|| (point.x - x).hypot(point.y - y))
    };
    rows.iter()
        .flat_map(|row| {
            let CGRect { origin, size } = native_rect(row.bounds);
            let start = away(origin.x, origin.y).filter(|_| row.contains_start);
            let end = away(origin.x + size.width, origin.y + size.height);
            let end = end.filter(|_| row.contains_end);
            [
                start.map(|away| (away, selected.end)),
                end.map(|away| (away, selected.start)),
            ]
        })
        .flatten()
        .min_by(|one, other| one.0.total_cmp(&other.0))
        .map(|(_, far)| far)
}

/// Whether an end is read on the outermost selected row in sight on its side, or past it. A word
/// chosen afresh further in is not the cut's reading.
fn at_the_cut(caret: &[SelectedRow], selected: &[SelectedRow], below: bool) -> bool {
    let edge = if below {
        selected.last()
    } else {
        selected.first()
    };
    let (Some(caret), Some(edge)) = (caret.first(), edge) else {
        return true;
    };
    let middle = caret.bounds.center().y;
    if below {
        middle >= edge.bounds.top()
    } else {
        middle <= edge.bounds.bottom()
    }
}

/// Where a selection is longer than its field shows, UIKit reads the handle it is not dragging as
/// the letter at the cut edge. The field's own end stands there instead.
fn reaching(range: Range<usize>, far_end: Option<usize>) -> Range<usize> {
    match far_end {
        Some(far) if !range.is_empty() => range.start.min(far)..range.end.max(far),
        _ => range,
    }
}

fn native_rect(bounds: gpui::Bounds<gpui::Pixels>) -> CGRect {
    CGRect::new(
        CGPoint::new(f64::from(bounds.origin.x), f64::from(bounds.origin.y)),
        CGSize::new(f64::from(bounds.size.width), f64::from(bounds.size.height)),
    )
}

fn nonempty_caret_rect(mut rect: CGRect) -> CGRect {
    // GPUI can report a zero-width insertion location; UIKit needs a visible caret.
    rect.size.width = rect.size.width.max(1.);
    rect
}

thread_local! {
    static EDITED: Cell<Option<fn(EditItem)>> = const { Cell::new(None) };
}

/// Hands UIKit's cut, copy and paste of the focused text field to `edit`, which applies each as
/// the field's own action.
pub fn on_edit(edit: fn(EditItem)) {
    EDITED.set(Some(edit));
}

fn edited(item: EditItem) {
    if let Some(edit) = EDITED.get() {
        edit(item);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standard {
    Cut,
    Copy,
    Paste,
    Select,
    SelectAll,
}

fn standard_action(action: Sel) -> Option<Standard> {
    [
        (sel!(cut:), Standard::Cut),
        (sel!(copy:), Standard::Copy),
        (sel!(paste:), Standard::Paste),
        (sel!(select:), Standard::Select),
        (sel!(selectAll:), Standard::SelectAll),
    ]
    .into_iter()
    .find(|(named, _)| *named == action)
    .map(|(_, standard)| standard)
}

fn copied_for(keyboard: Keyboard) -> bool {
    let pasteboard = UIPasteboard::generalPasteboard();
    unsafe { pasteboard.hasStrings() || (keyboard.takes_pictures && pasteboard.hasImages()) }
}

struct FieldFacts {
    editable: bool,
    secure: bool,
    selection: Range<usize>,
    document: Range<usize>,
    pasteable: bool,
}

impl FieldFacts {
    fn offers(&self, action: Standard) -> bool {
        let selected = !self.selection.is_empty();
        let written = !self.document.is_empty();
        match action {
            Standard::Cut => self.editable && !self.secure && selected,
            Standard::Copy => !self.secure && selected,
            Standard::Paste => self.editable && self.pasteable,
            Standard::Select => !selected && written,
            Standard::SelectAll => written && self.selection != self.document,
        }
    }
}

fn holds(rect: CGRect, point: CGPoint) -> bool {
    let x = point.x - rect.origin.x;
    let y = point.y - rect.origin.y;
    (0.0..rect.size.width).contains(&x) && (0.0..rect.size.height).contains(&y)
}

fn contains_range(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.start <= inner.end && inner.end <= outer.end
}

/// All that UIKit can read of the text it types in.
#[derive(Clone, PartialEq)]
pub(crate) struct Document {
    pub(crate) editable: Range<usize>,
    pub(crate) text: Retained<NSString>,
    pub(crate) selected: Range<usize>,
    pub(crate) marked: Option<Range<usize>>,
}

impl Document {
    pub(crate) fn read(handler: &mut PlatformInputHandler) -> Option<Self> {
        let editable = document_range(handler)?;
        Some(Self {
            text: read_text(handler, editable.clone())?,
            selected: handler.selected_text_range(false)?.range,
            marked: handler.marked_text_range(),
            editable,
        })
    }
}

fn document_range(handler: &mut PlatformInputHandler) -> Option<Range<usize>> {
    handler
        .text_input_editable_range()
        .or_else(|| handler.text_length_utf16().map(|length| 0..length))
        .filter(|range| range.start <= range.end)
}

fn allowed_range(handler: &mut PlatformInputHandler, range: &Range<usize>) -> bool {
    document_range(handler).is_some_and(|editable| contains_range(&editable, range))
}

fn read_text(
    handler: &mut PlatformInputHandler,
    range: Range<usize>,
) -> Option<Retained<NSString>> {
    if !allowed_range(handler, &range) {
        return None;
    }
    let mut adjusted = None;
    let text = handler.text_for_range(range.clone(), &mut adjusted)?;
    // UIKit cannot represent an adjusted range alongside the returned string.
    // Do not shift the origin or expose text across an editable-region boundary.
    if adjusted.is_some_and(|adjusted| adjusted != range)
        || text.encode_utf16().count() != range.len()
    {
        return None;
    }
    Some(NSString::from_str(&text))
}

fn checked_range(location: usize, length: usize, document_length: usize) -> Option<Range<usize>> {
    let end = location.checked_add(length)?;
    (end <= document_length).then_some(location..end)
}

fn composed_character_range(text: &NSString, offset: usize) -> Option<Range<usize>> {
    // NSString uses UTF-16 and keeps surrogate pairs, combining marks, and
    // emoji sequences together. Check first: its API raises on an invalid index.
    if offset >= text.length() {
        return None;
    }
    let range = text.rangeOfComposedCharacterSequenceAtIndex(offset);
    checked_range(range.location, range.length, text.length())
}

fn checked_offset(position: usize, offset: isize, document_length: usize) -> Option<usize> {
    let position = position.checked_add_signed(offset)?;
    (position <= document_length).then_some(position)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn insertion_geometry_has_a_visible_caret_width() {
        let rect = nonempty_caret_rect(CGRect::new(CGPoint::new(12., 20.), CGSize::new(0., 30.)));
        assert_eq!(rect.origin, CGPoint::new(12., 20.));
        assert_eq!(rect.size, CGSize::new(1., 30.));
    }

    define_class!(
        #[unsafe(super = UIView)]
        #[thread_kind = MainThreadOnly]
        #[name = "GPUICompetingResponderTestView"]
        struct CompetingResponder;

        unsafe impl NSObjectProtocol for CompetingResponder {}

        impl CompetingResponder {
            #[unsafe(method(canBecomeFirstResponder))]
            fn can_become_first_responder(&self) -> bool { true }
        }
    );

    define_class!(
        #[unsafe(super = objc2_foundation::NSObject)]
        #[thread_kind = MainThreadOnly]
        #[name = "GPUITextInputTestDelegate"]
        #[ivars = RefCell<Vec<&'static str>>]
        struct InputDelegate;

        unsafe impl NSObjectProtocol for InputDelegate {}
        unsafe impl UITextInputDelegate for InputDelegate {
            #[unsafe(method(selectionWillChange:))]
            fn selection_will_change(&self, _input: Option<&ProtocolObject<dyn UITextInput>>) {
                self.ivars().borrow_mut().push("selection-will");
            }
            #[unsafe(method(selectionDidChange:))]
            fn selection_did_change(&self, _input: Option<&ProtocolObject<dyn UITextInput>>) {
                self.ivars().borrow_mut().push("selection-did");
            }
            #[unsafe(method(textWillChange:))]
            fn text_will_change(&self, _input: Option<&ProtocolObject<dyn UITextInput>>) {
                self.ivars().borrow_mut().push("text-will");
            }
            #[unsafe(method(textDidChange:))]
            fn text_did_change(&self, _input: Option<&ProtocolObject<dyn UITextInput>>) {
                self.ivars().borrow_mut().push("text-did");
            }
            #[unsafe(method(conversationContext:didChange:))]
            fn conversation_context_did_change(
                &self,
                _context: Option<&UIConversationContext>,
                _input: Option<&ProtocolObject<dyn UITextInput>>,
            ) {
                self.ivars().borrow_mut().push("conversation-did");
            }
        }
    );

    fn text_only_read_is_selected_without_a_keyboard_test(main_thread: MainThreadMarker) {
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let laid = || view.ivars().interaction.borrow().clone();
        let written = laid();
        assert_eq!(
            written.textInteractionMode(),
            UITextInteractionMode::Editable
        );
        assert!(view.inputView().is_none(), "UIKit's own keyboard");
        view.set_configuration(&TextInputConfiguration {
            read_only: true,
            ..TextInputConfiguration::default()
        });
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert_eq!(
            laid().textInteractionMode(),
            UITextInteractionMode::NonEditable
        );
        assert!(written.view().is_none(), "one touch editing at a time");
        assert!(
            view.inputView().is_some(),
            "an empty view in the keyboard's place"
        );
        view.set_configuration(&TextInputConfiguration::default());
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert_eq!(
            laid().textInteractionMode(),
            UITextInteractionMode::Editable
        );
        assert!(view.inputView().is_none());
    }

    fn a_selection_is_cut_to_its_field_and_held_at_its_edges_test() {
        let row = |top: f32| {
            gpui::Bounds::new(gpui::point(px(10.), px(top)), gpui::size(px(200.), px(20.)))
        };
        let field = gpui::Bounds::new(gpui::point(px(0.), px(130.)), gpui::size(px(300.), px(40.)));
        let rows = || [100., 120., 140., 160., 180.].map(row).to_vec();
        let held = |row: &SelectedRow| (row.contains_start, row.contains_end);
        let shown = rows_in_sight(rows(), Some(field));
        assert_eq!(shown.len(), 3, "the rows the field shows");
        assert_eq!(shown[0].bounds.top(), field.top(), "cut where the field is");
        assert_eq!(shown[2].bounds.bottom(), field.bottom());
        assert_eq!(held(&shown[0]), (true, false));
        assert_eq!(held(&shown[1]), (false, false));
        assert_eq!(held(&shown[2]), (false, true));
        assert_eq!(
            held(&rows_in_sight(vec![row(140.)], Some(field))[0]),
            (true, true)
        );
        let unplaced = rows_in_sight(rows(), None);
        assert_eq!(unplaced.len(), 5, "a field whose place is not known yet");
    }

    fn a_knob_drawn_past_its_field_is_touched_test() {
        let bounds = |x: f32, y: f32, width: f32| {
            gpui::Bounds::new(gpui::point(px(x), px(y)), gpui::size(px(width), px(21.)))
        };
        let field = gpui::Bounds::new(
            gpui::point(px(16.), px(691.)),
            gpui::size(px(358.), px(42.)),
        );
        let rows = vec![bounds(16., 691., 342.), bounds(16., 712., 234.)];
        let shown = rows_in_sight(rows, Some(field));
        let touched = |x: f64, y: f64| far_end(&shown, &(0..600), CGPoint::new(x, y)).is_some();
        assert!(touched(16., 685.), "above the start");
        assert!(touched(250., 737.), "below the end");
        assert!(!touched(250., 778.), "a button under it");
        assert!(!touched(130., 685.), "between the ends");
    }

    fn a_dragged_handle_leaves_the_far_end_where_the_field_has_it_test() {
        let bounds = |y: f32, width: f32| {
            gpui::Bounds::new(gpui::point(px(16.), px(y)), gpui::size(px(width), px(21.)))
        };
        let field = gpui::Bounds::new(
            gpui::point(px(16.), px(691.)),
            gpui::size(px(358.), px(42.)),
        );
        let above_to_below = vec![
            bounds(670., 342.),
            bounds(691., 342.),
            bounds(712., 234.),
            bounds(733., 200.),
        ];
        let shown = rows_in_sight(above_to_below, Some(field));
        let selected = 0..600;
        let end_handle = far_end(&shown, &selected, CGPoint::new(250., 737.));
        assert_eq!(end_handle, Some(0));
        assert_eq!(reaching(200..450, end_handle), 0..450, "the start stays");
        let start_handle = far_end(&shown, &selected, CGPoint::new(16., 685.));
        assert_eq!(start_handle, Some(600));
        assert_eq!(reaching(250..400, start_handle), 250..600, "the end stays");
        assert_eq!(reaching(600..650, Some(600)), 600..650, "dragged past it");
        assert_eq!(reaching(300..300, end_handle), 300..300, "a caret");
        assert_eq!(reaching(200..210, None), 200..210, "no handle touched");
        let caret = |y: f32| rows_in_sight(vec![bounds(y, 0.)], Some(field));
        assert!(at_the_cut(&caret(712.), &shown, true), "the cut below");
        assert!(at_the_cut(&caret(733.), &shown, true), "past the field");
        assert!(!at_the_cut(&caret(691.), &shown, true), "a word further in");
        assert!(at_the_cut(&caret(691.), &shown, false), "the cut above");
        assert!(at_the_cut(&caret(670.), &shown, false), "before the field");
        assert!(
            !at_the_cut(&caret(712.), &shown, false),
            "a word further in"
        );
    }

    #[allow(
        dead_code,
        reason = "called by the main-thread integration-test harness"
    )]
    pub(crate) fn native_protocol_smoke_test(main_thread: MainThreadMarker) {
        stale_native_objects_test(main_thread);
        edit_actions_follow_the_field_test(main_thread);
        field_move_is_not_echoed_test(main_thread);
        a_dragged_handle_keeps_its_point_test(main_thread);
        text_only_read_is_selected_without_a_keyboard_test(main_thread);
        a_selection_is_cut_to_its_field_and_held_at_its_edges_test();
        a_knob_drawn_past_its_field_is_touched_test();
        a_dragged_handle_leaves_the_far_end_where_the_field_has_it_test();
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let position = view.new_position(3);
        assert_eq!(view.validated_offset(&position), Some(3));
        let range = view.new_range(1..3);
        assert_eq!(view.validated_offset(&range.start()), Some(1));
        assert_eq!(view.validated_offset(&range.end()), Some(3));
        assert!(!range.isEmpty());
        assert!(view.new_range(3..3).isEmpty());

        let text = NSString::from_str("a😀e\u{301}👨‍👩‍👧‍👦");
        assert_eq!(composed_character_range(&text, 1), Some(1..3));
        assert_eq!(composed_character_range(&text, 2), Some(1..3));
        assert_eq!(composed_character_range(&text, 4), Some(3..5));
        assert_eq!(composed_character_range(&text, 6), Some(5..16));
        assert_eq!(composed_character_range(&text, 16), None);

        view.set_window(std::rc::Weak::new());
        assert!(!view.canBecomeFirstResponder());
        view.set_keyboard_visible(true);
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert!(!view.canBecomeFirstResponder());
        assert!(!view.hasText());
        assert!(view.selectedTextRange().is_none());
        assert!(view.markedTextRange().is_none());
        assert_eq!(view.validated_offset(&view.beginningOfDocument()), Some(0));
        assert_eq!(view.validated_offset(&view.endOfDocument()), Some(0));
        assert_eq!(
            view.offsetFromPosition_toPosition(&range.start(), &range.end()),
            2
        );
        assert_eq!(
            view.comparePosition_toPosition(&range.start(), &range.end()),
            NSComparisonResult::Ascending
        );
        assert!(
            view.textRangeFromPosition_toPosition(&range.end(), &range.start())
                .is_some()
        );
        view.tokenizer();
        let delegate = InputDelegate::alloc(main_thread).set_ivars(RefCell::default());
        let delegate: Retained<InputDelegate> = unsafe { msg_send![super(delegate), init] };
        view.setInputDelegate(Some(ProtocolObject::from_ref(&*delegate)));

        // Delegate queries may leave autoreleased references on the native pool.
        objc2::rc::autoreleasepool(|_| {
            let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
            let first_field = fields.insert(());
            let second_field = fields.insert(());
            view.set_input_field(Some(first_field));
            view.set_keyboard_visible(false);
            view.reconcile_text_input(sel!(reconcileTextInput));
            assert_eq!(view.ivars().input_field.get(), Some(first_field));
            view.set_input_field(Some(first_field));
            view.refresh_keyboard();
            view.reconcile_text_input(sel!(reconcileTextInput));
            assert!(!view.ivars().keyboard_desired.get());

            view.set_keyboard_visible(true);
            assert_eq!(view.ivars().input_field.get(), Some(first_field));
            assert!(view.ivars().keyboard_desired.get());

            view.set_input_field(Some(second_field));
            assert!(view.ivars().keyboard_desired.get());
            view.reconcile_text_input(sel!(reconcileTextInput));
            view.state_changed(TextInputStateChange::FocusLost);
            assert_eq!(view.ivars().input_field.get(), None);
            assert!(!view.ivars().keyboard_desired.get());
            assert!(delegate.ivars().borrow().is_empty(), "there was no text");
        });

        drop(delegate);
        assert!(view.inputDelegate().is_none());
        view.setMarkedText_selectedRange(Some(&text), NSRange::new(1, 2));
        view.unmarkText();
        view.set_configuration(&TextInputConfiguration {
            autocorrect: true,
            autocapitalize: Autocapitalize::Sentences,
            suggestions: true,
            input_action: TextInputAction::Search,
            ..TextInputConfiguration::default()
        });
        assert_eq!(view.keyboardType(), UIKeyboardType::Default);
        assert!(!view.isSecureTextEntry());
        let content_type = || -> Option<Retained<UITextContentType>> {
            unsafe { msg_send![&*view, textContentType] }
        };
        assert!(content_type().is_some_and(|says| says.is_empty()));
        assert_eq!(view.autocorrectionType(), UITextAutocorrectionType::Yes);
        assert_eq!(view.inlinePredictionType(), UITextInlinePredictionType::No);
        let caret: Retained<UIColor> = unsafe { msg_send![&*view, insertionPointColor] };
        assert_eq!(caret, UIColor::clearColor());
        assert_eq!(view.smartQuotesType(), UITextSmartQuotesType::Yes);
        assert_eq!(view.smartDashesType(), UITextSmartDashesType::Yes);
        assert_eq!(
            view.smartInsertDeleteType(),
            UITextSmartInsertDeleteType::Yes
        );
        let corrects = view.ivars().configuration.borrow().clone();
        view.set_configuration(&TextInputConfiguration {
            autocorrect: false,
            ..corrects.clone()
        });
        assert_eq!(view.smartQuotesType(), UITextSmartQuotesType::No);
        assert_eq!(view.smartDashesType(), UITextSmartDashesType::No);
        assert_eq!(
            view.smartInsertDeleteType(),
            UITextSmartInsertDeleteType::No
        );
        view.set_configuration(&corrects);
        view.set_keyboard(Keyboard {
            kind: KeyboardKind::Email,
            secure: true,
            takes_pictures: false,
        });
        assert_eq!(view.keyboardType(), UIKeyboardType::EmailAddress);
        assert!(view.isSecureTextEntry());
        assert!(content_type().is_none());
        view.set_keyboard(Keyboard {
            kind: KeyboardKind::Url,
            secure: false,
            takes_pictures: false,
        });
        assert_eq!(
            content_type().as_deref(),
            Some(unsafe { UITextContentTypeURL })
        );
        view.set_keyboard(Keyboard {
            kind: KeyboardKind::Email,
            secure: true,
            takes_pictures: false,
        });
        view.ivars().configuration_changed.set(false);
        view.set_keyboard(Keyboard {
            kind: KeyboardKind::Email,
            secure: true,
            takes_pictures: false,
        });
        assert!(!view.ivars().configuration_changed.get());
        assert_eq!(view.autocorrectionType(), UITextAutocorrectionType::No);
        assert_eq!(
            view.autocapitalizationType(),
            UITextAutocapitalizationType::None
        );
        assert_eq!(view.spellCheckingType(), UITextSpellCheckingType::No);
        assert_eq!(view.smartQuotesType(), UITextSmartQuotesType::No);
        assert_eq!(view.returnKeyType(), UIReturnKeyType::Search);
        view.set_keyboard_visible(false);
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert!(!view.canBecomeFirstResponder());

        #[allow(deprecated)] // The standalone protocol harness has no UIApplication scene.
        let window = UIWindow::initWithFrame(
            UIWindow::alloc(main_thread),
            CGRect::new(CGPoint::ZERO, CGSize::new(320., 480.)),
        );
        let controller = UIViewController::new(main_thread);
        controller.setView(Some(&view));
        window.setRootViewController(Some(&controller));
        window.makeKeyAndVisible();
        view.set_keyboard_visible(true);
        // This fixture has no GPUI handler; permit native responder activation
        // directly to isolate UIKit-driven resignation from document queries.
        view.ivars().keyboard_eligible.set(true);
        assert!(view.becomeFirstResponder());
        assert!(view.isFirstResponder());
        view.leave_the_secret();
        assert!(
            view.isFirstResponder(),
            "a secret keeps its place while it is typed"
        );
        let parent = view.superview().expect("the window shows the view");
        let above = UIView::new(main_thread);
        parent.insertSubview_atIndex(&above, 0);
        let beneath = |view: &TextInputView| {
            let shown = parent.subviews();
            shown.count() == 2 && std::ptr::eq(&*shown.objectAtIndex(0), &**view)
        };
        view.set_keyboard(Keyboard::default());
        assert!(!beneath(&view));
        view.leave_the_secret();
        assert!(
            beneath(&view),
            "it left and came back beneath the rest, and no stand-in stays"
        );
        assert!(view.isFirstResponder(), "it types on");
        assert!(view.ivars().keyboard_desired.get());
        parent.insertSubview_atIndex(&above, 0);
        view.leave_the_secret();
        assert!(!beneath(&view), "it leaves once for each secret");
        above.removeFromSuperview();
        assert!(view.resignFirstResponder());
        assert!(!view.isFirstResponder());
        assert!(
            !view.ivars().keyboard_desired.get(),
            "native resignation must cancel the outstanding keyboard request"
        );

        view.refresh_keyboard();
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert!(!view.ivars().keyboard_desired.get());
        assert!(!view.isFirstResponder());

        view.set_keyboard_visible(true);
        view.ivars().keyboard_eligible.set(true);
        assert!(view.becomeFirstResponder());
        let other = CompetingResponder::alloc(main_thread).set_ivars(());
        let other: Retained<CompetingResponder> =
            unsafe { msg_send![super(other), initWithFrame: CGRect::ZERO] };
        view.addSubview(&other);
        assert!(other.becomeFirstResponder());
        assert!(!view.isFirstResponder());
        assert!(!view.ivars().keyboard_desired.get());
        view.refresh_keyboard();
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert!(other.isFirstResponder());

        view.set_keyboard_visible(true);
        view.ivars().keyboard_eligible.set(true);
        assert!(view.becomeFirstResponder());
        // A temporary lack of an eligible handler during reconciliation must
        // not discard a still-pending application request to show the keyboard.
        view.reconcile_text_input(sel!(reconcileTextInput));
        assert!(!view.isFirstResponder());
        assert!(view.ivars().keyboard_desired.get());
        // Resigning an already inactive view must not cancel a queued request.
        view.resignFirstResponder();
        assert!(view.ivars().keyboard_desired.get());
        window.setHidden(true);
    }

    thread_local! {
        static PICKS: RefCell<Vec<EditItem>> = const { RefCell::new(Vec::new()) };
    }

    fn picked(item: EditItem) {
        PICKS.with_borrow_mut(|picks| picks.push(item));
    }

    fn edit_actions_follow_the_field_test(main_thread: MainThreadMarker) {
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let can = |action: Sel| unsafe { view.canPerformAction_withSender(action, None) };
        for action in [
            sel!(cut:),
            sel!(copy:),
            sel!(paste:),
            sel!(select:),
            sel!(selectAll:),
        ] {
            assert!(!can(action), "an edit action offered with no field");
        }
        assert!(
            !view.pointInside_withEvent(CGPoint::ZERO, None),
            "a touch taken with no field"
        );
        assert!(
            !view.canBecomeFirstResponder(),
            "the keyboard asked with no field"
        );

        let caret = FieldFacts {
            editable: true,
            secure: false,
            selection: 2..2,
            document: 0..5,
            pasteable: true,
        };
        for action in [Standard::Paste, Standard::Select, Standard::SelectAll] {
            assert!(caret.offers(action), "a caret's menu left out {action:?}");
        }
        for action in [Standard::Cut, Standard::Copy] {
            assert!(!caret.offers(action), "a caret has nothing to {action:?}");
        }
        let secret = FieldFacts {
            secure: true,
            selection: 0..5,
            ..caret
        };
        for action in [Standard::Cut, Standard::Copy, Standard::SelectAll] {
            assert!(
                !secret.offers(action),
                "a whole selected secret offered {action:?}"
            );
        }
        let empty = FieldFacts {
            editable: true,
            secure: false,
            selection: 0..0,
            document: 0..0,
            pasteable: false,
        };
        let every = [
            Standard::Cut,
            Standard::Copy,
            Standard::Paste,
            Standard::Select,
            Standard::SelectAll,
        ];
        for action in every {
            assert!(
                !empty.offers(action),
                "an empty field with nothing to paste offered {action:?}"
            );
        }

        on_edit(picked);
        let _: () = unsafe { msg_send![&*view, paste: None::<&AnyObject>] };
        assert_eq!(PICKS.with_borrow(Clone::clone), [EditItem::Paste]);
    }

    const ANOTHER_TEXT: [&str; 4] = ["text-will", "selection-will", "selection-did", "text-did"];

    fn told(main_thread: MainThreadMarker) -> (Retained<TextInputView>, Retained<InputDelegate>) {
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let delegate = InputDelegate::alloc(main_thread).set_ivars(RefCell::default());
        let delegate: Retained<InputDelegate> = unsafe { msg_send![super(delegate), init] };
        view.setInputDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        (view, delegate)
    }

    fn typed(text: &str) -> Document {
        let end = text.encode_utf16().count();
        Document {
            editable: 0..end,
            text: NSString::from_str(text),
            selected: end..end,
            marked: None,
        }
    }

    #[allow(
        dead_code,
        reason = "called by the main-thread integration-test harness"
    )]
    pub(crate) fn only_a_text_the_keyboard_has_not_is_told(
        main_thread: MainThreadMarker,
        window: std::rc::Weak<IosWindowState>,
        reads: impl Fn(Document),
        waits: impl Fn(bool),
    ) {
        let (view, delegate) = told(main_thread);
        view.set_window(window);
        let changes = |text: &str| {
            reads(typed(text));
            view.state_changed(TextInputStateChange::ContentChanged);
        };
        let hears = || {
            objc2::rc::autoreleasepool(|_| view.reconcile_text_input(sel!(reconcileTextInput)));
            delegate.ivars().take()
        };
        let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
        view.set_input_field(Some(fields.insert(())));
        changes("Oak 2");
        assert_eq!(hears(), ANOTHER_TEXT);

        // Return is pressed: what is typed waits, and is read, until the answer has put it in the line that opens.
        waits(true);
        view.native(|| changes(""));
        view.native(|| changes("l"));
        let word = view.new_range(0..1);
        changes("l");
        assert!(
            hears().is_empty(),
            "the keyboard's own letter came back to it"
        );
        view.set_input_field(Some(fields.insert(())));
        assert_eq!(view.validated_range(&word), Some(0..1));
        waits(false);
        view.state_changed(TextInputStateChange::ContentChanged);
        assert!(
            hears().is_empty(),
            "nor does it from the field that took it over"
        );
        assert_eq!(view.validated_range(&word), Some(0..1));

        changes("low");
        view.native(|| changes("lown"));
        assert_eq!(hears(), ANOTHER_TEXT, "a letter hides no change before it");
        reads(Document {
            selected: 0..0,
            ..typed("lown")
        });
        view.state_changed(TextInputStateChange::SelectionChanged);
        assert_eq!(hears(), ["selection-will", "selection-did"]);

        let word = view.new_range(0..1);
        reads(typed("birch"));
        view.set_input_field(Some(fields.insert(())));
        assert_eq!(view.validated_range(&word), None);
        assert_eq!(hears(), ANOTHER_TEXT);

        // Backspace at the start of a line joins it to the one above, and Return may be answered with nothing.
        for joins in [true, false] {
            waits(true);
            view.native(|| changes(""));
            view.native(|| changes("x"));
            let typed_in_the_wait = view.new_range(0..1);
            if joins {
                view.set_input_field(Some(fields.insert(())));
            }
            assert_eq!(view.validated_range(&typed_in_the_wait), Some(0..1));
            assert!(hears().is_empty());
            waits(false);
            changes("Oak 2x");
            assert_eq!(
                view.validated_range(&typed_in_the_wait),
                None,
                "a correction of the x would write over the O"
            );
            assert_eq!(hears(), ANOTHER_TEXT);
        }
    }

    #[allow(
        dead_code,
        reason = "called by the main-thread integration-test harness"
    )]
    pub(crate) fn a_shown_selection_is_told_again_where_its_text_moves(
        main_thread: MainThreadMarker,
        window: std::rc::Weak<IosWindowState>,
        reads: impl Fn(Document),
    ) {
        const ANOTHER_PLACE: [&str; 2] = ["selection-will", "selection-did"];
        let (view, delegate) = told(main_thread);
        view.set_window(window);
        let hears = || {
            objc2::rc::autoreleasepool(|_| view.reconcile_text_input(sel!(reconcileTextInput)));
            delegate.ivars().take()
        };
        let shown_at = |field: f32, text: f32| {
            let size = gpui::size(px(300.), px(80.));
            view.set_text_frame(TextFrame {
                field: gpui::Bounds::new(gpui::point(px(10.), px(field)), size),
                text: gpui::Bounds::new(gpui::point(px(10.), px(text)), size),
            });
        };
        let becomes = |document: Document| {
            reads(document);
            view.state_changed(TextInputStateChange::SelectionChanged);
        };
        let selected = || Document {
            selected: 0..3,
            ..typed("Oak 2")
        };

        // A sheet's field is read while the sheet is still below the window.
        shown_at(900., 900.);
        reads(selected());
        let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
        view.set_input_field(Some(fields.insert(())));
        assert_eq!(hears(), ANOTHER_TEXT);

        shown_at(400., 400.);
        assert_eq!(hears(), ANOTHER_PLACE, "the field slid up");
        shown_at(400., 370.);
        assert_eq!(hears(), ANOTHER_PLACE, "the text scrolled in its field");
        shown_at(400., 370.);
        assert!(hears().is_empty(), "a frame that moved nothing");

        shown_at(300., 270.);
        becomes(typed("Oak 2"));
        assert_eq!(hears(), ANOTHER_PLACE, "a caret took the selection's place");
        shown_at(200., 170.);
        assert!(hears().is_empty(), "a caret is no selection");

        becomes(Document {
            marked: Some(0..3),
            ..selected()
        });
        assert_eq!(hears(), ANOTHER_PLACE);
        shown_at(100., 70.);
        assert!(hears().is_empty(), "text being composed is left alone");
    }

    #[allow(
        dead_code,
        reason = "called by the main-thread integration-test harness"
    )]
    pub(crate) fn a_selection_made_by_code_is_shown(
        main_thread: MainThreadMarker,
        window: std::rc::Weak<IosWindowState>,
        reads: impl Fn(Document),
    ) {
        let (view, _delegate) = told(main_thread);
        view.set_window(window);
        #[allow(deprecated)] // The standalone protocol harness has no UIApplication scene.
        let screen = UIWindow::initWithFrame(
            UIWindow::alloc(main_thread),
            CGRect::new(CGPoint::ZERO, CGSize::new(320., 480.)),
        );
        let controller = UIViewController::new(main_thread);
        controller.setView(Some(&view));
        screen.setRootViewController(Some(&controller));
        screen.makeKeyAndVisible();
        let is_shown = || {
            view.interactions().iter().any(|interaction| {
                let object: &AnyObject = (*interaction).as_ref();
                object
                    .downcast_ref::<UITextSelectionDisplayInteraction>()
                    .is_some_and(|display| display.isActivated())
            })
        };
        let becomes = |selected: Range<usize>| {
            reads(Document {
                selected,
                ..typed("Oak 2")
            });
            view.state_changed(TextInputStateChange::SelectionChanged);
            view.tell_of_what_changed();
        };

        view.set_configuration(&TextInputConfiguration {
            read_only: true,
            ..TextInputConfiguration::default()
        });
        view.follow_whether_it_is_only_read();
        let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
        view.set_input_field(Some(fields.insert(())));
        view.ivars().keyboard_eligible.set(true);
        assert!(view.becomeFirstResponder());

        becomes(0..0);
        assert!(!is_shown(), "a caret is no selection");
        becomes(0..3);
        assert!(is_shown(), "selected by code, with no touch");
        screen.setHidden(true);
    }

    fn field_move_is_not_echoed_test(main_thread: MainThreadMarker) {
        let screen = CGRect::new(CGPoint::ZERO, CGSize::new(400., 800.));
        let (view, delegate) = told(main_thread);
        view.setFrame(screen);
        let field = gpui::Bounds::new(
            gpui::point(px(10.), px(500.)),
            gpui::size(px(300.), px(40.)),
        );
        view.set_text_frame(TextFrame { field, text: field });
        objc2::rc::autoreleasepool(|_| view.reconcile_text_input(sel!(reconcileTextInput)));
        let moved = gpui::Bounds::new(
            gpui::point(px(10.), px(200.)),
            gpui::size(px(300.), px(80.)),
        );
        let scrolled = gpui::Bounds::new(
            gpui::point(px(-40.), px(200.)),
            gpui::size(px(300.), px(80.)),
        );
        view.set_text_frame(TextFrame {
            field: moved,
            text: scrolled,
        });
        objc2::rc::autoreleasepool(|_| view.reconcile_text_input(sel!(reconcileTextInput)));
        assert!(
            delegate.ivars().borrow().is_empty(),
            "a field move reached the keyboard: {:?}",
            delegate.ivars().borrow()
        );
        assert_eq!(
            view.ivars().frame.get().map(|frame| frame.field),
            Some(moved)
        );
    }

    fn a_dragged_handle_keeps_its_point_test(main_thread: MainThreadMarker) {
        let screen = CGRect::new(CGPoint::ZERO, CGSize::new(390., 844.));
        let view = TextInputView::new(screen, main_thread);
        let field = gpui::Bounds::new(
            gpui::point(px(16.), px(691.)),
            gpui::size(px(358.), px(42.)),
        );
        view.set_text_frame(TextFrame { field, text: field });
        let input: Retained<UIView> = unsafe { msg_send![&*view, textInputView] };
        let finger = CGPoint::new(120., 724.);
        let there = input.convertPoint_fromView(finger, Some(&view));
        assert_eq!(there, finger, "UIKit asks about the point in either view");
        let size = input.bounds().size;
        assert!(
            there.x < size.width && there.y < size.height,
            "UIKit holds the point between zero and this size"
        );
    }

    fn stale_native_objects_test(main_thread: MainThreadMarker) {
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
        let first = fields.insert(());
        let second = fields.insert(());
        view.set_input_field(Some(first));
        let old_start = view.beginningOfDocument();
        let old_range = view.new_range(1..3);
        assert_eq!(view.validated_range(&old_range), Some(1..3));
        assert!(contains_range(&(0..4), &(1..3)));

        // Both documents have the same UTF-16 extent: bounds checks alone
        // cannot distinguish the old A range from a valid B range.
        view.set_input_field(Some(second));
        assert_eq!(
            view.validated_range(&old_range),
            None,
            "A range must be rejected immediately on switching to equally-sized B"
        );
        assert!(
            view.textRangeFromPosition_toPosition(&old_start, &view.endOfDocument())
                .is_none(),
            "the native protocol must reject a stale position before reconciliation"
        );
        let fresh_start = view.beginningOfDocument();
        let fresh_range = view.new_range(1..3);
        assert_eq!(view.validated_offset(&fresh_start), Some(0));
        assert_eq!(view.validated_range(&fresh_range), Some(1..3));
        assert_eq!(view.validated_offset(&old_range.start()), None);
        assert_eq!(view.validated_offset(&old_range.end()), None);
        assert_eq!(
            view.comparePosition_toPosition(&old_range.start(), &fresh_start),
            NSComparisonResult::Same
        );
        assert_eq!(
            view.offsetFromPosition_toPosition(&old_range.start(), &fresh_start),
            0
        );
        assert!(
            view.positionWithinRange_farthestInDirection(&old_range, UITextLayoutDirection::Right)
                .is_none()
        );
        assert!(
            view.positionWithinRange_farthestInDirection(
                &fresh_range,
                UITextLayoutDirection::Right
            )
            .is_some()
        );
        assert!(
            view.positionFromPosition_inDirection_offset(
                &old_start,
                UITextLayoutDirection::Down,
                1
            )
            .is_none()
        );
        assert!(
            view.textRangeFromPosition_toPosition(&fresh_start, &view.endOfDocument())
                .is_some()
        );
        view.set_input_field(Some(first));
        assert_eq!(
            view.validated_range(&old_range),
            None,
            "A→B→A must not revive A objects"
        );
        assert_eq!(view.validated_offset(&old_start), None);
        let returned_start = view.beginningOfDocument();
        let returned_range = view.new_range(1..3);
        view.set_input_field(Some(first));
        view.state_changed(TextInputStateChange::ContentChanged);
        assert_eq!(view.validated_offset(&returned_start), Some(0));
        assert_eq!(view.validated_range(&returned_range), Some(1..3));
        view.state_changed(TextInputStateChange::FocusLost);
        assert_eq!(view.validated_offset(&returned_start), None);
        assert_eq!(view.validated_range(&returned_range), None);
        let foreign = TextInputView::new(CGRect::ZERO, main_thread);
        assert_eq!(foreign.validated_offset(&view.beginningOfDocument()), None);
        assert_eq!(foreign.validated_range(&view.new_range(1..3)), None);
        assert!(
            foreign
                .textRangeFromPosition_toPosition(
                    &view.beginningOfDocument(),
                    &foreign.endOfDocument()
                )
                .is_none()
        );
    }

    #[allow(
        dead_code,
        reason = "called by the main-thread integration-test harness"
    )]
    pub(crate) fn stale_objects_do_not_route_to_handler(
        main_thread: MainThreadMarker,
        handler_queries: impl Fn() -> usize,
    ) {
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
        view.set_input_field(Some(fields.insert(())));
        let old_range = view.new_range(1..3);
        let old_position = old_range.start();
        view.set_input_field(Some(fields.insert(())));
        let queries_before = handler_queries();
        let replacement = NSString::from_str("x");
        view.replaceRange_withText(&old_range, &replacement);
        view.setSelectedTextRange(Some(&old_range));
        assert!(view.textInRange(&old_range).is_none());
        assert_eq!(view.firstRectForRange(&old_range), CGRect::ZERO);
        assert_eq!(view.caretRectForPosition(&old_position), CGRect::ZERO);
        assert!(view.selectionRectsForRange(&old_range).is_empty());
        assert!(view.positionFromPosition_offset(&old_position, 1).is_none());
        assert!(
            view.characterRangeByExtendingPosition_inDirection(
                &old_position,
                UITextLayoutDirection::Right
            )
            .is_none()
        );
        assert!(
            view.closestPositionToPoint_withinRange(CGPoint::ZERO, &old_range)
                .is_none()
        );
        assert_eq!(
            handler_queries(),
            queries_before,
            "stale mutations and reads must be rejected before resolving B's handler"
        );

        // The fixture has no GPUI document, but counts attempts to resolve one.
        // Fresh mutations must reach that boundary, so an absent-handler no-op
        // cannot make the stale-object assertion pass vacuously.
        let fresh_range = view.new_range(1..3);
        view.replaceRange_withText(&fresh_range, &replacement);
        assert_eq!(handler_queries(), queries_before + 1);
        view.setSelectedTextRange(Some(&fresh_range));
        assert_eq!(handler_queries(), queries_before + 2);
    }

    #[allow(
        dead_code,
        reason = "called by the main-thread integration-test harness"
    )]
    pub(crate) fn geometry_reads_draw_first(
        main_thread: MainThreadMarker,
        reads: impl Fn() -> Vec<&'static str>,
    ) {
        let view = TextInputView::new(CGRect::ZERO, main_thread);
        let mut fields = slotmap::SlotMap::<gpui::FocusId, ()>::with_key();
        view.set_input_field(Some(fields.insert(())));
        let range = view.new_range(0..1);
        reads();

        view.caretRectForPosition(&range.end());
        assert_eq!(reads(), ["draw", "window"]);
        view.firstRectForRange(&range);
        assert_eq!(reads(), ["draw", "window"]);
        view.selectionRectsForRange(&range);
        assert_eq!(reads(), ["draw", "window"]);
        view.closestPositionToPoint(CGPoint::ZERO);
        assert_eq!(reads(), ["draw", "window"]);
    }

    #[test]
    fn utf16_ranges_and_offsets() {
        assert!(contains_range(&(4..8), &(4..4)));
        assert!(contains_range(&(4..8), &(8..8)));
        assert!(!contains_range(&(4..8), &(3..5)));
        assert!(!contains_range(&(4..8), &(7..9)));
        let reversed_range = Range { start: 6, end: 5 };
        assert!(!contains_range(&(4..8), &reversed_range));
        let length = "a😀e\u{301}".encode_utf16().count();
        assert_eq!(length, 5);
        assert_eq!(checked_range(1, 2, length), Some(1..3));
        assert_eq!(checked_range(length, 0, length), Some(length..length));
        assert_eq!(checked_range(usize::MAX, 1, length), None);
        assert_eq!(checked_range(4, 2, length), None);
        assert_eq!(checked_offset(3, -2, length), Some(1));
        assert_eq!(checked_offset(0, -1, length), None);
        assert_eq!(checked_offset(length, 1, length), None);
        assert_eq!(checked_offset(0, isize::MIN, length), None);
    }
}
