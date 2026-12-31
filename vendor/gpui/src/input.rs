use crate::{
    App, Bounds, ClipboardItem, Context, Entity, InputHandler, Pixels, TextInputConfiguration,
    UTF16Selection, Window,
};
use std::ops::Range;

/// Implement this trait to allow views to handle textual input when implementing an editor, field, etc.
///
/// Once your view implements this trait, you can use it to construct an [`ElementInputHandler<V>`].
/// This input handler can then be assigned during paint by calling [`Window::handle_input`].
///
/// Dismissing the software keyboard can leave the component focused. Call
/// [`Window::request_virtual_keyboard`] from an editing gesture, such as tapping
/// the field, to reopen it; repainting alone should not undo a dismissal.
///
/// After application-driven edits or selection changes, also call
/// [`Window::notify_text_input_changed`] or [`Window::notify_text_selection_changed`]
/// so native text services can invalidate their state.
///
/// UIKit text input also needs `text_length_utf16` (or a bounded
/// `text_input_editable_range`) and native selection updates through
/// `set_selected_text_range`. Supply `selection_bounds_for_range` for native
/// selection rectangles; it should return line/run fragments in one batch.
///
/// See [`InputHandler`] for details on how to implement each method.
pub trait EntityInputHandler: 'static + Sized {
    /// See [`InputHandler::text_for_range`] for details
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String>;

    /// See [`InputHandler::selected_text_range`] for details
    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection>;

    /// See [`InputHandler::marked_text_range`] for details
    fn marked_text_range(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>>;

    /// See [`InputHandler::unmark_text`] for details
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// See [`InputHandler::paste`] for details
    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    /// See [`InputHandler::replace_text_in_range`] for details
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// See [`InputHandler::replace_and_mark_text_in_range`] for details
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// See [`InputHandler::bounds_for_range`] for details
    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>>;

    /// See [`InputHandler::selection_bounds_for_range`] for details.
    fn selection_bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        Vec::new()
    }

    /// See [`InputHandler::character_index_for_point`] for details
    fn character_index_for_point(
        &mut self,
        point: crate::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize>;

    /// See [`InputHandler::set_selected_text_range`] for details
    fn set_selected_text_range(
        &mut self,
        _range_utf16: Range<usize>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    /// See [`InputHandler::text_length_utf16`] for details
    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    /// See [`InputHandler::accepts_text_input`] for details
    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        true
    }

    /// See [`InputHandler::text_input_configuration`] for details
    fn text_input_configuration(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration::default()
    }

    /// See [`InputHandler::text_input_editable_range`] for details
    fn text_input_editable_range(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }
}

/// The canonical implementation of [`crate::PlatformInputHandler`]. Call [`Window::handle_input`]
/// with an instance during your element's paint.
pub struct ElementInputHandler<V> {
    view: Entity<V>,
    element_bounds: Bounds<Pixels>,
}

impl<V: 'static> ElementInputHandler<V> {
    /// Used in [`Element::paint`][element_paint] with the element's bounds, a `Window`, and a `App` context.
    ///
    /// [element_paint]: crate::Element::paint
    pub fn new(element_bounds: Bounds<Pixels>, view: Entity<V>) -> Self {
        ElementInputHandler {
            view,
            element_bounds,
        }
    }
}

