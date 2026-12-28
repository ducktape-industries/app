//! The elements themselves, which lie over the canvas, each where gpui drew what it tells of, and nobody sees. A finger
//! or a pointer that comes down on them is the canvas's. What a reader does is heard here: a click no pointer made, the
//! focus it moves, and a scroll. README.md says how the two are told apart.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};

use accesskit::{ActionRequest, NodeId, TreeUpdate};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{
    Element, Event, EventTarget, FocusOptions, HtmlElement, MouseEvent, Node, PointerEvent,
};

use crate::{
    FIELD, SPEAKER,
    page::{Edit, Key, Page, Part, Place},
};

/// The page's hidden field that text is typed in, which whoever draws the canvas keeps and fills.
pub trait TypingField {
    fn element(&self) -> &HtmlElement;
    fn become_another_element(&self);
    fn focus(&self);
}

/// The tree of one window on the page it is drawn on, from when a reader is there until it is dropped.
pub struct Adapter {
    held: Rc<Held>,
    _heard: Vec<Listener>,
}

struct Held {
    document: web_sys::Document,
    window: web_sys::Window,
    canvas: Element,
    typing_field: Rc<dyn TypingField>,
    typing_field_says: RefCell<Vec<&'static str>>,
    typed_field: Cell<Option<NodeId>>,
    root: HtmlElement,
    announcer: HtmlElement,
    page: RefCell<Page>,
    elements: RefCell<HashMap<Key, HtmlElement>>,
    next_frames_edits: RefCell<Vec<Edit>>,
    scrolled_by_a_reader: RefCell<HashMap<Key, [f64; 2]>>,
    moves_the_focus_itself: Cell<bool>,
    next_click: Cell<Whose>,
    on_a_frame: RefCell<Option<Closure<dyn FnMut()>>>,
    awaited_frame: Cell<Option<i32>>,
    ask: Box<dyn Fn(ActionRequest)>,
    open_keyboard: Option<Box<dyn Fn()>>,
    write_the_typed_words: Box<dyn Fn()>,
}

pub fn overlay(canvas: &Element) -> Result<HtmlElement, JsValue> {
    let document = canvas.owner_document().ok_or("no document")?;
    let root = document.create_element("div")?.dyn_into::<HtmlElement>()?;
    style(
        &root,
        &[
            ("display", "none"),
            ("position", "fixed"),
            ("overflow", "clip"),
            ("contain", "strict"),
            ("filter", "opacity(0%)"),
            ("color", "transparent"),
            ("outline", "none"),
            ("font-size", "12px"),
            ("touch-action", "none"),
            ("user-select", "none"),
            ("-webkit-user-select", "none"),
            ("-webkit-touch-callout", "none"),
        ],
    )?;
    root.set_attribute("tabindex", "-1")?;
    root.set_attribute("translate", "no")?;
    canvas.insert_adjacent_element("afterend", &root)?;
    Ok(root)
}

/// Whose the click that comes next is.
#[derive(Clone, Copy, Default, PartialEq)]
enum Whose {
    #[default]
    Nobody,
    /// A mouse, a pen or a finger, which the canvas hears.
    Pointer,
    Reader,
}

