//! `Node::Field`: every text field a view draws, one line or many, held by
//! the kit's editing engine. The engine owns the text: every key, selection,
//! IME preedit and undo is its own work, and the view hears each change as
//! `Event::Text` at the host's `revision`. The view asks for an edit with
//! `WidgetCommand::Replace` against the revision it has seen, and a stale
//! ask is carried over what was typed since (`wire::rebase`), never
//! dropped, so no key waits on the view and nothing typed is lost. What
//! somebody else wrote comes with `WidgetCommand::TakeIn` the same way, and
//! is no step of the writer's undo. The view's own text is adopted only on
//! a fresh mount or when its `generation` moves; every other frame leaves
//! the engine's text alone.

use super::boundary::Standing;
use super::*;
use crate::render::native_id;
use crate::text_input::TextInput;
use gpui_kit::base::input::{
    BufferPoint, InlineToken, InlineTokenContext, InlineTokenSpan, InputContent, LineBox,
    TextDecoration, TextFill, Textarea, TextareaState,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Edges, EntityInputHandler as _, KeyContext, Keystroke};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
pub(super) enum Engine {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

macro_rules! engine {
    ($engine:expr, |$state:ident| $body:expr) => {
        match $engine {
            Engine::Line($state) => $body,
            Engine::Area($state) => $body,
        }
    };
}

impl Engine {
    fn is_multiline(&self) -> bool {
        matches!(self, Engine::Area(_))
    }

    /// The character whose place is nearest `at` as the text is laid out.
    pub(super) fn character_at(&self, at: Point<Pixels>, cx: &App) -> usize {
        let (character, _) = engine!(self, |state| state.read(cx).index_for_mouse_position(at));
        character
    }
}

#[derive(Clone)]
pub(super) enum Contract {
    Line(Entity<TextInput<gpui_kit::base::input::InputMode>>),
    Area(Entity<TextInput<gpui_kit::base::input::TextareaMode>>),
}

impl Contract {
    fn configure(&self, configuration: gpui_kit::TextInputConfiguration, cx: &mut App) {
        match self {
            Contract::Line(keys) => keys.update(cx, |keys, _| keys.configure(configuration)),
            Contract::Area(keys) => keys.update(cx, |keys, _| keys.configure(configuration)),
        }
    }

    fn element(&self) -> AnyElement {
        match self {
            Contract::Line(keys) => TextInput::element(keys).into_any_element(),
            Contract::Area(keys) => TextInput::element(keys).into_any_element(),
        }
    }
}

enum Deferred {
    Ask(wire::WidgetCommand),
    Adopt {
        generation: u64,
        value: String,
        tokens: Vec<wire::TextToken>,
        marks: Vec<wire::TextMark>,
        conceal: Vec<wire::TextConceal>,
        cursor: Range<usize>,
    },
}

#[derive(Clone, Copy, PartialEq)]
struct MarkColors {
    code: Hsla,
    code_box: [Hsla; 2],
    link: Hsla,
    warning: Hsla,
    markup: Hsla,
}

impl MarkColors {
    fn of(cx: &App) -> Self {
        let (theme, palette) = (cx.theme(), crate::theme::palette(cx));
        Self {
            code: crate::theme::hsla(palette.code),
            code_box: [palette.surface, palette.border].map(crate::theme::hsla),
            link: theme.link,
            warning: theme.warning,
            markup: theme.muted_foreground,
        }
    }
}

/// What stands in a field, and where its selection is.
#[derive(Clone)]
pub(super) struct Words {
    text: String,
    tokens: Vec<wire::TextToken>,
    marks: Vec<wire::TextMark>,
    conceal: Vec<wire::TextConceal>,
    cursor: Range<usize>,
}

struct FieldLook {
    style: std::sync::Arc<gpui_kit::StyleRefinement>,
    disabled: bool,
    read_only: bool,
    caret_only: bool,
    secure: bool,
}

enum Made {
    Observed,
    Asked(Vec<wire::Edit>),
    Pointed,
    Adopted,
}

pub(super) struct Field {
    pub(super) engine: Engine,
    focus: FocusHandle,
    pub(super) contract: Contract,
    on_change: Option<u32>,
    on_key: Option<u32>,
    on_submit: Option<u32>,
    claims: Box<[wire::KeyClaim]>,
    edge_claims: Box<[wire::EdgeClaim]>,
    marks: Vec<wire::TextMark>,
    view_marks: Box<[wire::TextMark]>,
    conceal: Vec<wire::TextConceal>,
    view_conceal: Box<[wire::TextConceal]>,
    view_revision: u64,
    colors: MarkColors,
    generation: u64,
    text: String,
    cursor: wire::TextRange,
    preedit: Option<wire::TextRange>,
    revision: u64,
    replays: u64,
    log: Vec<(u64, wire::Edit)>,
    deferred: Vec<Deferred>,
    tab_released: bool,
    placeholder: String,
    secure: bool,
    text_input: wire::TextInput,
    fills: bool,
    cap: Option<usize>,
    look: Option<FieldLook>,
    wraps: bool,
    language: Option<std::sync::Arc<str>>,
    by_hand: by_hand::ByHand,
    colours: Vec<(wire::TextRange, std::sync::Arc<str>)>,
    coloured: Option<(u64, u64, Vec<CodeIn>)>,
    colouring: Option<gpui_kit::Task<()>>,
    drawn: Vec<(String, std::rc::Rc<wire::Node>)>,
    owned: std::rc::Weak<std::cell::RefCell<super::boundary::Owned>>,
    /// Where the layer it is drawn in begins in its path.
    pub(super) layer: usize,
    pub(super) stood: Option<typed::Stood>,
    /// What a drawing of a frame that is not whole yet said.
    pub(super) said: Option<typed::Said>,
    _hears: Hears,
}

/// What the tree that draws a field hears from its engine.
struct Hears {
    _edits: Subscription,
    _events: Subscription,
    _keyboard: Option<[Subscription; 2]>,
}

type CodeIn = (Range<usize>, std::sync::Arc<str>);

enum Pressed {
    Claimed(Box<wire::Event>),
    Taken,
    Passed,
}

fn tokens_in(spans: &[InlineTokenSpan]) -> Vec<wire::TextToken> {
    let token = |span: &InlineTokenSpan| wire::TextToken {
        range: span.range().into(),
        id: span.token().id().to_string(),
    };
    spans.iter().map(token).collect()
}

impl ViewTree {
    pub(super) fn field(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Field {
            id,
            value,
            cursor,
            generation,
            revision,
            tokens,
            claims,
            options,
            placeholder,
            secure,
            on_change,
            on_key,
            on_submit,
            style,
            marks,
            edge_claims,
            conceal,
            language,
            drawn_tokens,
            children,
            ..
        } = node
        else {
            unreachable!()
        };
        let style = self.style(*style);
        let path = self.authored_path.clone();
        debug_assert_eq!(path.last(), Some(id));
        self.hear_keystrokes(cx);
        self.mount_field(&path, node, window, cx);
        let field = self.fields.get_mut(&path).expect("field inserted");
        let asked = field.keyboard();
        field.on_change = *on_change;
        field.on_key = *on_key;
        field.on_submit = *on_submit;
        field.claims.clone_from(claims);
        field.edge_claims.clone_from(edge_claims);
        let drawn = || drawn_tokens.iter().zip(children);
        let redrawn = !field
            .drawn
            .iter()
            .map(|(id, node)| (id, &**node))
            .eq(drawn());
        if redrawn {
            field.drawn = drawn()
                .map(|(id, node)| (id.clone(), std::rc::Rc::new(node.clone())))
                .collect();
        }
        if field.language.as_deref() != language.as_deref() {
            field.language = language.as_deref().map(Into::into);
        }
        field.look = Some(FieldLook {
            style: style.clone(),
            disabled: options.disabled,
            read_only: options.read_only,
            caret_only: options.caret_only,
            secure: *secure,
        });
        let mut events = Vec::new();
        if field.newest_document() != *generation {
            let adopted = field.adopt(
                *generation,
                value,
                tokens,
                marks,
                conceal,
                cursor.range(),
                window,
                cx,
            );
            events.extend(adopted);
            events.extend(field.land(window, cx));
        }
        let marks_moved = field.view_marks != *marks;
        if marks_moved {
            field.view_marks.clone_from(marks);
        }
        let conceal_moved = field.view_conceal != *conceal;
        if conceal_moved {
            field.view_conceal.clone_from(conceal);
        }
        let of_a_later_text = field.view_revision != *revision;
        field.view_revision = *revision;
        let is_told = marks_moved | conceal_moved | of_a_later_text;
        if is_told & (field.generation == *generation) {
            field.restyle(marks, *revision, cx);
            field.reconceal(conceal, *revision, cx);
        }
        if marks_moved | conceal_moved {
            field.hold_look(*generation, marks, conceal);
        }
        if field.colors != MarkColors::of(cx) {
            field.paint_marks(cx);
        }
        if field.placeholder != *placeholder {
            field.placeholder.clone_from(placeholder);
            engine!(&field.engine, |state| state.update(cx, |state, cx| {
                state.set_placeholder(placeholder.clone(), window, cx)
            }));
        }
        let reconfigured = field.text_input != options.text_input || field.secure != *secure;
        if field.secure != *secure {
            field.secure = *secure;
            if let Engine::Line(state) = &field.engine {
                state.update(cx, |state, cx| state.set_masked(*secure, window, cx));
            }
        }
        if reconfigured {
            field.text_input = options.text_input;
            let configuration = field.configuration();
            field.contract.configure(configuration, cx);
        }
        let raised = field.keyboard() != asked
            && crate::contract::os().facts().touch_first
            && field.is_focused(window);
        if raised {
            keyboard::raise(field, window);
        }
        if let Engine::Area(state) = field.engine.clone() {
            let laid = state.read(cx).line_height();
            let cap = field_rows(&style, &window.text_style(), laid, window.rem_size());
            field.set_fills(style.size.height.is_some(), cap, cx);
            let wraps = lines_wrap(&style);
            if field.wraps != wraps {
                field.wraps = wraps;
                state.update(cx, |state, cx| state.set_soft_wrap(wraps, window, cx));
            }
            let selection = cx.theme().selection;
            state.update(cx, |state, cx| {
                state.set_disabled(options.disabled, cx);
                state.set_readonly(options.read_only, cx);
                state.set_editor_style(gpui_base::input::InputEditorStyle {
                    selection,
                    ..Default::default()
                })
            });
        }
        let engine = field.engine.clone();
        self.lifts =
            pointer::LiftSpec::links(value, marks, || pointer::Laid::Field(engine.clone()));
        let accessible = Accessible {
            value: (!secure).then(|| field.text.clone()),
            ..accessible(node)
        };
        for event in events {
            cx.emit(event);
        }
        self.colour_field(&path, cx);
        let pixels = match self.lowering {
            super::boundary::Lowering::Measured => {
                let pixels = self.field_pixels(&path, window, cx);
                div().size_full().children(pixels).into_any_element()
            }
            _ => self.field_part(path, cx).into_any_element(),
        };
        let (placed, _) = placed(&style);
        let field = (div().id(native_id(id)).w_full())
            .refine_style(&placed)
            .child(pixels);
        let field = engine!(&engine, |state| crate::a11y::field_node(
            field, state, window, cx
        ));
        let mut field = self.named(announce(field, accessible));
        if let Some(list) = keys::opens(node) {
            let combo_box = field.role(gpui_kit::Role::EditableComboBox);
            field = combo_box.aria_expanded(self.index.has_container(list));
        }
        field.into_any_element()
    }

