#[cfg(target_os = "ios")]
#[path = "../src/ios/text_input.rs"]
mod text_input;

#[cfg(target_os = "ios")]
use gpui_platform_ios::{EditItem, Keyboard, KeyboardKind, TextFrame};

// Native protocol construction does not need a GPUI window, renderer, or a
// second text model. This fixture deliberately has no registered input handler.
#[cfg(target_os = "ios")]
mod window {
    use super::text_input::Document;
    use gpui::PlatformInputHandler;
    use std::{
        cell::{Cell, RefCell},
        rc::Weak,
    };

    thread_local! {
        static HANDLER_QUERIES: Cell<usize> = const { Cell::new(0) };
        static READS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        static DOCUMENT: RefCell<Option<Document>> = const { RefCell::new(None) };
        static WAITS: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn handler_queries() -> usize {
        HANDLER_QUERIES.with(Cell::get)
    }

    pub(crate) fn reads() -> Vec<&'static str> {
        READS.with(RefCell::take)
    }

    pub(crate) fn has_document(document: Document) {
        DOCUMENT.with(|shown| shown.replace(Some(document)));
    }

    pub(crate) fn set_waits(waits: bool) {
        WAITS.with(|shown| shown.set(waits));
    }

    pub(crate) struct Accessibility;

    impl Accessibility {
        pub(crate) fn edits(&self, _view: Option<&objc2_ui_kit::UIView>) {}
        pub(crate) fn focus_the_edited_field(&self) {}
    }

    pub(crate) struct IosWindowState {
        pub(crate) accessibility: Accessibility,
    }

    impl IosWindowState {
        pub(crate) fn with_input_handler<R>(
            &self,
            _callback: impl FnOnce(&mut PlatformInputHandler) -> R,
        ) -> Option<R> {
            None
        }

        pub(crate) fn document(&self) -> Option<Document> {
            DOCUMENT.with(|shown| shown.borrow().clone())
        }

        pub(crate) fn keyboard_waits(&self) -> bool {
            WAITS.with(Cell::get)
        }

        pub(crate) fn press(&self, _key: &str) -> bool {
            false
        }
    }

    #[derive(Default)]
    pub(crate) struct WindowReference(pub(crate) RefCell<Weak<IosWindowState>>);

    impl WindowReference {
        pub(crate) fn with_window<R>(
            &self,
            callback: impl FnOnce(&IosWindowState) -> R,
        ) -> Option<R> {
            HANDLER_QUERIES.with(|queries| queries.set(queries.get() + 1));
            READS.with(|reads| reads.borrow_mut().push("window"));
            self.0.borrow().upgrade().map(|window| callback(&window))
        }

        pub(crate) fn draw_pending_frame(&self) {
            READS.with(|reads| reads.borrow_mut().push("draw"));
        }
    }
}

fn main() {
    #[cfg(target_os = "ios")]
    {
        let main_thread = objc2::MainThreadMarker::new().expect("native test runs on main thread");
        text_input::tests::native_protocol_smoke_test(main_thread);
        text_input::tests::stale_objects_do_not_route_to_handler(
            main_thread,
            window::handler_queries,
        );
        text_input::tests::geometry_reads_draw_first(main_thread, window::reads);
        let window = std::rc::Rc::new(window::IosWindowState {
            accessibility: window::Accessibility,
        });
        text_input::tests::only_a_text_the_keyboard_has_not_is_told(
            main_thread,
            std::rc::Rc::downgrade(&window),
            window::has_document,
            window::set_waits,
        );
        text_input::tests::a_shown_selection_is_told_again_where_its_text_moves(
            main_thread,
            std::rc::Rc::downgrade(&window),
            window::has_document,
        );
        text_input::tests::a_selection_made_by_code_is_shown(
            main_thread,
            std::rc::Rc::downgrade(&window),
            window::has_document,
        );
        println!("UIKit text input native protocol smoke test passed");
    }
}