impl Adapter {
    pub fn new(
        overlay: &HtmlElement,
        canvas: &Element,
        typing_field: Rc<dyn TypingField>,
        ask: impl Fn(ActionRequest) + 'static,
        open_keyboard: Option<Box<dyn Fn()>>,
        write_the_typed_words: impl Fn() + 'static,
    ) -> Result<Self, JsValue> {
        let window = web_sys::window().ok_or("no window")?;
        let document = window.document().ok_or("no document")?;
        let root = overlay.clone();
        style(&root, &[("display", "block")])?;
        typing_field.element().set_id(FIELD);
        let announcer = document.create_element("div")?.dyn_into::<HtmlElement>()?;
        announcer.set_attribute("role", "status")?;
        announcer.set_id(SPEAKER);
        style(&announcer, &[("position", "absolute")])?;
        root.append_child(&announcer)?;
        let held = Rc::new(Held {
            document,
            window,
            canvas: canvas.clone(),
            typing_field,
            typing_field_says: RefCell::default(),
            typed_field: Cell::default(),
            root,
            announcer,
            page: RefCell::default(),
            elements: RefCell::default(),
            next_frames_edits: RefCell::default(),
            scrolled_by_a_reader: RefCell::default(),
            moves_the_focus_itself: Cell::default(),
            next_click: Cell::default(),
            on_a_frame: RefCell::default(),
            awaited_frame: Cell::default(),
            ask: Box::new(ask),
            open_keyboard,
            write_the_typed_words: Box::new(write_the_typed_words),
        });
        let of = Rc::downgrade(&held);
        let frame = move || {
            if let Some(held) = of.upgrade() {
                held.frame();
            }
        };
        held.on_a_frame.replace(Some(Closure::new(frame)));
        let heard: [(&'static str, Hear); 8] = [
            ("pointerdown", Held::pointed),
            ("pointerup", Held::lifted),
            ("touchend", Held::ended),
            ("pointercancel", Held::cancelled),
            ("mousedown", Held::pressed),
            ("click", Held::clicked),
            ("focusin", Held::focused),
            ("scroll", Held::scrolled),
        ];
        let of = Rc::downgrade(&held);
        let on_the_page = Listener::new(&held.document, "focus", of, Held::typed_in);
        let heard = heard.map(|(event, hear)| {
            let of = Rc::downgrade(&held);
            Listener::new(&held.root, event, of, hear)
        });
        Ok(Self {
            _heard: (heard.into_iter().chain([on_the_page])).collect::<Result<_, _>>()?,
            held,
        })
    }

    pub fn update(&self, update: TreeUpdate) -> Result<(), JsValue> {
        let held = &self.held;
        let then = held.next_frames_edits.take();
        held.write(then)?;
        let over = held.canvas.get_bounding_client_rect();
        for (side, length) in [
            ("left", over.left()),
            ("top", over.top()),
            ("width", over.width()),
            ("height", over.height()),
        ] {
            held.root
                .style()
                .set_property(side, &format!("{length}px"))?;
        }
        let scale = held.window.device_pixel_ratio();
        let changes = held.page.borrow_mut().update(update, scale);
        held.write(changes.now)?;
        if let Some(words) = changes.announce {
            let said = held.document.create_element("div")?;
            said.set_text_content(Some(&words));
            held.announcer.set_text_content(None);
            held.announcer.append_child(&said)?;
        }
        if !changes.next_frame.is_empty() {
            held.next_frames_edits.replace(changes.next_frame);
            held.wait_for_a_frame()?;
        }
        self.focus()?;
        if changes.typed_words_are_others {
            (held.write_the_typed_words)();
        }
        Ok(())
    }

    pub fn set_typing(&self, typing: bool) -> Result<(), JsValue> {
        let changes = self.held.page.borrow_mut().set_takes_text(typing);
        self.held.write(changes.now)?;
        self.focus()
    }

    pub fn focus(&self) -> Result<(), JsValue> {
        self.held.focus()
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let held = &self.held;
        if let Some(frame) = held.awaited_frame.take() {
            let _ = held.window.cancel_animation_frame(frame);
        }
        held.on_a_frame.take();
        held.root.set_text_content(None);
        log_a_refusal(style(&held.root, &[("display", "none")]));
        log_a_refusal(held.take_the_typing_fields_name());
    }
}

impl Held {
    fn write(&self, edits: Vec<Edit>) -> Result<(), JsValue> {
        let mut elements = self.elements.borrow_mut();
        for edit in edits {
            if let Edit::Make(key) = edit {
                let made = self.document.create_element("div")?;
                let made = made.dyn_into::<HtmlElement>()?;
                made.set_id(&key.id());
                match key.part {
                    Part::Words(_) => style(&made, &[("display", "inline")])?,
                    _ => style(&made, &[("position", "absolute")])?,
                }
                if self.page.borrow().root() == Some(key) {
                    self.root.append_child(&made)?;
                }
                elements.insert(key, made);
                continue;
            }
            let (Edit::Make(key)
            | Edit::Attribute(key, ..)
            | Edit::Words(key, _)
            | Edit::Place(key, _)
            | Edit::Hold(key, _)
            | Edit::Slide(key, _)
            | Edit::Drop(key)) = &edit;
            let Some(element) = elements.get(key) else {
                continue;
            };
            match &edit {
                Edit::Make(_) => {}
                Edit::Attribute(_, name, Some(value)) => element.set_attribute(name, value)?,
                Edit::Attribute(_, name, None) => element.remove_attribute(name)?,
                Edit::Words(_, words) => {
                    element.set_text_content(Some(words));
                    style(element, &[("overflow", "clip")])?;
                }
                Edit::Place(_, place) => lay(element, *place)?,
                Edit::Hold(_, held) => hold(element, held, &elements)?,
                Edit::Slide(_, at) => {
                    if self.scrolled_by_a_reader.borrow().contains_key(key) {
                        self.scrolled_by_a_reader.borrow_mut().insert(*key, *at);
                    }
                    style(
                        element,
                        &[
                            ("overflow", "auto"),
                            ("scrollbar-width", "none"),
                            ("touch-action", "none"),
                        ],
                    )?;
                    element.set_scroll_left(at[0].round() as i32);
                    element.set_scroll_top(at[1].round() as i32);
                }
                Edit::Drop(_) => {
                    element.remove();
                    elements.remove(key);
                }
            }
        }
        Ok(())
    }