    /// The engine of the field `node` at `path`, made as the field is first drawn, or before that
    /// draw where a command names it (`commands.rs`).
    pub(super) fn mount_field(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wire::Node::Field {
            multiline,
            value,
            cursor,
            generation,
            revision,
            tokens,
            claims,
            options,
            placeholder,
            secure,
            on_change,
            on_key,
            on_submit,
            style,
            marks,
            edge_claims,
            conceal,
            ..
        } = node
        else {
            return;
        };
        if self.fields.contains_key(path) {
            return;
        }
        let left = (self.presentation.fields.remove(path))
            .filter(|field| field.secure == *secure)
            .filter(|field| field.engine.is_multiline() == *multiline);
        if let Some(field) = left {
            let field = self.taken_up_from_the_tree_before(path, field, node, window, cx);
            self.fields.insert(path.clone(), field);
            return;
        }
        let style = self.style(*style);
        let words = self.words_left(path).unwrap_or_else(|| Words {
            text: value.clone(),
            tokens: tokens.to_vec(),
            marks: marks.to_vec(),
            conceal: conceal.to_vec(),
            cursor: cursor.range(),
        });
        let configuration = super::gpui_of::text_input(&options.text_input.configuration(*secure));
        let wraps = lines_wrap(&style);
        let engine = match multiline {
            false => Engine::Line(cx.new(|cx| {
                let mut state = InputState::new(window, cx)
                    .placeholder(placeholder.clone())
                    .masked(*secure);
                state.hold_keys(true);
                state
            })),
            true => Engine::Area(cx.new(|cx| {
                let mut state = TextareaState::new(window, cx)
                    .placeholder(placeholder.clone())
                    .auto_grow(1, usize::MAX)
                    .soft_wrap(wraps)
                    .searchable(false)
                    .context_menu(false);
                state.set_editor_paddings(Edges::all(px(0.)));
                state.hold_keys(true);
                state
            })),
        };
        let contract = match &engine {
            Engine::Line(state) => Contract::Line(TextInput::new(state, configuration, cx)),
            Engine::Area(state) => Contract::Area(TextInput::new(state, configuration, cx)),
        };
        let hears = Self::hears_field(&engine, path, window, cx);
        let focus = engine!(&engine, |state| state.read(cx).focus_handle(cx));
        let mut field = Field {
            engine,
            focus,
            contract,
            on_change: *on_change,
            on_key: *on_key,
            on_submit: *on_submit,
            claims: claims.clone(),
            edge_claims: edge_claims.clone(),
            marks: words.marks,
            view_marks: marks.clone(),
            conceal: words.conceal,
            view_conceal: conceal.clone(),
            view_revision: *revision,
            colors: MarkColors::of(cx),
            generation: *generation,
            text: String::new(),
            cursor: Default::default(),
            preedit: None,
            revision: *revision,
            replays: 0,
            log: Vec::new(),
            deferred: Vec::new(),
            tab_released: false,
            placeholder: placeholder.clone(),
            secure: *secure,
            text_input: options.text_input,
            fills: true,
            cap: None,
            look: None,
            wraps,
            language: None,
            by_hand: Default::default(),
            colours: Vec::new(),
            coloured: None,
            colouring: None,
            drawn: Vec::new(),
            owned: Default::default(),
            layer: 0,
            stood: None,
            said: None,
            _hears: hears,
        };
        field.install(&words.text, &words.tokens, words.cursor, window, cx);
        field.paint_marks(cx);
        field.conceal_markup(cx);
        field.text = words.text;
        field.cursor = field.read(window, cx).1;
        self.fields.insert(path.clone(), field);
    }