impl<V: EntityInputHandler> InputHandler for ElementInputHandler<V> {
    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        self.view.update(cx, |view, cx| {
            view.selected_text_range(ignore_disabled_input, window, cx)
        })
    }

    fn marked_text_range(&mut self, window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.view
            .update(cx, |view, cx| view.marked_text_range(window, cx))
    }

    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.view.update(cx, |view, cx| {
            view.text_for_range(range_utf16, adjusted_range, window, cx)
        })
    }

    fn replace_text_in_range(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            view.replace_text_in_range(replacement_range, text, window, cx)
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(
                range_utf16,
                new_text,
                new_selected_range,
                window,
                cx,
            )
        });
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.unmark_text(window, cx));
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut App) {
        self.view
            .update(cx, |view, cx| view.paste(item, window, cx));
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.view.update(cx, |view, cx| {
            view.bounds_for_range(range_utf16, self.element_bounds, window, cx)
        })
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        self.view.update(cx, |view, cx| {
            view.selection_bounds_for_range(range_utf16, self.element_bounds, window, cx)
        })
    }

    fn character_index_for_point(
        &mut self,
        point: crate::Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        self.view.update(cx, |view, cx| {
            view.character_index_for_point(point, window, cx)
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            view.set_selected_text_range(range_utf16, window, cx)
        })
    }

    fn element_bounds(&mut self, _window: &mut Window, _cx: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.element_bounds)
    }

    fn text_length_utf16(&mut self, window: &mut Window, cx: &mut App) -> Option<usize> {
        self.view
            .update(cx, |view, cx| view.text_length_utf16(window, cx))
    }

    fn accepts_text_input(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.view
            .update(cx, |view, cx| view.accepts_text_input(window, cx))
    }

    fn prefers_ime_for_printable_keys(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.view
            .update(cx, |view, cx| view.accepts_text_input(window, cx))
    }

    fn text_input_configuration(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> TextInputConfiguration {
        self.view
            .update(cx, |view, cx| view.text_input_configuration(window, cx))
    }

    fn text_input_editable_range(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Range<usize>> {
        self.view
            .update(cx, |view, cx| view.text_input_editable_range(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AnyWindowHandle, AppContext as _, FocusHandle, InteractiveElement as _, IntoElement,
        KeyDownEvent, KeyboardHold, Keystroke, MouseButton, MouseMoveEvent, ParentElement as _,
        PlatformInput, Render, StatefulInteractiveElement as _, Styled as _, TestAppContext,
        TextInputAction, TextInputStateChange, TouchEvent, TouchPhase, canvas, div, point, px,
    };
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[gpui::test]
    fn text_input_configuration_and_focus_state_are_forwarded_on_change(cx: &mut TestAppContext) {
        let custom = TextInputConfiguration {
            autocorrect: true,
            input_action: TextInputAction::Send,
            ..Default::default()
        };
        let window = cx.add_window({
            let custom = custom.clone();
            move |_, cx| ConfigurationTestView {
                focus_handle: cx.focus_handle(),
                configuration: custom,
                accepts_text_input: true,
            }
        });
        let view = window.root(cx).unwrap();
        let test_window = cx.test_window(window.into());
        let window = AnyWindowHandle::from(window);
        let draw = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
        };

        // Nothing is focused, so the platform learns the default configuration.
        draw(cx);
        assert_eq!(
            test_window.text_input_configurations(),
            vec![TextInputConfiguration::default()]
        );
        assert!(test_window.text_input_state_changes().is_empty());

        // Focusing the view routes its configuration to the platform.
        cx.update_window(window, |_, window, cx| {
            let focus_handle = view.read(cx).focus_handle.clone();
            window.focus(&focus_handle, cx);
        })
        .unwrap();
        draw(cx);
        assert_eq!(
            test_window.text_input_configurations(),
            vec![TextInputConfiguration::default(), custom.clone()]
        );
        assert_eq!(
            test_window.text_input_state_changes(),
            vec![TextInputStateChange::FocusGained]
        );

        // Redrawing without a change forwards nothing.
        draw(cx);
        assert_eq!(test_window.text_input_configurations().len(), 2);
        assert_eq!(test_window.text_input_state_changes().len(), 1);

        // Changing the configuration forwards the new value.
        let updated = TextInputConfiguration {
            suggestions: true,
            ..custom
        };
        view.update(cx, {
            let updated = updated.clone();
            |view, cx| {
                view.configuration = updated;
                cx.notify();
            }
        });
        draw(cx);
        assert_eq!(
            test_window.text_input_configurations().last(),
            Some(&updated)
        );
        assert_eq!(test_window.text_input_configurations().len(), 3);
        assert_eq!(test_window.text_input_state_changes().len(), 1);

        // Losing focus reverts the platform to the default configuration.
        cx.update_window(window, |_, window, cx| window.blur(cx))
            .unwrap();
        draw(cx);
        assert_eq!(
            test_window.text_input_configurations().last(),
            Some(&TextInputConfiguration::default())
        );
        assert_eq!(test_window.text_input_configurations().len(), 4);
        assert_eq!(
            test_window.text_input_state_changes(),
            vec![
                TextInputStateChange::FocusGained,
                TextInputStateChange::FocusLost
            ]
        );
    }

    #[gpui::test]
    fn text_notifications_require_a_focused_input_and_track_field_changes(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| ConfigurationTestView {
            focus_handle: cx.focus_handle(),
            configuration: TextInputConfiguration::default(),
            accepts_text_input: true,
        });
        let view = window.root(cx).unwrap();
        let mut test_window = cx.test_window(window.into());
        let window = AnyWindowHandle::from(window);
        let first_focus = view.read_with(cx, |view, _| view.focus_handle.clone());
        cx.update_window(window, |_, window, cx| {
            window.focus(&first_focus, cx);
            window.draw(cx).clear(cx);
            window.notify_text_input_changed(&first_focus);
            window.notify_text_selection_changed(&first_focus);
        })
        .unwrap();

        use crate::PlatformWindow as _;
        let mut installed_handler = test_window.take_input_handler().unwrap();
        assert!(installed_handler.query_accepts_focused_text_input());
        assert_eq!(installed_handler.focus_id(), Some(first_focus.id));
        let second_focus = cx
            .update_window(window, |_, window, cx| {
                let second_focus = view.update(cx, |view, cx| {
                    view.focus_handle = cx.focus_handle();
                    cx.notify();
                    view.focus_handle.clone()
                });
                window.focus(&second_focus, cx);
                second_focus
            })
            .unwrap();
        assert!(!installed_handler.query_accepts_focused_text_input());
        test_window.set_input_handler(installed_handler);
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.notify_text_input_changed(&first_focus);
        })
        .unwrap();
        assert_eq!(
            test_window.text_input_state_changes(),
            [
                TextInputStateChange::FocusGained,
                TextInputStateChange::ContentChanged,
                TextInputStateChange::SelectionChanged,
            ]
        );

        let installed_handler = test_window.take_input_handler().unwrap();
        assert_eq!(installed_handler.focus_id(), Some(second_focus.id));
        test_window.set_input_handler(installed_handler);
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.notify_text_selection_changed(&second_focus);
        })
        .unwrap();

        view.update(cx, |view, cx| {
            view.accepts_text_input = false;
            cx.notify();
        });
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.notify_text_input_changed(&second_focus);
            window.notify_text_selection_changed(&second_focus);
            let ordinary_focus = cx.focus_handle();
            window.focus(&ordinary_focus, cx);
            window.draw(cx).clear(cx);
            window.notify_text_input_changed(&ordinary_focus);
        })
        .unwrap();
        assert_eq!(
            test_window.text_input_state_changes(),
            [
                TextInputStateChange::FocusGained,
                TextInputStateChange::ContentChanged,
                TextInputStateChange::SelectionChanged,
                TextInputStateChange::SelectionChanged,
                TextInputStateChange::FocusLost,
            ]
        );
    }

    /// What the platform is told of a field typed in once `pressed` gave the focus to a control: before that is
    /// answered, and after an answer that gives the field its focus back or not. Until it is answered the
    /// platform `still_types` in the field, whether a frame was drawn since or not.
    fn told_of_a_press(
        pressed: PlatformInput,
        still_types: bool,
        is_given_back: bool,
        cx: &mut TestAppContext,
    ) -> [Vec<TextInputStateChange>; 2] {
        let window = cx.add_window(|_, cx| ConfigurationTestView {
            focus_handle: cx.focus_handle(),
            configuration: TextInputConfiguration::default(),
            accepts_text_input: true,
        });
        let view = window.root(cx).unwrap();
        let field = view.read_with(cx, |view, _| view.focus_handle.clone());
        let mut test_window = cx.test_window(window.into());
        let window = AnyWindowHandle::from(window);
        let hold = cx
            .update_window(window, |_, window, cx| {
                window.focus(&field, cx);
                window.draw(cx).clear(cx);
                window.dispatch_event(pressed, cx);
                let hold = window.hold_keyboard(cx);
                let control = cx.focus_handle();
                window.focus(&control, cx);
                assert_eq!(window.types_in(&field), still_types, "before a frame");
                window.draw(cx).clear(cx);
                assert!(control.is_focused(window));
                hold
            })
            .unwrap();
        use crate::PlatformWindow as _;
        let types = test_window.take_input_handler().map(|mut handler| {
            let types = handler.query_accepts_focused_text_input();
            test_window.set_input_handler(handler);
            types
        });
        assert_eq!(types, still_types.then_some(true));
        let while_it_is_out = test_window.text_input_state_changes();
        if is_given_back {
            cx.update_window(window, |_, window, cx| window.focus(&field, cx))
                .unwrap();
        }
        drop(hold);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        assert_eq!(test_window.take_input_handler().is_some(), is_given_back);
        [while_it_is_out, test_window.text_input_state_changes()]
    }

    #[gpui::test]
    fn a_field_a_finger_or_a_key_takes_the_focus_from_is_typed_in_until_that_is_answered(
        cx: &mut TestAppContext,
    ) {
        use TextInputStateChange::{ContentChanged, FocusGained, FocusLost};
        let finger = PlatformInput::Touch(TouchEvent::default());
        let enter = PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
        for pressed in [finger, enter] {
            let told = told_of_a_press(pressed.clone(), true, true, cx);
            assert_eq!(told, [vec![FocusGained], vec![FocusGained, ContentChanged]]);
            let told = told_of_a_press(pressed, true, false, cx);
            assert_eq!(told, [vec![FocusGained], vec![FocusGained, FocusLost]]);
        }
        let mouse = PlatformInput::MouseMove(MouseMoveEvent::default());
        let told = told_of_a_press(mouse, false, true, cx);
        let lost = vec![FocusGained, FocusLost];
        let gained = vec![FocusGained, ContentChanged];
        assert_eq!(told, [lost.clone(), [lost, gained].concat()]);
    }

    /// A field that goes from the window, and gives up the focus only as the frame without it is drawn.
    struct FieldThatGoes {
        field: Entity<ConfigurationTestView>,
        heir: FocusHandle,
        is_gone: bool,
    }

    impl Render for FieldThatGoes {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let heir = self.is_gone.then(|| self.heir.clone());
            let gives_it_up = move |_, _, window: &mut Window, cx: &mut App| {
                if let Some(heir) = heir {
                    window.focus(&heir, cx);
                }
            };
            div()
                .size_full()
                .children((!self.is_gone).then(|| self.field.clone()))
                .child(canvas(|_, _, _| (), gives_it_up).size_full())
        }
    }

    #[gpui::test]
    fn a_field_that_goes_as_a_key_is_answered_takes_letters_until_the_next_one_is_there(
        cx: &mut TestAppContext,
    ) {
        use TextInputStateChange::{FocusGained, FocusLost};
        for whole in [false, true] {
            let window = cx.add_window(|_, cx| FieldThatGoes {
                field: cx.new(|cx| ConfigurationTestView {
                    focus_handle: cx.focus_handle(),
                    configuration: TextInputConfiguration::default(),
                    accepts_text_input: true,
                }),
                heir: cx.focus_handle(),
                is_gone: false,
            });
            let view = window.root(cx).unwrap();
            let mut test_window = cx.test_window(window.into());
            let window = AnyWindowHandle::from(window);
            let field = view.read_with(cx, |view, cx| view.field.read(cx).focus_handle.clone());
            let heir = view.read_with(cx, |view, _| view.heir.clone());
            cx.update_window(window, |_, window, cx| {
                window.focus(&field, cx);
                window.draw(cx).clear(cx);
            })
            .unwrap();
            let backspace = PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke::parse("backspace").unwrap(),
                is_held: false,
                prefer_character_input: false,
            });
            let hold = cx
                .update_window(window, |_, window, cx| {
                    window.dispatch_event(backspace, cx);
                    let hold = window.hold_keyboard(cx);
                    view.update(cx, |view, cx| {
                        view.is_gone = true;
                        cx.notify();
                    });
                    if whole {
                        window.refresh();
                    }
                    hold
                })
                .unwrap();
            use crate::PlatformWindow as _;
            for typed in ["x", "xy"] {
                cx.update_window(window, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    assert!(heir.is_focused(window));
                })
                .unwrap();
                let mut handler = test_window.take_input_handler().expect("a letter is lost");
                assert!(handler.query_accepts_focused_text_input());
                handler.replace_text_in_range(None, &typed[typed.len() - 1..]);
                let kept = handler.text_for_range(0..typed.len(), &mut None);
                assert_eq!(kept.as_deref(), Some(typed));
                test_window.set_input_handler(handler);
            }
            assert_eq!(test_window.text_input_state_changes(), [FocusGained]);
            drop(hold);
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
            assert!(test_window.take_input_handler().is_none());
            let told = test_window.text_input_state_changes();
            assert_eq!(told.last(), Some(&FocusLost));
        }
    }

    struct Counted {
        renders: usize,
    }

    impl Render for Counted {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            div().h(px(20.))
        }
    }

    /// A field, a control that a press gives the focus, and a view under both. While the control is pressed
    /// something goes by the places of all views, as a selection of text does.
    struct FieldAndControl {
        field: Entity<ConfigurationTestView>,
        control: FocusHandle,
        is_pressed: Rc<Cell<bool>>,
        awaits: Option<Rc<RefCell<Option<KeyboardHold>>>>,
        room: Pixels,
        under: Entity<Counted>,
    }

    impl Render for FieldAndControl {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (is_pressed, awaits) = (self.is_pressed.clone(), self.awaits.clone());
            let control = div()
                .id("control")
                .h(px(20.))
                .track_focus(&self.control)
                .on_mouse_down(MouseButton::Left, move |_, _, _| is_pressed.set(true))
                .on_click(move |_, window, cx| {
                    if let Some(awaits) = &awaits {
                        awaits.replace(Some(window.hold_keyboard(cx)));
                    }
                });
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().h(px(20.)).child(self.field.clone()))
                .child(control)
                .child(div().h(self.room))
                .child(self.under.clone().retained())
        }
    }

    fn told_of_a_tap_with_a_frame_in_it(
        is_awaited: bool,
        cx: &mut TestAppContext,
    ) -> [Vec<TextInputStateChange>; 2] {
        let field = cx.new(|cx| ConfigurationTestView {
            focus_handle: cx.focus_handle(),
            configuration: TextInputConfiguration::default(),
            accepts_text_input: true,
        });
        let under = cx.new(|_| Counted { renders: 0 });
        let is_pressed = Rc::<Cell<bool>>::default();
        let hold = Rc::<RefCell<Option<KeyboardHold>>>::default();
        let window = cx.add_window(|_, cx| FieldAndControl {
            field: field.clone(),
            control: cx.focus_handle(),
            is_pressed: is_pressed.clone(),
            awaits: is_awaited.then(|| hold.clone()),
            room: px(0.),
            under: under.clone(),
        });
        window
            .update(cx, |view, window, cx| {
                window.draw_in_place_while(move |_| is_pressed.get());
                window.focus(&view.field.read(cx).focus_handle.clone(), cx);
            })
            .unwrap();
        let renders = |cx: &TestAppContext| under.read_with(cx, |under, _| under.renders);
        let drawn = renders(cx);
        window
            .update(cx, |view, _, cx| {
                view.room = px(20.);
                cx.notify();
            })
            .unwrap();
        assert_eq!(renders(cx), drawn, "it moved as it was drawn");
        let window = AnyWindowHandle::from(window);
        let test_window = cx.test_window(window);
        cx.update_window(window, |_, window, cx| {
            for phase in [TouchPhase::Started, TouchPhase::Ended] {
                let position = point(px(10.), px(30.));
                let touch = TouchEvent {
                    phase,
                    position,
                    ..TouchEvent::default()
                };
                window.dispatch_event(PlatformInput::Touch(touch), cx);
            }
        })
        .unwrap();
        assert_eq!(renders(cx), drawn + 1, "drawn as the finger lifted");
        let by_the_tap = test_window.text_input_state_changes();
        hold.take();
        cx.run_until_parked();
        [by_the_tap, test_window.text_input_state_changes()]
    }

    #[gpui::test]
    fn a_frame_drawn_between_a_taps_landing_and_its_lift_ends_no_typing(cx: &mut TestAppContext) {
        use TextInputStateChange::{FocusGained, FocusLost};
        let ended = vec![FocusGained, FocusLost];
        let told = told_of_a_tap_with_a_frame_in_it(true, cx);
        assert_eq!(told, [vec![FocusGained], ended.clone()]);
        let told = told_of_a_tap_with_a_frame_in_it(false, cx);
        assert_eq!(told, [ended.clone(), ended]);
    }

    struct ConfigurationTestView {
        focus_handle: FocusHandle,
        configuration: TextInputConfiguration,
        accepts_text_input: bool,
    }

    impl Render for ConfigurationTestView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = cx.entity();
            let focus_handle = self.focus_handle.clone();
            div().size_full().track_focus(&self.focus_handle).child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, view),
                            cx,
                        );
                    },
                )
                .size_full(),
            )
        }
    }

    impl EntityInputHandler for ConfigurationTestView {
        fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
            self.accepts_text_input
        }

        fn text_for_range(
            &mut self,
            _range: std::ops::Range<usize>,
            _adjusted_range: &mut Option<std::ops::Range<usize>>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<String> {
            None
        }

        fn selected_text_range(
            &mut self,
            _ignore_disabled_input: bool,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<UTF16Selection> {
            None
        }

        fn marked_text_range(
            &self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<std::ops::Range<usize>> {
            None
        }

        fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

        fn replace_text_in_range(
            &mut self,
            _range: Option<std::ops::Range<usize>>,
            _text: &str,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) {
        }

        fn replace_and_mark_text_in_range(
            &mut self,
            _range: Option<std::ops::Range<usize>>,
            _new_text: &str,
            _new_selected_range: Option<std::ops::Range<usize>>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) {
        }

        fn bounds_for_range(
            &mut self,
            _range_utf16: std::ops::Range<usize>,
            _element_bounds: Bounds<Pixels>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<Bounds<Pixels>> {
            None
        }

        fn character_index_for_point(
            &mut self,
            _point: crate::Point<Pixels>,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> Option<usize> {
            None
        }

        fn text_input_configuration(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> TextInputConfiguration {
            self.configuration.clone()
        }
    }
}