    fn frame(&self) {
        self.awaited_frame.set(None);
        let then = self.next_frames_edits.take();
        let puts_more_there = !then.is_empty();
        log_a_refusal(self.write(then));
        if puts_more_there {
            log_a_refusal(self.focus());
        }
        let mut back = Vec::new();
        self.scrolled_by_a_reader.borrow_mut().retain(|key, was| {
            let elements = self.elements.borrow();
            let Some(now) = elements.get(key).map(scrolled) else {
                return false;
            };
            let moves = *was != now;
            *was = now;
            if !moves {
                let at = self.page.borrow_mut().where_gpui_scrolled(*key);
                back.extend(at.map(|at| Edit::Slide(*key, at)));
            }
            moves
        });
        log_a_refusal(self.write(back));
        if !self.scrolled_by_a_reader.borrow().is_empty() {
            log_a_refusal(self.wait_for_a_frame());
        }
    }

    fn wait_for_a_frame(&self) -> Result<(), JsValue> {
        if self.awaited_frame.get().is_some() {
            return Ok(());
        }
        if let Some(frame) = self.on_a_frame.borrow().as_ref() {
            let frame = frame.as_ref().unchecked_ref();
            self.awaited_frame
                .set(Some(self.window.request_animation_frame(frame)?));
        }
        Ok(())
    }

    fn focus(&self) -> Result<(), JsValue> {
        let page = self.page.borrow();
        let says = page.typed_fields_attributes();
        let typed = page.typed_field();
        let takes_text = page.takes_text();
        let is_for_another = typed.is_some() && typed != self.typed_field.get();
        let elements = self.elements.borrow();
        let focused = page
            .element_with_the_focus()
            .and_then(|key| elements.get(&key));
        let field = self.typing_field.element();
        let on = match takes_text {
            true => field,
            false => focused.unwrap_or(&self.root),
        };
        let has = self.document.active_element();
        let is_ours = has.as_ref().is_none_or(|has| {
            let has: &Node = has;
            self.root.contains(Some(has))
                || field.is_same_node(Some(has))
                || self.canvas.is_same_node(Some(has))
                || self
                    .document
                    .body()
                    .is_some_and(|body| body.is_same_node(Some(has)))
        });
        let is_there = has.is_some_and(|has| on.is_same_node(Some(&has)));
        let moves = is_ours && (!is_there || is_for_another);
        let comes_to_another = moves && is_for_another;
        let finds_its_words = comes_to_another && !page.waits_for_gpuis_focus();
        let on = on.clone();
        drop((elements, page));
        if takes_text {
            if comes_to_another {
                self.take_the_typing_fields_name()?;
                self.typing_field.become_another_element();
                self.typing_field.element().set_id(FIELD);
                self.typed_field.set(typed);
            }
            self.call_the_typing_field(says.unwrap_or_default())?;
            if moves {
                self.typing_field.focus();
            }
            if finds_its_words {
                (self.write_the_typed_words)();
            }
            return Ok(());
        }
        if moves {
            if !on.has_attribute("tabindex") {
                on.set_attribute("tabindex", "-1")?;
            }
            let options = FocusOptions::new();
            options.set_prevent_scroll(true);
            self.moves_the_focus_itself.set(true);
            let moved = on.focus_with_options(&options);
            self.moves_the_focus_itself.set(false);
            moved?;
        }
        self.call_the_typing_field(vec![("aria-hidden", "true".to_owned())])
    }