    fn hears_field(
        engine: &Engine,
        path: &AuthoredPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Hears {
        let observed = path.clone();
        let edits = engine!(engine, |state| cx.observe_in(
            state,
            window,
            move |this, _, window, cx| this.field_observed(&observed, window, cx)
        ));
        let named = path.clone();
        let events = engine!(engine, |state| cx.subscribe_in(
            state,
            window,
            move |this, _, event, window, cx| {
                let Some(field) = this.fields.get(&named) else {
                    return;
                };
                match event {
                    InputEvent::Focus => field.offer_handles(window, cx),
                    InputEvent::PressEnter { .. } => {
                        let Some(message) = field.on_submit else {
                            return;
                        };
                        this.activate();
                        this.keep_keys_waiting(window, cx);
                        cx.emit(wire::Event::Message(message));
                    }
                    InputEvent::Blur | InputEvent::Change => {}
                }
            }
        ));
        let keyboard = crate::contract::os()
            .facts()
            .touch_first
            .then(|| keyboard::follow(engine, path.clone(), window, cx));
        Hears {
            _edits: edits,
            _events: events,
            _keyboard: keyboard,
        }
    }

    fn taken_up_from_the_tree_before(
        &mut self,
        path: &AuthoredPath,
        mut field: Field,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let wire::Node::Field {
            value,
            cursor,
            generation,
            revision,
            tokens,
            marks,
            conceal,
            on_change,
            ..
        } = node
        else {
            return field;
        };
        let _told_to_the_tree_before = field.settle(Made::Observed, window, cx);
        field._hears = Self::hears_field(&field.engine, path, window, cx);
        field.on_change = *on_change;
        field.tab_released = false;
        field.coloured = None;
        field.colouring = None;
        field.owned = Default::default();
        field.stood = None;
        field.said = None;
        let is_between_documents = field.newest_document() != field.generation;
        let told = if is_between_documents {
            None
        } else if field.holds_what_was_written_on(value, *revision) {
            field.generation = *generation;
            let told = field.what_the_view_has_yet_to_hear(*revision, *cursor, cx);
            field.frame(*revision, None);
            told
        } else {
            field.adopt(
                *generation,
                value,
                tokens,
                marks,
                conceal,
                cursor.range(),
                window,
                cx,
            )
        };
        if let Some(event) = told {
            cx.emit(event);
        }
        field
    }

    /// A field's pixels, which its keys and its caret draw alone.
    fn field_part(&mut self, path: AuthoredPath, cx: &mut Context<Self>) -> gpui_kit::Part {
        let field = self.fields.get_mut(&path).expect("field inserted");
        field.layer = self.layer_from;
        let mut owned = std::mem::take(&mut field.owned);
        let at = path.clone();
        let part = self.part(
            &mut owned,
            move |tree, window, cx| {
                let pixels = tree.field_pixels(&at, window, cx)?;
                let typed = typed::Typed {
                    tree: cx.entity().downgrade(),
                    path: at.clone(),
                    pixels,
                };
                Some(typed.into_any_element())
            },
            cx,
        );
        self.fields.get_mut(&path).expect("field inserted").owned = owned;
        part
    }

    fn field_pixels(
        &self,
        path: &AuthoredPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let field = self.fields.get(path)?;
        let look = field.look.as_ref()?;
        let engine = field.engine.clone();
        let contract = field.contract.clone();
        let fills = field.fills;
        let (_, style) = placed(&look.style);
        let touch_handles = engine_edits_touched_text()
            .then(|| touch_handles::layer(&engine, cx))
            .flatten();
        let ringed = field.is_focused(window) && !look.disabled && !look.caret_only;
        let touched = {
            let path = path.clone();
            cx.listener(move |this, event: &MouseDownEvent, window, _| {
                this.field_touched(&path, event, window)
            })
        };
        let token = (!field.drawn.is_empty()).then(|| {
            let (tree, path) = (cx.entity().downgrade(), path.clone());
            let standing = self.standing().while_drawn();
            move |token: &InlineTokenContext, window: &mut Window, cx: &mut App| {
                let id = token.token().id().clone();
                let drawn = standing().and_then(|standing| {
                    let drawn = tree.update(cx, |tree, cx| {
                        tree.drawn_token(&path, &id, &standing, window, cx)
                    });
                    drawn.ok().flatten()
                });
                let as_text = || {
                    div()
                        .child(token.token().label().clone())
                        .into_any_element()
                };
                drawn.unwrap_or_else(as_text)
            }
        });
        let pixels = match &engine {
            Engine::Line(state) => {
                let mut input = Input::new(state)
                    .when_some(token, |input, token| input.token(token))
                    .id(host_id("input"))
                    .disabled(look.disabled)
                    .readonly(look.read_only)
                    .focus_bordered(false)
                    .line_height(gpui_kit::relative(1.4))
                    .py_0()
                    .refine_style(&style);
                if look.secure {
                    input = input.content_type(InputContentType::Password);
                }
                let input = crate::a11y::around_field(input, ringed, crate::a11y::ink(cx));
                div()
                    .size_full()
                    .child(input.role(gpui_kit::component::RoleOverride::Presentational))
                    .child(contract.element())
                    .children(touch_handles)
                    .capture_any_mouse_down(touched)
                    .into_any_element()
            }
            Engine::Area(state) => {
                let pressed = path.clone();
                let area = Textarea::new(state).when_some(token, |area, token| area.token(token));
                // A height it is given may be less than its rows come to.
                let area = match fills {
                    true => (div().size_full().overflow_hidden().child(area)).into_any_element(),
                    false => area.into_any_element(),
                };
                let words = div()
                    .id(host_id("words"))
                    .relative()
                    .w_full()
                    .when(fills, |element| element.h_full())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event, window, cx| {
                            this.field_pressed(&pressed, event, window, cx)
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .child(area)
                            .child(contract.element())
                            .children(touch_handles)
                            .when(fills, |field| field.h_full())
                            .capture_any_mouse_down(touched),
                    );
                #[cfg(any(test, feature = "test-support"))]
                let words = {
                    use gpui_kit::test::TestSupportExt as _;
                    words.test_support()
                };
                let mut element = div().relative().id(host_id("field"));
                *element.style() = style;
                let element =
                    crate::a11y::around_field(element, ringed, crate::a11y::ink(cx)).child(words);
                #[cfg(any(test, feature = "test-support"))]
                let element = {
                    use gpui_kit::test::TestSupportExt as _;
                    element.test_support()
                };
                element.into_any_element()
            }
        };
        Some(pixels)
    }

    fn drawn_token(
        &mut self,
        path: &AuthoredPath,
        id: &str,
        standing: &Standing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let drawn = &self.fields.get(path)?.drawn;
        let node = drawn.iter().find(|(token, _)| token == id)?.1.clone();
        let parent = std::mem::replace(&mut self.authored_path, path.clone());
        let element = self.standing_at(standing, |tree| tree.node(&node, window, cx));
        self.authored_path = parent;
        Some(element)
    }

    fn colour_field(&mut self, path: &AuthoredPath, cx: &mut Context<Self>) {
        let reader = self.supplies.code.clone();
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        let code = field.code_in();
        let Some(reader) = reader.filter(|_| !code.is_empty()) else {
            (field.coloured, field.colouring) = (None, None);
            if !field.colours.is_empty() {
                field.colours.clear();
                field.paint_marks(cx);
            }
            return;
        };
        let (generation, revision) = (field.generation, field.revision);
        let asked = (field.coloured.as_ref()).is_some_and(|(at, then, read)| {
            (*at == generation) & (*then == revision) & (*read == code)
        });
        if asked {
            return;
        }
        let reads: Vec<_> = (code.iter())
            .map(|(range, language)| {
                let text = std::sync::Arc::from(&field.text[range.clone()]);
                let read = reader.spans(language.clone(), text);
                let start = range.start;
                async move { (start, read.await) }
            })
            .collect();
        field.coloured = Some((generation, revision, code));
        let path = path.clone();
        field.colouring = Some(cx.spawn(async move |tree, cx| {
            let read = futures::future::join_all(reads).await;
            let _ = tree.update(cx, |tree, cx| {
                tree.field_coloured(&path, (generation, revision), &read, cx)
            });
        }));
    }

    fn field_coloured(
        &mut self,
        path: &AuthoredPath,
        asked: (u64, u64),
        read: &[(usize, crate::code::Read)],
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        if (field.generation, field.revision) != asked {
            return;
        }
        if (read.iter()).any(|(_, read)| matches!(read, crate::code::Read::Unread)) {
            field.coloured = None;
        }
        field.colours = (read.iter())
            .filter_map(|(from, read)| match read {
                crate::code::Read::Spans(spans) => Some(spans.iter().map(move |span| {
                    let range = from + span.range.start..from + span.range.end;
                    (range.into(), span.capture.clone())
                })),
                _ => None,
            })
            .flatten()
            .collect();
        field.paint_marks(cx);
    }

    fn field_observed(&mut self, path: &AuthoredPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        if engine_edits_touched_text() {
            touch_handles::shut_the_kits_menu(&field.engine, cx);
        }
        let Some((event, typed)) = field.settle(Made::Observed, window, cx) else {
            return;
        };
        let landed = field.land(window, cx);
        self.colour_field(path, cx);
        if window.is_a11y_active() {
            self.touch(path, cx);
        }
        if typed {
            self.activated(Default::default(), None, Default::default());
        }
        for event in event.into_iter().chain(landed) {
            cx.emit(event);
        }
    }

    pub(super) fn is_typed_in(&self, window: &Window, cx: &App) -> bool {
        self.fields
            .values()
            .any(|field| field.is_focused(window) && field.is_editable(cx))
    }

    pub(super) fn field_key(
        &mut self,
        keystroke: &Keystroke,
        stack: &[KeyContext],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(
            keystroke.key.as_str(),
            "shift" | "control" | "alt" | "platform" | "function"
        ) {
            return false;
        }
        let mut focused = None;
        for (path, field) in self.fields.iter_mut() {
            match field.is_focused(window) {
                true => focused = Some(path.clone()),
                false => field.tab_released = false,
            }
        }
        let Some(path) = focused else {
            return false;
        };
        let field = self.fields.get_mut(&path).expect("the focused field");
        if field.composing(window, cx) {
            field.tab_released = false;
            window.prevent_default();
            return true;
        }
        let held = match field.key(keystroke, window, cx) {
            Pressed::Claimed(event) => {
                self.paste_key(window);
                self.keep_keys_waiting(window, cx);
                cx.emit(*event);
                window.prevent_default();
                cx.stop_propagation();
                true
            }
            Pressed::Taken => {
                window.prevent_default();
                cx.stop_propagation();
                true
            }
            Pressed::Passed if typed(keystroke) & field.is_editable(cx) => {
                window.prevent_default();
                true
            }
            Pressed::Passed => bound_within(keystroke, stack, cx),
        };
        if keystroke.key != "escape" {
            let gives = super::commands::given_by(keystroke);
            self.activated(Default::default(), None, gives);
        }
        held
    }

    fn field_pressed(
        &mut self,
        path: &AuthoredPath,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate_holding(event.modifiers);
        let Some(Field {
            engine: Engine::Area(state),
            ..
        }) = self.fields.get(path)
        else {
            return;
        };
        let state = state.clone();
        let on_the_words = state.read(cx).input_bounds().contains(&event.position);
        state.update(cx, |state, cx| {
            if !on_the_words {
                let end = state.value().len();
                state.set_selected_range(end..end, cx);
            }
            state.focus(window, cx);
        });
    }

    fn field_touched(&self, path: &AuthoredPath, event: &MouseDownEvent, window: &Window) {
        let Some(field) = self.fields.get(path) else {
            return;
        };
        let pressed_again_while_it_holds_the_keys = event.button == MouseButton::Left
            && engine_edits_touched_text()
            && field.is_focused(window);
        if pressed_again_while_it_holds_the_keys {
            keyboard::raise(field, window);
        }
    }
}

impl Field {
    fn configuration(&self) -> gpui_kit::TextInputConfiguration {
        super::gpui_of::text_input(&self.text_input.configuration(self.secure))
    }