    fn take_the_typing_fields_name(&self) -> Result<(), JsValue> {
        self.typing_field.element().remove_attribute("id")?;
        self.call_the_typing_field(Vec::new())
    }

    fn call_the_typing_field(&self, says: Vec<(&'static str, String)>) -> Result<(), JsValue> {
        let field = self.typing_field.element();
        let says_now = says.iter().map(|(attribute, _)| *attribute).collect();
        let was = self.typing_field_says.replace(says_now);
        for attribute in was {
            if !says.iter().any(|(kept, _)| *kept == attribute) {
                field.remove_attribute(attribute)?;
            }
        }
        for (attribute, value) in says {
            if field.get_attribute(attribute).as_deref() != Some(&value) {
                field.set_attribute(attribute, &value)?;
            }
        }
        Ok(())
    }

    fn key_at(&self, event: &Event) -> Option<Key> {
        let mut at = event.target()?.dyn_into::<Element>().ok();
        while let Some(element) = at {
            if let Some(key) = Key::read(&element.id()) {
                return Some(key);
            }
            at = element.parent_element();
        }
        None
    }

    fn pointed(&self, event: Event) {
        let Some(pointer) = event.dyn_ref::<PointerEvent>() else {
            return;
        };
        let key = self.key_at(&event);
        let is_a_readers_alone = key.is_some_and(|key| matches!(key.part, Part::Action(_)));
        self.next_click.set(match pointer.pointer_type().as_str() {
            "mouse" if pointer.pressure() == 0. => Whose::Reader,
            "touch" if is_a_readers_alone => Whose::Reader,
            _ if pointer.button() == 0 => Whose::Pointer,
            _ => Whose::Nobody,
        });
        self.lifted(event);
    }

    fn lifted(&self, event: Event) {
        if self.next_click.get() == Whose::Reader {
            event.stop_propagation();
        }
    }

    fn ended(&self, event: Event) {
        self.lifted(event);
        if self.next_click.get() == Whose::Pointer {
            self.next_click.take();
        }
    }

    fn cancelled(&self, _: Event) {
        self.next_click.take();
    }

    fn pressed(&self, event: Event) {
        event.prevent_default();
    }

    fn clicked(&self, event: Event) {
        let by_a_pointer = self.next_click.take() == Whose::Pointer
            && (event.dyn_ref::<MouseEvent>()).is_some_and(|event| event.detail() > 0);
        let Some(key) = self.key_at(&event).filter(|_| !by_a_pointer) else {
            return;
        };
        event.prevent_default();
        let asked = self.page.borrow().asked_by_a_press(key);
        let Some(asked) = asked else {
            return;
        };
        let pressed = asked.target_node;
        self.page.borrow_mut().keep_what_was_pressed(key);
        if let Some(open_keyboard) = &self.open_keyboard {
            let changes = (self.page.borrow_mut()).expect_the_keys_in_a_pressed_field(pressed);
            if let Some(changes) = changes {
                log_a_refusal(self.write(changes.now));
                log_a_refusal(self.focus());
                open_keyboard();
            }
        }
        (self.ask)(asked);
    }

    fn focused(&self, event: Event) {
        if self.moves_the_focus_itself.get() {
            return;
        }
        let changes = self.page.borrow_mut().forget_the_pressed_field();
        log_a_refusal(self.write(changes.now));
        let key = self.key_at(&event);
        let asked = key.and_then(|key| self.page.borrow().asked_by_a_focus(key));
        match asked {
            Some(asked) => (self.ask)(asked),
            None => log_a_refusal(self.focus()),
        }
    }

    fn typed_in(&self, event: Event) {
        let came_to = event.target();
        let field: &EventTarget = self.typing_field.element();
        if came_to.as_ref() != Some(field) {
            return;
        }
        let page = self.page.borrow();
        self.typed_field.set(page.typed_field());
        let says = page.typed_fields_attributes().unwrap_or_default();
        log_a_refusal(self.call_the_typing_field(says));
    }

    fn scrolled(&self, event: Event) {
        let Some(key) = self.key_at(&event) else {
            return;
        };
        let Some(to) = self.elements.borrow().get(&key).map(scrolled) else {
            return;
        };
        let asked = self.page.borrow_mut().asked_by_a_scroll(key, to);
        if let Some(asked) = asked {
            self.scrolled_by_a_reader.borrow_mut().insert(key, to);
            log_a_refusal(self.wait_for_a_frame());
            (self.ask)(asked);
        }
    }
}

type Hear = fn(&Held, Event);

struct Listener {
    target: EventTarget,
    event: &'static str,
    hear: Closure<dyn FnMut(Event)>,
}

impl Listener {
    fn new(
        target: &EventTarget,
        event: &'static str,
        of: Weak<Held>,
        hear: Hear,
    ) -> Result<Self, JsValue> {
        let hear = Closure::<dyn FnMut(Event)>::new(move |event| {
            if let Some(held) = of.upgrade() {
                hear(&held, event);
            }
        });
        let heard = hear.as_ref().unchecked_ref();
        target.add_event_listener_with_callback_and_bool(event, heard, true)?;
        let target = target.clone();
        Ok(Self {
            target,
            event,
            hear,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let heard = self.hear.as_ref().unchecked_ref();
        let _ = self
            .target
            .remove_event_listener_with_callback_and_bool(self.event, heard, true);
    }
}

fn scrolled(scroller: &HtmlElement) -> [f64; 2] {
    [scroller.scroll_left(), scroller.scroll_top()].map(f64::from)
}

fn style(element: &HtmlElement, says: &[(&str, &str)]) -> Result<(), JsValue> {
    let style = element.style();
    for (property, value) in says {
        style.set_property(property, value)?;
    }
    Ok(())
}

fn lay(element: &HtmlElement, place: Place) -> Result<(), JsValue> {
    let style = element.style();
    for (side, length) in [
        ("left", place.left),
        ("top", place.top),
        ("width", place.width),
        ("height", place.height),
    ] {
        style.set_property(side, &format!("{length}px"))?;
    }
    Ok(())
}

fn hold(
    element: &HtmlElement,
    held: &[Key],
    elements: &HashMap<Key, HtmlElement>,
) -> Result<(), JsValue> {
    let wanted: HashSet<Key> = held.iter().copied().collect();
    let is_wanted = |node: &Node| {
        let key = node.dyn_ref::<Element>().map(|element| element.id());
        key.and_then(|id| Key::read(&id))
            .is_some_and(|key| wanted.contains(&key))
    };
    let mut at = element.first_child();
    for child in held.iter().filter_map(|key| elements.get(key)) {
        while let Some(stands) = at.take_if(|stands| !is_wanted(stands)) {
            at = stands.next_sibling();
            element.remove_child(&stands)?;
        }
        match &at {
            Some(stands) if child.is_same_node(Some(stands)) => at = stands.next_sibling(),
            before => {
                element.insert_before(child, before.as_ref())?;
            }
        }
    }
    while let Some(stands) = at {
        at = stands.next_sibling();
        element.remove_child(&stands)?;
    }
    Ok(())
}

fn log_a_refusal(done: Result<(), JsValue>) {
    if let Err(error) = done {
        web_sys::console::error_2(&"the page for screen readers:".into(), &error);
    }
}

#[cfg(test)]
mod tests;