    fn keyboard(&self) -> crate::contract::Keyboard {
        let paste = crate::contract::EditAction::Paste.chord();
        crate::contract::Keyboard {
            kind: self.text_input.virtual_keyboard,
            secure: self.secure,
            takes_pictures: self.claims_key(&key_state(&paste)),
        }
    }

    fn claims_key(&self, key: &wire::keyboard::KeyState) -> bool {
        let mac_modifiers = crate::contract::os().facts().mac_modifiers;
        (self.claims.iter()).any(|claim| claim.matches(key, mac_modifiers))
    }

    pub(super) fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub(super) fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Whether what is typed goes here: a finger's press elsewhere takes the focus before its answer
    /// may give it back, and a key's answer moves it before that is drawn.
    pub(super) fn is_typed_in(&self, window: &Window) -> bool {
        window.types_in(&self.focus)
    }

    fn is_editable(&self, cx: &App) -> bool {
        engine!(&self.engine, |state| state.read(cx).is_editable())
    }

    fn offer_handles(&self, window: &Window, cx: &mut App) {
        let reading = self
            .look
            .as_ref()
            .is_some_and(|look| look.read_only && !look.disabled);
        let offer = reading && self.is_focused(window) && engine_edits_touched_text();
        if offer {
            engine!(&self.engine, |state| state
                .update(cx, |state, cx| state.show_touch_handles(cx)));
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        engine!(&self.engine, |state| state
            .update(cx, |state, cx| { state.focus(window, cx) }));
    }

    pub(super) fn value(&self, cx: &App) -> String {
        engine!(&self.engine, |state| state.read(cx).value().to_string())
    }

    #[cfg(test)]
    pub(super) fn colours(&self) -> &[(wire::TextRange, std::sync::Arc<str>)] {
        &self.colours
    }

    #[cfg(test)]
    pub(super) fn selection(&self, cx: &App) -> Range<usize> {
        engine!(&self.engine, |state| state.read(cx).selected_range())
    }

    fn newest_document(&self) -> u64 {
        let adopted = |deferred: &Deferred| match deferred {
            Deferred::Adopt { generation, .. } => Some(*generation),
            Deferred::Ask(_) => None,
        };
        (self.deferred.iter().rev())
            .find_map(adopted)
            .unwrap_or(self.generation)
    }

    fn edits_since(&self, revision: u64) -> impl Iterator<Item = wire::Edit> {
        (self.log.iter())
            .filter(move |(at, _)| *at > revision)
            .map(|(_, edit)| *edit)
    }

    fn holds_what_was_written_on(&self, value: &str, revision: u64) -> bool {
        let written = self.edits_since(revision).reduce(wire::Edit::then);
        let is_written_in = |edit: wire::Edit| {
            let from = edit.range.range();
            let to = from.start..from.start + edit.len as usize;
            let left_alone = text_beside(value, from);
            left_alone.is_some() && left_alone == text_beside(&self.text, to)
        };
        self.text == value || written.is_some_and(is_written_in)
    }

    fn what_the_view_has_yet_to_hear(
        &self,
        revision: u64,
        cursor: wire::TextRange,
        cx: &App,
    ) -> Option<wire::Event> {
        let is_as_it_knows = (self.revision, self.cursor) == (revision, cursor);
        let has_heard = is_as_it_knows & self.preedit.is_none();
        if has_heard {
            return None;
        }
        let tokens = engine!(&self.engine, |state| tokens_in(state.read(cx).tokens()));
        let written = self.edits_since(revision).reduce(wire::Edit::then);
        self.text_event(written, wire::ChangedBy::Hand, tokens)
    }

    fn text_event(
        &self,
        edit: Option<wire::Edit>,
        by: wire::ChangedBy,
        tokens: Vec<wire::TextToken>,
    ) -> Option<wire::Event> {
        self.on_change.map(|handler| wire::Event::Text {
            handler,
            change: wire::TextChange {
                generation: self.generation,
                revision: self.revision,
                edit,
                text: self.text.clone(),
                cursor: self.cursor,
                preedit: self.preedit,
                tokens,
                marks: Some(reported(&self.marks)),
                by: Some(by),
            },
        })
    }

    pub(super) fn gives_addresses(&mut self) -> Vec<String> {
        match self.secure {
            true => Vec::new(),
            false => self.by_hand.gives(&self.text),
        }
    }

    fn composing(&self, window: &mut Window, cx: &mut App) -> bool {
        engine!(&self.engine, |state| state.update(cx, |state, cx| {
            state.marked_text_range(window, cx).is_some()
        }))
    }

    fn read(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> (
        String,
        wire::TextRange,
        Option<wire::TextRange>,
        Vec<wire::TextToken>,
    ) {
        engine!(&self.engine, |state| state.update(cx, |state, cx| {
            let text = state.value().to_string();
            let cursor = wire::TextRange::from(state.selected_range());
            let preedit = state
                .marked_text_range(window, cx)
                .map(|range| wire::TextRange::from(crate::text_input::bytes(&text, range)));
            (text, cursor, preedit, tokens_in(state.tokens()))
        }))
    }

    fn set_fills(&mut self, fills: bool, cap: Option<usize>, cx: &mut App) {
        if (self.fills, self.cap) == (fills, cap) {
            return;
        }
        self.fills = fills;
        self.cap = cap;
        if let Engine::Area(state) = &self.engine {
            let rows = cap.filter(|_| !fills).unwrap_or(usize::MAX);
            state.update(cx, |state, cx| state.set_auto_grow(1, rows, cx));
        }
    }

    pub(super) fn words(&self, cx: &App) -> Words {
        engine!(&self.engine, |state| {
            let state = state.read(cx);
            Words {
                text: state.value().to_string(),
                tokens: tokens_in(state.tokens()),
                marks: self.marks.clone(),
                conceal: self.conceal.clone(),
                cursor: state.selected_range(),
            }
        })
    }

    fn install(
        &self,
        value: &str,
        tokens: &[wire::TextToken],
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut content = InputContent::new(value.to_owned());
        for token in tokens {
            let range = token.range.range();
            let Some(text) = value.get(range.clone()) else {
                continue;
            };
            if let Ok(next) = content
                .clone()
                .with_token(range, InlineToken::new(token.id.clone(), text.to_owned()))
            {
                content = next;
            }
        }
        engine!(&self.engine, |state| state.update(cx, |state, cx| {
            state.set_value_and_selection(content, selection, window, cx);
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn adopt(
        &mut self,
        generation: u64,
        value: &str,
        tokens: &[wire::TextToken],
        marks: &[wire::TextMark],
        conceal: &[wire::TextConceal],
        cursor: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<wire::Event> {
        if self.composing(window, cx) {
            self.deferred.push(Deferred::Adopt {
                generation,
                value: value.to_owned(),
                tokens: tokens.to_vec(),
                marks: marks.to_vec(),
                conceal: conceal.to_vec(),
                cursor,
            });
            return None;
        }
        self.generation = generation;
        self.install(value, tokens, cursor, window, cx);
        self.marks = marks.to_vec();
        self.conceal = conceal.to_vec();
        self.view_conceal = conceal.into();
        self.paint_marks(cx);
        self.conceal_markup(cx);
        self.log.clear();
        self.settle(Made::Adopted, window, cx)
            .and_then(|(event, _)| event)
    }

    fn hold_look(
        &mut self,
        generation: u64,
        marks: &[wire::TextMark],
        conceal: &[wire::TextConceal],
    ) {
        for deferred in &mut self.deferred {
            match deferred {
                Deferred::Adopt {
                    generation: awaited,
                    marks: held_marks,
                    conceal: held_conceal,
                    ..
                } if *awaited == generation => {
                    *held_marks = marks.to_vec();
                    *held_conceal = conceal.to_vec();
                }
                _ => {}
            }
        }
    }

    pub(super) fn frame(&mut self, revision: u64, queued: Option<u64>) {
        let held = self.deferred.iter().filter_map(|deferred| match deferred {
            Deferred::Ask(command) => command.read_at().map(|(_, revision)| revision),
            Deferred::Adopt { .. } => None,
        });
        let floor = held.chain(queued).fold(revision, u64::min);
        self.log.retain(|(at, _)| *at > floor);
    }

    fn settle(
        &mut self,
        made: Made,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(Option<wire::Event>, bool)> {
        if matches!(made, Made::Pointed | Made::Adopted) {
            self.offer_handles(window, cx);
        }
        let (text, cursor, preedit, tokens) = self.read(window, cx);
        let replays = engine!(&self.engine, |state| state.read(cx).history_replays());
        let is_replayed = std::mem::replace(&mut self.replays, replays) != replays;
        let by = match made {
            Made::Observed if is_replayed => wire::ChangedBy::History,
            Made::Observed => wire::ChangedBy::Hand,
            Made::Asked(_) | Made::Pointed | Made::Adopted => wire::ChangedBy::View,
        };
        let changed = text != self.text;
        if !changed && cursor == self.cursor && preedit == self.preedit {
            return None;
        }
        let mut edit = None;
        if changed {
            self.revision += 1;
            let edits = match made {
                Made::Asked(edits) => edits,
                Made::Observed | Made::Pointed => wire::changed_span(&self.text, &text)
                    .map(|(range, text)| wire::Edit {
                        range,
                        len: text.len() as u32,
                    })
                    .into_iter()
                    .collect(),
                Made::Adopted => Vec::new(),
            };
            for each in &edits {
                self.log.push((self.revision, *each));
                self.colours = carry_colours(&self.colours, *each);
            }
            if !edits.is_empty() {
                self.marks = wire::carry_marks(&self.marks, edits.iter().copied());
                self.conceal = wire::carry_conceal(&self.conceal, edits.iter().copied());
                self.paint_marks(cx);
                self.conceal_markup(cx);
            }
            edit = edits.into_iter().reduce(wire::Edit::then);
            match edit {
                Some(edit) => self.by_hand.edited(edit, by, &self.text),
                None => {
                    self.colours.clear();
                    self.by_hand = Default::default();
                }
            }
            self.text = text;
            self.by_hand.stands_in(&self.text);
        }
        self.cursor = cursor;
        self.preedit = preedit;
        Some((self.text_event(edit, by, tokens), changed))
    }

    fn restyle(&mut self, marks: &[wire::TextMark], revision: u64, cx: &mut App) {
        let told = wire::carry_marks(marks, self.edits_since(revision));
        if self.marks == told {
            return;
        }
        self.marks = told;
        self.paint_marks(cx);
    }

    fn reconceal(&mut self, conceal: &[wire::TextConceal], revision: u64, cx: &mut App) {
        let told = wire::carry_conceal(conceal, self.edits_since(revision));
        if self.conceal == told {
            return;
        }
        self.conceal = told;
        self.paint_marks(cx);
        self.conceal_markup(cx);
    }

    fn conceal_markup(&self, cx: &mut App) {
        let concealed: Vec<gpui_kit::base::input::Concealed> = (self.conceal.iter())
            .map(|piece| {
                let hidden = (piece.hidden.iter())
                    .map(|hidden| (hidden.range.range(), hidden.shown.clone().into()))
                    .collect();
                gpui_kit::base::input::Concealed::new(piece.span.range(), hidden)
            })
            .collect();
        engine!(&self.engine, |state| state
            .update(cx, |state, cx| { state.set_concealed(concealed, cx) }));
    }

    /// What of the field is read as code: all of it where it has a language, else each block of code that
    /// names one.
    fn code_in(&self) -> Vec<CodeIn> {
        if let Some(language) = &self.language {
            return vec![(0..self.text.len(), language.clone())];
        }
        (self.marks.iter())
            .filter_map(|mark| match &mark.mark {
                wire::Mark::CodeBlock { language } if !language.is_empty() => {
                    Some((mark.range.range(), language.as_str().into()))
                }
                _ => None,
            })
            .filter(|(range, _)| self.text.get(range.clone()).is_some())
            .collect()
    }

    fn paint_marks(&mut self, cx: &mut App) {
        let colors = MarkColors::of(cx);
        self.colors = colors;
        let palette = crate::theme::palette(cx);
        let text = engine!(&self.engine, |state| state.read(cx).value());
        let decorations: Vec<TextDecoration> = (self.colours.iter())
            .filter_map(|(range, capture)| {
                let style = crate::code::palette::style(capture, &palette)?;
                Some(TextDecoration::new(range.range(), style))
            })
            .chain((self.marks.iter()).map(|mark| mark_decoration(mark, &text, colors)))
            .chain(
                (self.conceal.iter())
                    .flat_map(|piece| &piece.hidden)
                    .map(|hidden| {
                        let faint = gpui_kit::HighlightStyle {
                            color: Some(colors.markup),
                            ..Default::default()
                        };
                        TextDecoration::new(hidden.range.range(), faint)
                    }),
            )
            .collect();
        engine!(&self.engine, |state| state
            .update(cx, |state, cx| state.set_decorations(decorations, cx)));
    }

    fn edge_claimed(&self, key: &wire::keyboard::KeyState, cx: &mut App) -> bool {
        let mac = crate::contract::os().facts().mac_modifiers;
        let mut matching = self
            .edge_claims
            .iter()
            .filter(|edge| edge.claim.matches(key, mac))
            .peekable();
        if matching.peek().is_none() {
            return false;
        }
        let (text, cursor) = engine!(&self.engine, |state| {
            let state = state.read(cx);
            (
                state.value().to_string(),
                wire::TextRange::from(state.selected_range()),
            )
        });
        let engine = &self.engine;
        matching.any(|claim| {
            claim.holds(&text, cursor, |edge| {
                on_row(engine, &text, cursor, edge, cx)
            })
        })
    }

    fn land(&mut self, window: &mut Window, cx: &mut App) -> Vec<wire::Event> {
        if self.preedit.is_some() || self.deferred.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut self.deferred)
            .into_iter()
            .filter_map(|deferred| match deferred {
                Deferred::Ask(command) => self.ask(command, window, cx),
                Deferred::Adopt {
                    generation,
                    value,
                    tokens,
                    marks,
                    conceal,
                    cursor,
                } => self.adopt(
                    generation, &value, &tokens, &marks, &conceal, cursor, window, cx,
                ),
            })
            .collect()
    }

    pub(super) fn holds_the_text_of(&self, command: &wire::WidgetCommand) -> bool {
        let asked_of = command.read_at().map(|(generation, _)| generation);
        asked_of == Some(self.generation)
    }

    /// Whether the text held is of the document that `node`, this field in the tree now, shows.
    pub(super) fn holds_the_text_in(&self, node: &wire::Node) -> bool {
        matches!(node, wire::Node::Field { generation, .. } if *generation == self.generation)
    }

    pub(super) fn ask(
        &mut self,
        command: wire::WidgetCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<wire::Event> {
        let (generation, revision) = command.read_at()?;
        match generation.cmp(&self.generation) {
            std::cmp::Ordering::Less => return None,
            std::cmp::Ordering::Greater => {
                self.deferred.push(Deferred::Ask(command));
                return None;
            }
            std::cmp::Ordering::Equal => {}
        }
        if self.composing(window, cx) {
            self.deferred.push(Deferred::Ask(command));
            return None;
        }
        let since: Vec<wire::Edit> = self.edits_since(revision).collect();
        let edits = match command {
            wire::WidgetCommand::Replace {
                range,
                text,
                token,
                cursor,
                ..
            } => {
                let rebased = wire::rebase(range, text.len(), cursor, since);
                vec![self.replace(rebased, text, token, window, cx)]
            }
            wire::WidgetCommand::TakeIn { edits, .. } => {
                self.take_in(wire::rebase_taken(edits, &since), window, cx)
            }
            _ => return None,
        };
        self.settle(Made::Asked(edits), window, cx)
            .and_then(|(event, _)| event)
    }

    fn replace(
        &mut self,
        rebased: wire::text::Rebased,
        text: String,
        token: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> wire::Edit {
        let range = clamp(rebased.range, self.text.len());
        let replacement = rebased.replacement(&self.text, &text);
        engine!(&self.engine, |state| state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            let range = state.selected_range();
            let before = state.value().len();
            let span = token.filter(|_| replacement == text && !text.is_empty());
            let landed = span.is_some_and(|id| {
                state
                    .replace_range_with_token(
                        range.clone(),
                        InlineToken::new(id, text.clone()),
                        window,
                        cx,
                    )
                    .is_ok()
            });
            if !landed {
                state.replace(replacement, window, cx);
            }
            let len = state.value().len() + range.len() - before;
            state.set_selected_range(clamp(rebased.cursor, state.value().len()), cx);
            wire::Edit {
                range: range.into(),
                len: len as u32,
            }
        }))
    }

    fn take_in(
        &mut self,
        edits: Vec<wire::TakenEdit>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<wire::Edit> {
        let end = self.text.len();
        engine!(&self.engine, |state| state.update(cx, |state, cx| {
            (edits.into_iter().rev())
                .map(|edit| {
                    let range = clamp(edit.range, end);
                    let before = state.value().len();
                    let token = edit.token.map(SharedString::from);
                    let range = state.take_in(range, edit.text, token, window, cx);
                    let len = state.value().len() + range.len() - before;
                    wire::Edit {
                        range: range.into(),
                        len: len as u32,
                    }
                })
                .collect()
        }))
    }

    pub(super) fn cursor_command(
        &mut self,
        command: &wire::WidgetCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<wire::Event> {
        use wire::WidgetCommand as C;
        let text = &self.text;
        let at = |index: u32| {
            text.grapheme_indices(true)
                .nth(index as usize)
                .map_or(text.len(), |(offset, _)| offset)
        };
        let range = match command {
            C::CursorFront { .. } => 0..0,
            C::CursorEnd { .. } => text.len()..text.len(),
            C::Cursor { position, .. } => at(*position)..at(*position),
            C::SelectAll { .. } => 0..text.len(),
            C::Select { start, end, .. } => at(*start).min(at(*end))..at(*start).max(at(*end)),
            _ => return None,
        };
        engine!(&self.engine, |state| state
            .update(cx, |state, cx| { state.set_selected_range(range, cx) }));
        self.settle(Made::Pointed, window, cx)
            .and_then(|(event, _)| event)
    }

    fn key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> Pressed {
        let released = std::mem::replace(&mut self.tab_released, keystroke.key == "escape");
        let plain_tab = keystroke.key == "tab"
            && !keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.platform
            && !keystroke.modifiers.function;
        let leaving = released && plain_tab;
        let key = key_state(keystroke);
        let by_claim = self.claims_key(&key);
        let by_edge = !by_claim && self.on_key.is_some() && self.edge_claimed(&key, cx);
        let claimed = by_claim | by_edge;
        if !leaving
            && let Some(handler) = self.on_key
            && claimed
        {
            return Pressed::Claimed(Box::new(wire::Event::KeyDown {
                handler,
                phase: wire::DispatchPhase::Bubble,
                event: wire::interactivity::KeyDown {
                    state: key,
                    repeat: false,
                    prefer_character_input: false,
                    at_micros: super::host_clock_micros(rt::time::Instant::now()),
                    inside: false,
                    typing: self.is_editable(cx),
                },
            }));
        }
        if plain_tab && !released && self.indent(keystroke.modifiers.shift, window, cx) {
            return Pressed::Taken;
        }
        Pressed::Passed
    }

    fn indent(&mut self, outward: bool, window: &mut Window, cx: &mut App) -> bool {
        let Engine::Area(state) = &self.engine else {
            return false;
        };
        let (text, selected, writable) = {
            let state = state.read(cx);
            (
                state.value().to_string(),
                state.selected_range(),
                state.is_editable(),
            )
        };
        if !writable {
            return false;
        }
        let Some((range, replacement, moved)) = indent(&text, selected, outward) else {
            return false;
        };
        state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(replacement, window, cx);
            state.set_selected_range(moved, cx);
        });
        true
    }
}

fn carry_colours(
    colours: &[(wire::TextRange, std::sync::Arc<str>)],
    edit: wire::Edit,
) -> Vec<(wire::TextRange, std::sync::Arc<str>)> {
    (colours.iter())
        .filter_map(|(range, capture)| {
            let (start, end) = (edit.map_after(range.start), edit.map(range.end));
            (start < end).then(|| (wire::TextRange { start, end }, capture.clone()))
        })
        .collect()
}

fn mark_decoration(mark: &wire::TextMark, text: &str, colors: MarkColors) -> TextDecoration {
    let decoration = TextDecoration::new(mark.range.range(), mark_style(&mark.mark, colors));
    let has_lines = || (text.get(mark.range.range())).is_some_and(|code| code.contains('\n'));
    let mono = || crate::fonts::app_family(&design::fonts::FAMILY_MONO.into());
    match mark.mark {
        wire::Mark::Code => {
            let room = if has_lines() { 0. } else { design::spacing::XS };
            decoration.with_font_family(mono()).with_fill(TextFill {
                color: colors.code,
                corners: px(design::spacing::XXS as f32),
                outset: px(design::spacing::HAIR as f32),
                pad: px(room as f32),
            })
        }
        // the lines of ticks give a box of several its room above and below
        wire::Mark::CodeBlock { .. } => {
            let [ground, border] = colors.code_box;
            let outset = if has_lines() {
                0.
            } else {
                design::spacing::HAIR
            };
            decoration.with_font_family(mono()).with_line_box(LineBox {
                ground,
                border,
                corners: px(design::radius::CARD as f32),
                inset: px(design::spacing::SM as f32),
                outset: px(outset as f32),
            })
        }
        _ => decoration,
    }
}

fn reported(marks: &[wire::TextMark]) -> Vec<wire::TextMark> {
    (marks.iter())
        .filter(|mark| mark.mark.reported())
        .cloned()
        .collect()
}

fn mark_style(mark: &wire::Mark, colors: MarkColors) -> gpui_kit::HighlightStyle {
    let line = |color| gpui_kit::UnderlineStyle {
        thickness: px(1.),
        color: Some(color),
        wavy: false,
    };
    let wash = |strong: bool| colors.warning.opacity(if strong { 0.4 } else { 0.18 });
    match mark {
        wire::Mark::Strong => gpui_kit::HighlightStyle {
            font_weight: Some(gpui_kit::FontWeight::BOLD),
            ..Default::default()
        },
        wire::Mark::Emphasis => gpui_kit::HighlightStyle {
            font_style: Some(gpui_kit::FontStyle::Italic),
            ..Default::default()
        },
        wire::Mark::Code | wire::Mark::CodeBlock { .. } => gpui_kit::HighlightStyle::default(),
        wire::Mark::Strikethrough => gpui_kit::HighlightStyle {
            strikethrough: Some(gpui_kit::StrikethroughStyle {
                thickness: px(1.),
                color: None,
            }),
            ..Default::default()
        },
        wire::Mark::Link(_) => gpui_kit::HighlightStyle {
            color: Some(colors.link),
            underline: Some(line(colors.link.opacity(0.5))),
            ..Default::default()
        },
        wire::Mark::Comment { chosen } => gpui_kit::HighlightStyle {
            background_color: Some(wash(*chosen)),
            underline: Some(line(colors.warning)),
            ..Default::default()
        },
        wire::Mark::Found { current } => gpui_kit::HighlightStyle {
            background_color: Some(wash(*current)),
            ..Default::default()
        },
    }
}

fn on_row(
    engine: &Engine,
    text: &str,
    cursor: wire::TextRange,
    edge: wire::Edge,
    cx: &mut App,
) -> bool {
    let caret = (cursor.end as usize).min(text.len());
    let before = &text[..caret];
    let line = before.matches('\n').count();
    let column = caret - before.rfind('\n').map_or(0, |at| at + 1);
    let (row, rows) = engine!(engine, |state| {
        let map = state.read(cx).display_map();
        let row = map
            .buffer_pos_to_display_pos(BufferPoint::new(line, column))
            .row;
        (row, map.display_row_count())
    });
    match edge == wire::Edge::FirstRow {
        true => row == 0,
        false => row + 1 >= rows,
    }
}

fn text_beside(text: &str, range: Range<usize>) -> Option<(&str, &str)> {
    Some((text.get(..range.start)?, text.get(range.end..)?))
}

fn clamp(range: wire::TextRange, len: usize) -> Range<usize> {
    let start = (range.start as usize).min(len);
    let end = (range.end as usize).min(len);
    start.min(end)..start.max(end)
}

const INDENT: &str = "  ";

fn indent(
    text: &str,
    selected: Range<usize>,
    outward: bool,
) -> Option<(Range<usize>, String, Range<usize>)> {
    let lo = selected.start.min(selected.end);
    let hi = selected.start.max(selected.end);
    let typing = lo == hi && !outward;
    if typing {
        let at = lo + INDENT.len();
        return Some((lo..lo, INDENT.to_owned(), at..at));
    }
    let head = text[..lo].rfind('\n').map_or(0, |at| at + 1);
    let mut lines = String::new();
    let mut edits: Vec<(usize, usize, usize)> = Vec::new();
    let mut at = head;
    for line in text[head..].split_inclusive('\n') {
        let touched = at == head || at < hi;
        if !touched {
            break;
        }
        match outward {
            true => {
                let shed = outdent(line);
                edits.push((at, 0, shed));
                lines.push_str(&line[shed..]);
            }
            false => {
                edits.push((at, INDENT.len(), 0));
                lines.push_str(INDENT);
                lines.push_str(line);
            }
        }
        at += line.len();
    }
    let nothing_to_shed = edits
        .iter()
        .all(|(_, added, removed)| *added + *removed == 0);
    if nothing_to_shed {
        return None;
    }
    let shifted = |offset: usize| {
        let mut moved = offset;
        for &(start, added, removed) in &edits {
            if start > offset {
                break;
            }
            moved += added;
            moved -= removed.min(offset - start);
        }
        moved
    };
    Some((
        head..at,
        lines,
        shifted(selected.start)..shifted(selected.end),
    ))
}

fn outdent(line: &str) -> usize {
    if line.starts_with('\t') {
        return 1;
    }
    line.bytes()
        .take(INDENT.len())
        .take_while(|byte| *byte == b' ')
        .count()
}

fn lines_wrap(style: &gpui_kit::StyleRefinement) -> bool {
    style.text.white_space != Some(gpui_kit::WhiteSpace::Nowrap)
}

fn field_rows(
    style: &gpui_kit::StyleRefinement,
    ambient: &gpui_kit::TextStyle,
    laid: Option<Pixels>,
    rem_size: Pixels,
) -> Option<usize> {
    use gpui_kit::{AbsoluteLength, DefiniteLength, Length, Refineable as _};
    let Some(Length::Definite(DefiniteLength::Absolute(max))) = style.max_size.height else {
        return None;
    };
    let padding = |length: Option<DefiniteLength>| match length {
        Some(DefiniteLength::Absolute(length)) => length.to_pixels(rem_size),
        _ => px(0.),
    };
    let border = |width: Option<AbsoluteLength>| width.map_or(px(0.), |w| w.to_pixels(rem_size));
    let frame = padding(style.padding.top)
        + padding(style.padding.bottom)
        + border(style.border_widths.top)
        + border(style.border_widths.bottom);
    let row = laid.unwrap_or_else(|| {
        let mut text = ambient.clone();
        text.refine(&style.text);
        text.line_height_in_pixels(rem_size)
    });
    let within_layout_rounding = px(0.5);
    let rows = (max.to_pixels(rem_size) - frame + within_layout_rounding) / row;
    Some((rows.floor() as usize).max(1))
}

fn placed(
    style: &gpui_kit::StyleRefinement,
) -> (gpui_kit::StyleRefinement, gpui_kit::StyleRefinement) {
    let mut drawn = style.clone();
    let placed = gpui_kit::StyleRefinement {
        position: drawn.position.take(),
        inset: std::mem::take(&mut drawn.inset),
        margin: std::mem::take(&mut drawn.margin),
        align_self: drawn.align_self.take(),
        flex_grow: drawn.flex_grow.take(),
        flex_shrink: drawn.flex_shrink.take(),
        flex_basis: drawn.flex_basis.take(),
        grid_location: drawn.grid_location.take(),
        size: drawn.size.clone(),
        min_size: drawn.min_size.clone(),
        max_size: drawn.max_size.clone(),
        ..Default::default()
    };
    for size in [&mut drawn.size, &mut drawn.min_size, &mut drawn.max_size] {
        for length in [&mut size.width, &mut size.height] {
            if let Some(gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Fraction(fraction))) =
                length
            {
                *fraction = 1.;
            }
        }
    }
    (placed, drawn)
}

mod by_hand;
mod touch_handles;

mod keyboard {
    use super::*;
    use crate::soft_keyboard;

    pub(super) fn raise(field: &Field, window: &Window) {
        let raised_for = engine!(&field.engine, |state| state.entity_id());
        soft_keyboard::raise(raised_for, field.keyboard(), window);
    }

    pub(super) fn follow(
        engine: &Engine,
        path: AuthoredPath,
        window: &mut Window,
        cx: &mut Context<ViewTree>,
    ) -> [Subscription; 2] {
        let focus = engine!(engine, |state| state.read(cx).focus_handle(cx));
        let field = engine!(engine, |state| state.entity_id());
        let up = cx.on_focus(&focus, window, move |tree, window, _| {
            if let Some(focused) = tree.fields.get(&path) {
                raise(focused, window);
            }
        });
        let down = cx.on_blur(&focus, window, move |_, window, cx| {
            soft_keyboard::let_go(field, window, cx)
        });
        [up, down]
    }
}

fn engine_edits_touched_text() -> bool {
    let facts = crate::contract::os().facts();
    facts.touch_first && !facts.os_edits_touched_text
}

fn key_state(keystroke: &Keystroke) -> wire::keyboard::KeyState {
    wire::keyboard::KeyState::from(&super::gpui_of::view::keystroke(keystroke))
}

fn typed(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    let text = (keystroke.key_char.as_deref())
        .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control));
    text && !modifiers.control && !modifiers.platform && !modifiers.function
}

fn bound_within(keystroke: &Keystroke, stack: &[KeyContext], cx: &App) -> bool {
    let Some((_, around)) = stack.split_last() else {
        return false;
    };
    let bindings = cx.key_bindings();
    let bindings = bindings.borrow();
    let (bound, _) = bindings.bindings_for_input(std::slice::from_ref(keystroke), stack);
    (bound.iter())
        .any(|binding| (binding.predicate()).is_some_and(|predicate| !predicate.eval(around)))
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "what a view sends has whatever size it was given"
)]
mod tests {
    use super::{MarkColors, field_rows, indent, mark_style, reported, wire};
    use gpui_kit::{Styled as _, TextStyle, div, px, rems};

    #[test]
    fn a_textarea_grows_to_the_rows_its_max_height_holds_in_rems_or_pixels() {
        let rem_size = px(16.);
        let ambient = TextStyle::default();
        let line = rems(1.5);
        let pad = rems(0.625);
        let five_lines = rems(line.0 * 5. + pad.0 * 2. + 2. / 16.);
        let mut phone = div()
            .max_h(five_lines)
            .py(pad)
            .border_1()
            .text_size(rems(1.))
            .line_height(line);
        assert_eq!(field_rows(phone.style(), &ambient, None, rem_size), Some(5));
        assert_eq!(
            field_rows(phone.style(), &ambient, None, px(20.)),
            Some(5),
            "the same rems at a larger text size still hold five rows"
        );
        let mut no_room_for_the_border = div()
            .max_h(rems(line.0 * 5. + pad.0 * 2.))
            .py(pad)
            .border_1()
            .line_height(line);
        assert_eq!(
            field_rows(no_room_for_the_border.style(), &ambient, None, rem_size),
            Some(4),
            "the border takes its two pixels from the rows"
        );
        let mut desktop = div().max_h(px(200.)).py(px(10.)).text_size(px(16.));
        let mut ambient_sized = ambient.clone();
        ambient_sized.font_size = px(16.).into();
        let desktop_row = ambient_sized.line_height_in_pixels(rem_size);
        assert_eq!(
            field_rows(desktop.style(), &ambient, None, rem_size),
            Some((px(180.) / desktop_row).floor() as usize),
            "no line height of its own: the ambient one at the field's size"
        );
        assert_eq!(
            field_rows(desktop.style(), &ambient, Some(px(40.)), rem_size),
            Some(4),
            "a laid-out line height wins over the guess"
        );
        for design_line in [17., 20., 21., 22., 24.] {
            let root = 13.;
            let mut exact = div()
                .max_h(rems((design_line * 5. + 10. * 2. + 2.) / root))
                .py(rems(10. / root))
                .border_1()
                .text_size(rems(15. / root))
                .line_height(rems(design_line / root));
            assert_eq!(
                field_rows(exact.style(), &ambient, None, px(root)),
                Some(5),
                "a max height of exactly five {design_line} px rows holds five, whatever f32 makes of it"
            );
        }
        let mut unbounded = div().py(pad);
        assert_eq!(
            field_rows(unbounded.style(), &ambient, None, rem_size),
            None
        );
    }

    #[test]
    fn a_find_mark_is_a_wash_without_a_line_and_is_never_reported_back() {
        let colour = gpui_kit::hsla(0.12, 0.9, 0.5, 1.);
        let colors = MarkColors {
            code: colour,
            code_box: [colour; 2],
            link: colour,
            warning: colour,
            markup: colour,
        };
        let found = |current| mark_style(&wire::Mark::Found { current }, colors);
        let comment = mark_style(&wire::Mark::Comment { chosen: false }, colors);
        assert!(found(false).underline.is_none() && found(true).underline.is_none());
        assert!(
            comment.underline.is_some(),
            "a comment keeps its line, so a match on commented words still shows both"
        );
        let wash = |style: gpui_kit::HighlightStyle| style.background_color.map(|color| color.a);
        assert!(
            wash(found(true)) > wash(found(false)),
            "the current match is the stronger wash"
        );
        let mark = |start, end, mark| wire::TextMark {
            range: wire::TextRange { start, end },
            mark,
        };
        let held = [
            mark(0, 3, wire::Mark::Found { current: true }),
            mark(0, 5, wire::Mark::Comment { chosen: false }),
            mark(6, 9, wire::Mark::Found { current: false }),
            mark(6, 9, wire::Mark::Strong),
        ];
        assert_eq!(
            reported(&held),
            vec![
                mark(0, 5, wire::Mark::Comment { chosen: false }),
                mark(6, 9, wire::Mark::Strong),
            ]
        );
    }

    #[test]
    fn tab_indents_a_caret_a_block_and_gives_it_back() {
        let after = |text: &str, selected, outward| {
            indent(text, selected, outward).map(|(range, lines, moved)| {
                let mut next = text.to_owned();
                next.replace_range(range, &lines);
                (next, moved)
            })
        };
        assert_eq!(after("ab", 1..1, false), Some(("a  b".into(), 3..3)));
        assert_eq!(
            after("one\ntwo\nthree", 1..9, false),
            Some(("  one\n  two\n  three".into(), 3..15))
        );
        assert_eq!(
            after("one\ntwo\nthree", 0..8, false),
            Some(("  one\n  two\nthree".into(), 2..12))
        );
        assert_eq!(
            after("  one\n\ttwo\nthree", 2..12, true),
            Some(("one\ntwo\nthree".into(), 0..9))
        );
        assert_eq!(after("one", 0..3, true), None);
        assert_eq!(after("one", 1..1, true), None);
    }
}
