//! GPUI rendering of the existing WASM tree. Widget identities retain native
//! input state; interaction uses the same semantic events the views consume.

use crate::runtime::revised::Given;
use gpui_base::StyledExt as _;
use gpui_kit::MouseUpEvent;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::input::{Input, InputContentType, InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, CursorStyle, Div, Element, ElementId,
    Entity, EventEmitter, FocusHandle, Focusable as _, FollowMode, GlobalElementId, HitboxBehavior,
    Hsla, Image, ImageFormat, InspectorElementId, InteractiveElement as _, InteractiveText,
    IntoElement, KeyDownEvent, LayoutId, ListAlignment, ListSizingBehavior, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement as _, Pixels, Point, Render,
    RenderImage, ScrollHandle, SharedString, Size, Stateful, StatefulInteractiveElement as _,
    Styled, StyledImage as _, StyledText, Subscription, TextLayout, WeakFocusHandle, Window,
    canvas, div, fill, img, point, px, rgb, size,
};
use std::collections::HashMap;
use std::sync::Arc;
use view_wire as wire;

/// How far past its border a thing that sizes can still be taken hold of:
/// a desk window's edges, a view's divider. Its grip reaches this much out
/// into the gap around it.
pub const GRAB: f32 = 5.;

pub(crate) use crate::runtime::host_clock_micros;

pub fn key_os() -> gpui_kit::OperatingSystem {
    if crate::contract::os().facts().mac_modifiers {
        gpui_kit::OperatingSystem::Mac
    } else {
        gpui_kit::OperatingSystem::Linux
    }
}

mod accessibility;
mod anchored;
mod app_mark;
pub use app_mark::{
    breathing, mark_in_the_middle, mark_place, outlines_of_duck_and_tape, tape_colour,
};
pub mod av;
mod boundary;
pub mod call;
mod canvas;
mod code;
mod commands;
mod copies;
mod cover;
pub mod deferred;
mod detent;
pub use detent::detent;
mod drawn;
mod dust;
mod embedded;
pub use av::OnNow;
pub use embedded::FramePlaced;
mod extent;
mod folding;
mod frame;
mod gif_frames;
pub(crate) mod gpui_of;
mod heirs;
mod hush;
mod index;
pub use drawn::DrawnStyles;
mod inputs;
mod inspect;
mod interactivity;
mod keys;
pub use keys::{KeysHome, at_home, on_the_way, passed_by_tab};
mod layout;
pub(crate) use layout::Scrolls;
pub use layout::scrollbar;
mod measure;
mod moving;
pub use measure::measure_text;
mod kept_picture;
pub(crate) use kept_picture::{FACE_SIDES, LOGO_SIDES};
pub use kept_picture::{KeptPicture, Worn};
mod network_mark;
pub use network_mark::network_mark;
mod opening;
pub use opening::{Landing, MarkStands, OpeningMark, opens_covered};
mod page_motion;
mod picture_resources;
mod pictures;
mod placed;
mod plays;
pub mod pointer;
mod reached;
mod rerenders;
mod ripple;
mod screen;
mod send_trace;
mod sensors;
mod sheet;
mod sideways;
pub use page_motion::Uncovers;
pub use sideways::SidewaysDrag;
mod sound;
pub mod spotlight;
mod stays;
mod stood;
pub use stays::{Bar, Risen, TitleRoom};
mod style;
mod supplies;
mod surfaces;
mod svg_check;
mod svg_letters;
mod svg_limits;
mod text;
mod tips;
mod title_row;
mod typed;
pub use title_row::{RowEnd, RowEnds};
mod unfolds;
mod uniform;
mod variable_list;
mod video;
pub mod web;
mod wheel;
pub(crate) mod zoom;

#[cfg(any(test, feature = "test-support"))]
mod test_support;
#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "what a view sends has whatever size it was given"
)]
mod tests;
#[cfg(any(test, feature = "test-support"))]
pub use test_support::{
    TestStyle, answered, draw_frame, in_a_live_room, plain_style, refresh_and_draw, sanitize_whole,
    sent, test_style, test_styles, wire_style,
};

use accessibility::accessible;
pub use accessibility::{Accessible, announce};
use canvas::{canvas_svg, native_canvas_commands, paint_canvas_commands};
pub use commands::dialog_entry;
use inputs::Field;
pub use inspect::{Inspected, Listening, address};
pub(crate) use picture_resources::{shrunk, viewer_item};
pub use pictures::PictureBytes;
use pictures::Rasters;
use sensors::SensorState;
use style::{has_named_overlay, named_overlay, named_sheet, native_cursor};
use svg_limits::{GlyphSource, guarded_image, svg_glyph};
use uniform::UniformListHostState;
use variable_list::VariableList;

// the runtime's: a widget command names its target by it (`View::answer`)
pub(crate) use crate::runtime::walk_authored_paths;
pub use crate::runtime::{AuthoredPath, enter_scope};

/// The gpui id for a sanitized wire id. Sanitize refuses every id that
/// cannot lower, so a frame that reached the renderer holds none.
pub fn native_id(id: &wire::ElementIdWire) -> ElementId {
    gpui_of::element_id(&id.to_gpui().expect("sanitized element ids lower to gpui"))
}

#[cfg(any(test, feature = "test-support"))]
pub fn view_id(name: impl Into<String>) -> ElementId {
    let name: String = name.into();
    native_id(&wire::ElementIdWire::Name(name.into()))
}

/// The gpui id of an element the host draws beside a view's children, or
/// gives a node the view left id-less. Its base is a code location, which
/// `validate_host` refuses from a view, so no id a view can send equals it,
/// by construction; the name is what tells one host element from another,
/// and what the /tree door prints for it.
pub fn host_id(name: impl Into<SharedString>) -> ElementId {
    static BASE: std::sync::LazyLock<Arc<ElementId>> = std::sync::LazyLock::new(|| {
        Arc::new(ElementId::CodeLocation(*std::panic::Location::caller()))
    });
    ElementId::NamedChild(BASE.clone(), name.into())
}

/// Whether `id` is one [`host_id`] made: the shape no view id has.
pub fn is_host_id(id: &ElementId) -> bool {
    matches!(id, ElementId::NamedChild(base, _) if matches!(**base, ElementId::CodeLocation(_)))
}

/// The name of the host id a seat draws around its view's tree, before the
/// program (`Seat::ax_mark`): the AX door reads the program off it.
pub const VIEW_MARK: &str = "view/";

pub fn in_view(program: &str, segment: String) -> String {
    format!("{VIEW_MARK}{}/{segment}", crate::runtime::slug(program))
}

pub fn view_author(author: &str) -> Option<(&str, &str)> {
    author.strip_prefix(VIEW_MARK)?.split_once('/')
}

/// Whether a node of `role` is a control: what is pressed, toggled, picked
/// or slid. Its words are its label, and a label is not text to read: as a
/// browser's button and a native app's controls do, it stays out of the
/// window's text selection, so a press on it that drifts is its press and
/// a double-click on it selects no word. A link, a list's option, a row or
/// a cell holds content (an address, a name) and stays selectable.
fn is_control(role: gpui_kit::Role) -> bool {
    use gpui_kit::Role::*;
    matches!(
        role,
        Button
            | DefaultButton
            | CheckBox
            | RadioButton
            | Switch
            | Tab
            | MenuItem
            | MenuItemCheckBox
            | MenuItemRadio
            | MenuListOption
            | ComboBox
            | EditableComboBox
            | Slider
            | SpinButton
            | Splitter
            | ScrollBar
            | ColorWell
            | DisclosureTriangle
    )
}

/// Whether a node of `role` is there to be opened by a press: a link, a row of a list or of a tree. A
/// second tap on it is a second press and selects no word of it. A message (an article) hears clicks as
/// well, but its words are there to be read, and a finger has no other way to select one.
fn opens_by_a_press(role: gpui_kit::Role) -> bool {
    use gpui_kit::Role::*;
    matches!(role, Link | ListBoxOption | TreeItem)
}

/// Whether the words inside a node of `role` stay out of the window's text
/// selection: a control's label (`is_control`), and a list marker: the
/// bullet or number before an item, a code line's number, a diff line's
/// +/−. A marker is drawn beside the content and is not part of it, as a
/// browser leaves an ordered list's numbers out of a selection and its copy:
/// a drag down a file copies its code, not its line numbers.
fn keeps_words_unselected(role: gpui_kit::Role) -> bool {
    is_control(role) || role == gpui_kit::Role::ListMarker
}

/// What the tree of a view's new instance takes over from the one before: the handles of its containers, and each field.
#[derive(Default)]
pub struct NativePresentation {
    focus_targets: HashMap<AuthoredPath, (std::mem::Discriminant<wire::Node>, FocusHandle)>,
    fields: HashMap<AuthoredPath, Field>,
}

/// A tree to draw and the table its nodes name their styles in: what a
/// seat hands its [`ViewTree`] with each frame, and what a tooltip's
/// content is kept as. An id means a style only beside its table.
pub struct Tree {
    pub(crate) held: Arc<wire::Held>,
    pub(crate) styles: wire::Styles,
    /// What the frames nobody drew commanded of its nodes.
    pub(crate) given: Given,
    /// Whether it is drawn in a box of the host's own, the size of the seat: a root that names no
    /// size would take its content's, and a pane in it that fills it would have no height.
    pub(crate) is_boxed: bool,
}

impl Tree {
    pub fn of(root: wire::Node, styles: wire::Styles) -> Self {
        Self {
            held: Arc::new(wire::Held::new(root)),
            styles,
            given: Given::default(),
            is_boxed: false,
        }
    }

    pub fn fills_its_body(&self) -> bool {
        let Some(style) = (self.held.root().style()).and_then(|id| self.styles.get(id)) else {
            return false;
        };
        matches!(
            gpui_of::style(style).size.height,
            Some(gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Fraction(fraction)))
                if fraction >= 1.
        )
    }
}

fn scaled(
    style: Arc<gpui_kit::StyleRefinement>,
    scale: Option<f32>,
) -> Arc<gpui_kit::StyleRefinement> {
    use gpui_kit::{AbsoluteLength, DefiniteLength, Length};
    let times = |length: AbsoluteLength, by: f32| match length {
        AbsoluteLength::Pixels(pixels) => AbsoluteLength::Pixels(pixels * by),
        AbsoluteLength::Rems(rems) => AbsoluteLength::Rems(gpui_kit::rems(rems.0 * by)),
    };
    let Some(by) = scale else {
        return style;
    };
    let definite = |length| match length {
        DefiniteLength::Absolute(value) => DefiniteLength::Absolute(times(value, by)),
        other => other,
    };
    let length = |value| match value {
        Length::Definite(value) => Length::Definite(definite(value)),
        other => other,
    };
    let mut drawn = (*style).clone();
    for value in [
        &mut drawn.flex_basis,
        &mut drawn.inset.top,
        &mut drawn.inset.right,
        &mut drawn.inset.bottom,
        &mut drawn.inset.left,
        &mut drawn.margin.top,
        &mut drawn.margin.right,
        &mut drawn.margin.bottom,
        &mut drawn.margin.left,
        &mut drawn.size.width,
        &mut drawn.size.height,
        &mut drawn.min_size.width,
        &mut drawn.min_size.height,
        &mut drawn.max_size.width,
        &mut drawn.max_size.height,
    ] {
        *value = value.map(length);
    }
    for value in [
        &mut drawn.text.line_height,
        &mut drawn.gap.width,
        &mut drawn.gap.height,
        &mut drawn.padding.top,
        &mut drawn.padding.right,
        &mut drawn.padding.bottom,
        &mut drawn.padding.left,
    ] {
        *value = value.map(definite);
    }
    for value in [
        &mut drawn.text.font_size,
        &mut drawn.scrollbar_width,
        &mut drawn.border_widths.top,
        &mut drawn.border_widths.right,
        &mut drawn.border_widths.bottom,
        &mut drawn.border_widths.left,
        &mut drawn.corner_radii.top_left,
        &mut drawn.corner_radii.top_right,
        &mut drawn.corner_radii.bottom_right,
        &mut drawn.corner_radii.bottom_left,
    ] {
        *value = value.map(|value| times(value, by));
    }
    if let Some(shadows) = &mut drawn.box_shadow {
        for shadow in shadows {
            shadow.offset.x *= by;
            shadow.offset.y *= by;
            shadow.blur_radius *= by;
            shadow.spread_radius *= by;
        }
    }
    if let Some(underline) = &mut drawn.text.underline {
        underline.thickness *= by;
    }
    if let Some(strikethrough) = &mut drawn.text.strikethrough {
        strikethrough.thickness *= by;
    }
    if drawn == *style {
        style
    } else {
        Arc::new(drawn)
    }
}

/// The gpui entity that draws one view's wire tree and keeps the
/// native state that outlives a frame, keyed by [`AuthoredPath`]. `replace_moved`
/// takes each new tree and lets go, of what the frame moved, what stands no more.
pub struct ViewTree {
    // The frame being drawn.
    tree: Arc<wire::Held>,
    /// Whether `tree` is drawn in a box of the host's own (`Tree::is_boxed`).
    is_boxed: bool,
    index: index::Index,
    /// The copy being drawn, of what the view has taken back.
    copied: Option<copies::Copied>,
    /// What was typed in the fields of a page that left, in the tree that page is drawn from.
    typed: copies::Typed,
    /// The paths of the copies drawn since the frame before, and of the sheet going down: what is
    /// kept in each is let go of once it is over.
    copies: std::collections::HashSet<AuthoredPath>,
    /// The table the tree's nodes name their styles in.
    styles: DrawnStyles,
    /// The path of the node `node()` is drawing; pushed and popped on the way.
    authored_path: AuthoredPath,
    /// Counts the nodes of a render the view gave no id, each by its place
    /// under its nearest identified node (`node` restarts the count inside
    /// each one): the number of the host id one takes (`container-N`,
    /// `text-N`, `rich-N`, `primitive-N`). A container that makes no id
    /// (`container`) is counted too, so a number never depends on what an
    /// earlier node sets.
    render_index: u64,
    /// Where the row a virtualized list draws next sits in its set
    /// (1-based position, set size); `node` hands it to that row alone.
    next_row: Option<(usize, usize)>,
    /// The drawn node's place in its list's set, for `view_aria`: set on
    /// entering a list's row, cleared on entering any other node.
    row: Option<(usize, usize)>,
    order_base: u64,
    walked: u64,
    /// Whether the node being drawn sits inside a control or a list marker
    /// (`keeps_words_unselected`): its words are a label or a marker, not
    /// text to read, and stay out of the window's text selection.
    unselected: bool,
    text_scale: Option<f32>,
    // Native widgets, one per mounted node.
    fields: HashMap<AuthoredPath, Field>,
    hears_keys: bool,
    /// A rich text with links: its Tab stop and the link its arrows picked.
    links: HashMap<AuthoredPath, text::links::Links>,
    sensors: HashMap<AuthoredPath, SensorState>,
    /// The pieces of `tree` that open something (`placed.rs`); none in a copy.
    placed: placed::Placed,
    /// The web pieces' pages (`web.rs`).
    webs: web::Pages,
    /// The camera and microphone pieces' devices (`av.rs`).
    media: av::Media,
    /// The video pieces' players (`video.rs`).
    videos: video::Videos,
    /// The pictures its view steers, and what is asked of them and of its videos (`plays.rs`).
    plays: plays::Plays,
    sounds: sound::Sounds,
    frames: embedded::Frames,
    /// The pieces that publish or play a live track (`call.rs`).
    calls: call::Calls,
    /// What holds a resize handle, and where, while its drag lasts.
    drags: HashMap<AuthoredPath, sensors::Grasp>,
    holding: Option<sensors::Holding>,
    sizing: Option<(u64, sensors::SizedAs)>,
    light: Option<text::Lighting>,
    /// The page the frame shows on top of the view's stack, and the change
    /// from the page before it while that moves (`page_motion.rs`).
    page: Option<page_motion::Shown>,
    page_motion: Option<page_motion::PageMotion>,
    answers_press: Option<rt::time::Instant>,
    /// Under touch, each page a deeper one was pushed over, by its own
    /// depth, as it was last drawn: what the edge swipe uncovers under the
    /// page on top; and the swipe dragging that page off.
    kept: std::collections::BTreeMap<u32, Entity<ViewTree>>,
    finger: Option<page_motion::Finger>,
    title_row: title_row::TitleRow,
    back_queued: bool,
    /// A drawn sheet's detent and drag.
    sheets: HashMap<AuthoredPath, sheet::SheetState>,
    /// Under touch, a sheet the view dropped, going down as it was drawn;
    /// and while it is walked, how much of it is drawn (`sheet.rs`).
    leaving: Option<sheet::Leaving>,
    leaving_at: Option<sheet::Stance>,

    // Scrolling.
    /// Identified containers that scroll either way: the scroll widget commands' targets, and the
    /// handles their bars and a touch's sideways drag read.
    scrolls: HashMap<AuthoredPath, layout::Scroller>,
    follows: HashMap<AuthoredPath, layout::Follow>,
    stands_again: HashMap<AuthoredPath, stood::Again>,
    settled: std::collections::HashSet<AuthoredPath>,
    acted: bool,
    unfolds: unfolds::Unfolds,
    /// The row each list was last scrolled to or left alone at, as it came to claim.
    revealed: HashMap<AuthoredPath, layout::Revealed>,
    asked: layout::Asked,
    pressed_at: Option<accessibility::PressedAt>,
    uniform_lists: HashMap<AuthoredPath, UniformListHostState>,
    variable_lists: HashMap<AuthoredPath, VariableList>,
    inferred_epoch: u64,

    focus_targets: HashMap<AuthoredPath, (std::mem::Discriminant<wire::Node>, FocusHandle)>,
    view_focus_targets: HashMap<u64, FocusHandle>,
    /// The overlays showing a dialog.
    dialogs: HashMap<AuthoredPath, surfaces::ShownDialog>,
    /// The dialogs shown as the view got the keys (see `keys_grant`): the next draw gives them to
    /// the one on top, unless one has them.
    dialogs_without_keys: std::collections::HashSet<AuthoredPath>,
    /// A dialog that has just closed: where focus entered it, and its
    /// opener, which gets focus back if focus went with the dialog.
    opener: Option<(FocusHandle, WeakFocusHandle)>,
    heirs: Vec<heirs::Heir>,
    hearers: HashMap<AuthoredPath, keys::Hearer>,
    within: hush::Within,
    unseen: bool,
    /// The box of the node being drawn, which what it holds is drawn in.
    extent: extent::Extent,
    layer_from: usize,
    keys_shown: Option<AuthoredPath>,
    /// The keys a node heard go down and has not heard come up, each told
    /// it came up if the keyboard leaves the node first (`interactivity`).
    held_keys: Vec<interactivity::HeldKey>,
    long_pressed: Option<interactivity::Pressed>,
    tip_source: Option<pointer::TipSpec>,
    lifts: Option<pointer::LiftSpec>,

    supplies: supplies::Supplies,
    /// The colours read for the view's code (`code.rs`).
    code: code::Colourings,
    /// What the view built for the tree's tooltip routes, by route
    /// (`wire::TooltipResponse`): beside the tree, never written into it,
    /// kept while the tree holds the route (`tooltip_responses`).
    tooltips: HashMap<u32, TooltipContent>,

    // Plumbing.
    /// State carried over from the previous view instance's tree; emptied by the first render.
    presentation: NativePresentation,
    /// When the host last received a real press or key aimed at this tree
    /// (`activate`): the view's transient activation, which the seat takes
    /// to its view on the next turn.
    activation: std::cell::Cell<Option<rt::time::Instant>>,
    held: std::cell::Cell<crate::runtime::Holding>,
    gives: std::cell::Cell<crate::runtime::Gives>,
    /// Whether the view whose tree this is may move the keys
    /// (`Seat::keys_free`, mirrored here): a dialog that opens in it takes
    /// the keyboard only then.
    keys_grant: bool,
    send_trace: bool,
    trace_revision: u64,
    portal: Option<deferred::Portal>,
    layer: Option<deferred::Portal>,
    was_covered: std::cell::Cell<bool>,
    lent: Option<deferred::Lent>,
    stands: screen::Standing,
    screen: Option<screen::Screen>,
    overlay_base: Option<anchored::Base>,
    popup_shown: Option<anchored::Shown>,
    over_window: bool,
    /// Whether the view stays over every screen: beside what it draws, the pointer is of what lies beneath.
    over_all: bool,
    /// Whether the view stands in a frame as tall as what it holds, in the flow of another's content.
    flows: bool,
    tip: Option<tips::Tip>,
    places: boundary::Places,
    owners: Vec<std::rc::Weak<std::cell::RefCell<boundary::Owned>>>,
    root_owner: boundary::Holds,
    /// Kept by gpui for as long as it keeps the last drawing of the tree.
    drawing: Option<gpui_kit::WeakEntity<()>>,
    owner: boundary::Holds,
    level: std::rc::Rc<boundary::Level>,
    entering: bool,
    lowering: boundary::Lowering,
    unpinned_on_release: Option<gpui_kit::Subscription>,
    recoloured: moving::Recoloured,
    passing: bool,
    catches_up: bool,
    took_a_frame: bool,
    /// Which way a scroller went along with its field ([`typed`]) since the view's last frame.
    went_down: Option<bool>,
    motions: moving::Moving,
    #[cfg(test)]
    renders: u64,
    #[cfg(test)]
    claimed: Vec<AuthoredPath>,
}

impl EventEmitter<wire::Event> for ViewTree {}

/// Files dropped on a node that listens for them (`on_file_drop`): its
/// route, and the paths, which the seat opens and holds for the view
/// before it tells it (`Event::FileDrop`).
#[derive(Clone)]
pub struct Dropped {
    pub handler: u32,
    pub paths: Vec<std::path::PathBuf>,
}

impl EventEmitter<Dropped> for ViewTree {}

#[cfg(feature = "av")]
pub type Holds =
    Arc<dyn Fn(Box<dyn crate::contract::Picked>) -> wire::methods::Picked + Send + Sync>;

/// The content a tooltip route's response brought with the table it came
/// with, and for a rich text's tooltip the character it was built for.
struct TooltipContent {
    character_index: Option<u32>,
    content: Arc<wire::Node>,
    styles: DrawnStyles,
}

/// The tree has drawn: every render says so, and the seat that ticked
/// waits for it before its next turn (one tick per draw).
pub struct Drawn;

impl EventEmitter<Drawn> for ViewTree {}

/// The view takes a key or a press by the event emitted next, and what is typed after it waits for
/// the answer.
#[derive(Clone)]
pub struct InputTaken(pub gpui_kit::KeyboardHold);

impl EventEmitter<InputTaken> for ViewTree {}

/// What is drawn has something the view hears the place of for the first time, by the event emitted next,
/// and no field has the keys: a list that opens over its control gives its search the keys only then.
pub struct MeasuredFirst;

impl EventEmitter<MeasuredFirst> for ViewTree {}

impl ViewTree {
    pub fn new(tree: impl Into<Tree>) -> Self {
        let Tree {
            held,
            styles,
            given,
            is_boxed,
        } = tree.into();
        let index = index::Index::of(&held);
        let page = page_motion::shown(&held, &index);
        let placed = placed::Placed::of(&held, &given);
        let root_owner = boundary::Holds::default();
        let mut tree = Self {
            activation: Default::default(),
            held: Default::default(),
            gives: Default::default(),
            keys_grant: false,
            tree: held.clone(),
            is_boxed,
            index,
            copied: None,
            typed: Default::default(),
            copies: Default::default(),
            styles: DrawnStyles::new(styles),
            focus_targets: HashMap::new(),
            view_focus_targets: HashMap::new(),
            fields: HashMap::new(),
            recoloured: Default::default(),
            passing: false,
            catches_up: false,
            took_a_frame: false,
            went_down: None,
            hears_keys: false,
            links: HashMap::new(),
            authored_path: Vec::new(),
            scrolls: HashMap::new(),
            follows: HashMap::new(),
            stands_again: HashMap::new(),
            settled: Default::default(),
            acted: false,
            unfolds: Default::default(),

            revealed: Default::default(),
            asked: Default::default(),

            pressed_at: None,
            uniform_lists: HashMap::new(),
            variable_lists: HashMap::new(),
            inferred_epoch: 0,
            drags: HashMap::new(),
            holding: None,
            sizing: None,
            light: None,
            sheets: HashMap::new(),
            page,
            page_motion: None,
            answers_press: None,
            kept: Default::default(),
            finger: None,
            title_row: Default::default(),
            back_queued: false,
            leaving: None,
            leaving_at: None,
            dialogs: HashMap::new(),
            dialogs_without_keys: Default::default(),
            opener: None,
            heirs: Vec::new(),
            hearers: HashMap::new(),
            within: Default::default(),
            unseen: false,
            extent: Default::default(),
            layer_from: 0,
            keys_shown: None,
            held_keys: Vec::new(),
            long_pressed: None,
            tip_source: None,
            lifts: None,
            sensors: HashMap::new(),
            placed,
            webs: Default::default(),
            media: Default::default(),
            videos: Default::default(),
            plays: Default::default(),
            sounds: Default::default(),
            frames: Default::default(),
            calls: Default::default(),
            supplies: Default::default(),
            code: Default::default(),
            tooltips: HashMap::new(),
            presentation: NativePresentation::default(),
            render_index: 0,
            next_row: None,
            row: None,
            order_base: 0,
            walked: 0,
            unselected: false,
            text_scale: None,
            send_trace: crate::send_trace::enabled(),
            trace_revision: 0,
            portal: None,
            layer: Some(Default::default()),
            was_covered: Default::default(),
            lent: None,
            stands: Default::default(),
            screen: None,
            overlay_base: None,
            popup_shown: None,
            over_window: false,
            over_all: false,
            flows: false,
            tip: None,
            places: Default::default(),
            owners: Vec::new(),
            owner: root_owner.clone(),
            root_owner,
            drawing: None,
            level: Default::default(),
            entering: false,
            lowering: Default::default(),
            unpinned_on_release: None,
            motions: Default::default(),
            #[cfg(test)]
            renders: 0,
            #[cfg(test)]
            claimed: Vec::new(),
        };
        tree.lists_begin(&given);
        tree.motions.begins_with(&held);
        held.each(&mut |place, node| {
            tree.webs.hold(node, &place.path, &given);
            tree.plays.hears(node, &place.path, &given);
        });
        tree
    }

    /// Draws this tree's layer (its deferred draws and tooltip) over the whole window, fitted to
    /// it, rather than inside its pane: the chrome slot, whose popups lie over the panes beside it.
    pub fn set_over_window(&mut self, over_window: bool, cx: &mut Context<Self>) {
        if self.over_window != over_window {
            self.over_window = over_window;
            cx.notify();
        }
    }

    pub fn set_over_all(&mut self, over_all: bool, cx: &mut Context<Self>) {
        if self.over_all != over_all {
            self.over_all = over_all;
            cx.notify();
        }
    }

    pub(crate) fn set_flows(&mut self, flows: bool) {
        self.flows = flows;
    }

    pub(crate) fn set_trace_frame(&mut self, revision: u64) {
        self.trace_revision = revision;
    }

    fn in_its_view(&self, segment: String) -> String {
        match self.supplies.perf_key {
            Some(crate::perf::Key::View { program, .. }) => in_view(program, segment),
            _ => segment,
        }
    }

    fn author_of(&self, id: &ElementId) -> Option<String> {
        crate::a11y::segment(id).map(|segment| self.in_its_view(segment))
    }

    fn named<E: gpui_kit::StatefulInteractiveElement>(&self, mut element: E) -> E {
        match crate::a11y::own_id(&mut element) {
            Some(segment) => gpui_kit::StatefulInteractiveElement::accessibility_id(
                element,
                self.in_its_view(segment),
            ),
            None => element,
        }
    }

    /// The first one-line field this tree mounted, for a test to focus and blur.
    #[cfg(any(test, feature = "test-support"))]
    pub fn first_input_for_test(&self) -> Option<Entity<InputState>> {
        self.fields.values().find_map(|field| match &field.engine {
            inputs::Engine::Line(state) => Some(state.clone()),
            inputs::Engine::Area(_) => None,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn line_for_test(&self, name: &str) -> Option<Entity<InputState>> {
        let id = wire::ElementIdWire::Name(name.to_owned().into());
        let field = self
            .fields
            .iter()
            .find(|(path, _)| path.last() == Some(&id));
        match &field?.1.engine {
            inputs::Engine::Line(state) => Some(state.clone()),
            inputs::Engine::Area(_) => None,
        }
    }

    /// The native handle behind a view focus handle, for a test to ask who has the keys.
    #[cfg(any(test, feature = "test-support"))]
    pub fn view_focus_for_test(&self, handle: u64) -> Option<FocusHandle> {
        self.view_focus_targets.get(&handle).cloned()
    }

    /// The style `id` names in the table of the tree being drawn, shared:
    /// the walk borrows the tree for everything else.
    fn style(&self, id: wire::StyleId) -> Arc<gpui_kit::StyleRefinement> {
        moving::recolour(self.own_style(id), &self.recoloured)
    }

    fn own_style(&self, id: wire::StyleId) -> Arc<gpui_kit::StyleRefinement> {
        let style = self.styles.share(id);
        let style = match self.sizing {
            Some((walk, size)) if walk == self.walked => sensors::sized(style, size),
            _ => style,
        };
        scaled(style, self.text_scale)
    }

    fn node(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // One arm, one method (Space and Unknown, a bare div, are the
        // exceptions): this
        // dispatcher is on the recursion chain for every nesting level the
        // wire allows (`wire::MAX_DEPTH`), and an unoptimised build gives a
        // function the stack of ALL its arms at once — inlined bodies here
        // once cost 570 KiB a level and overflowed the main thread at a depth
        // of fourteen.
        self.walked += 1;
        self.row = self.next_row.take();
        let index = self.row.map(|(position, _)| position - 1);
        let place = self.render_index;
        let entered_scope = enter_scope(node, index, &mut self.authored_path);
        // The host numbers id-less nodes within the nearest id'd node, from
        // zero: gpui files them under that node's id, so a number only has
        // to be unique there, and so it does not move when something is
        // added before this node elsewhere, or when a list measures its
        // rows in another order. Element state keyed under the number (a
        // paragraph's place in the selection) survives both.
        let outer_index = entered_scope.then(|| std::mem::take(&mut self.render_index));
        let outer_unselected = self.unselected;
        let may_own = entered_scope || moving::goes_on(node);
        let embedded = (may_own
            .then(|| self.embed(node, entered_scope, outer_unselected, window, cx)))
        .flatten();
        if let Some(element) = embedded {
            if entered_scope {
                self.authored_path.pop();
            }
            self.render_index = outer_index.unwrap_or(place + boundary::numbers(node));
            return element;
        }
        let outer_unseen = self.unseen;
        self.unseen |= self.styles.hides(node);
        let extent = self.extent_of(node, window.rem_size());
        let outer_extent = std::mem::replace(&mut self.extent, extent);
        let outer_pressed_at = self.pressed_at.take();
        let outer_tip_source = self.tip_source.take();
        let outer_lifts = self.lifts.take();
        self.unselected |= node
            .interactivity()
            .and_then(|interactivity| interactivity.role)
            .is_some_and(keeps_words_unselected);
        use wire::Node;
        let element = match node {
            Node::Text(view_wire::TextNode { .. }) => self.text(node),
            Node::Space => div().into_any_element(),
            // a node a later view-wire wrote, which this build cannot read:
            // drawn as nothing (view-wire's `Node::Unknown` contract); the
            // view logs each once when its frame lands (`runtime::view::unknowns`)
            Node::Unknown { .. } => div().into_any_element(),
            Node::UniformList { .. } => self.uniform_list(node, window, cx),
            Node::List { .. } => self.variable_list(node, window, cx),
            Node::Container(view_wire::ContainerNode { .. }) => self.container(node, window, cx),
            Node::Field { .. } => self.field(node, window, cx),
            Node::Deferred { .. } => self.deferred(node, window, cx),
            Node::ResizeHandle { .. } => self.resize_handle(node, window, cx),
            Node::Sensor { .. } => self.sensor(node, window, cx),
            Node::RichText { .. } => self.rich_text(node, window, cx),
            Node::Image { .. } => self.picture(node, window, cx),
            Node::Svg { .. } => self.vector(node, window, cx),
            Node::Canvas { .. } => self.drawing(node, cx),
            Node::Overlay { .. } => self.overlay(node, window, cx),
            Node::Sheet { .. } => self.sheet(node, window, cx),
            Node::Anchored { .. } => self.anchored(node, window, cx),
            Node::Web { .. } => self.web(node, window, cx),
            Node::Camera { .. } => self.camera(node, cx),
            Node::Screen { .. } => self.screen(node, cx),
            Node::Microphone { .. } => self.microphone(node, window, cx),
            Node::Remote { .. } => self.remote(node, cx),
            Node::Artifact { .. } => self.artifact(node, window, cx),
            Node::Video { .. } => self.video(node, cx),
            Node::Sound { .. } | Node::Voices { .. } => gpui_kit::Empty.into_any_element(),
            Node::Embed { .. } => self.embedded(node, cx),
            Node::SpotlightRow { .. } => self.spotlight_row(node, window, cx),
        };
        let element = self.inks_box(node, element);
        let element = match std::mem::replace(&mut self.pressed_at, outer_pressed_at) {
            Some(at) => accessibility::Measured { element, at }.into_any_element(),
            None => element,
        };
        let element = match std::mem::replace(&mut self.tip_source, outer_tip_source) {
            Some(spec) => self.tipped(spec, entered_scope, place, element, cx),
            None => element,
        };
        let lifts = std::mem::replace(&mut self.lifts, outer_lifts);
        let element = match lifts.or_else(|| self.lifts_of(node)) {
            Some(spec) => self.lifting(spec, entered_scope, place, element, cx),
            None => element,
        };
        let element = self.marked(node, entered_scope, place, element, cx);
        let element = self.met_by_the_keys(node, element, window, cx);
        let element = self.unfolding(node, entered_scope, element, cx);
        let capture = self.send_trace && entered_scope;
        let element = match self.supplies.perf_key.filter(|_| capture) {
            Some(key) => send_trace::recorded(
                element,
                key,
                self.trace_revision,
                &self.authored_path,
                node,
                self.styles.wire(),
            ),
            None => element,
        };
        #[cfg(feature = "door")]
        let element = match entered_scope && cx.has_global::<crate::ax::shown::Views>() {
            true => crate::ax::shown::recorded(element, cx.entity_id(), &self.authored_path),
            false => element,
        };
        if entered_scope {
            self.authored_path.pop();
        }
        if let Some(outer) = outer_index {
            self.render_index = outer;
        }
        self.unselected = outer_unselected;
        self.unseen = outer_unseen;
        self.extent = outer_extent;
        // a row with no id of its own is drawn under the index it is filed
        // under, so gpui files its ids (and their accessibility nodes and
        // element state) under the row too
        match index {
            Some(index) if node.identity().is_none() => Scope {
                id: ElementId::Integer(index as u64),
                element,
            }
            .into_any_element(),
            _ => element,
        }
    }
}

/// An element drawn under `id` without the box an id-carrying element lays
/// out: a list row with no id of its own under its index (what `.id(index)`
/// would do).
struct Scope {
    id: ElementId,
    element: AnyElement,
}

impl Element for Scope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(window, cx);
    }
}

impl Render for ViewTree {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::prelude::FluentBuilder as _;
        #[cfg(test)]
        {
            self.renders += 1;
            self.claimed.clear();
        }
        if let Some(crate::perf::Key::View { program, .. }) = self.supplies.perf_key {
            crate::spent::rendered(program);
        }
        let _timed = self.supplies.perf_key.and_then(|key| {
            crate::perf::count(key, "renders", 1);
            crate::perf::time(key, "render")
        });
        self.authored_path.clear();
        self.render_index = 0;
        let text_scale = crate::session::text_scale(self.supplies.text_size, cx);
        if std::mem::replace(&mut self.text_scale, text_scale) != text_scale {
            self.touch_every_owner(cx);
        }
        if let Some(layer) = &self.layer {
            layer.clear();
            layer.lies_over_window(self.over_window);
        }
        self.lent = (self.layer.as_ref()).and_then(|_| deferred::lent(window));
        self.portal = self.over_the_tree();
        let own_screen = match self.lent {
            Some(_) => None,
            None => self.own_screen(),
        };
        let lent_screen = self.lent.as_ref().and_then(|lent| lent.screen.clone());
        self.screen = own_screen.clone().or(lent_screen);
        self.order_base = (cx.entity_id().as_u64() & u64::from(u32::MAX)) << 32;
        self.forgets_what_went_with_its_drawing();
        let drawing = window.use_keyed_state("drawing", cx, |_, _| ());
        self.drawing = Some(drawing.downgrade());
        self.passes(None, window, cx);
        self.starts_over(cx);
        let tip = self.tip_element(cx);
        let tree = self.tree.clone();
        let node = match self.is_boxed {
            true => {
                (self.walked, self.render_index) = (1, 1);
                let view = self.node(tree.root(), window, cx);
                div().size_full().child(view).into_any_element()
            }
            false => self.node(tree.root(), window, cx),
        };
        let ghosts = self.ghosts(None, cx);
        let left_sheet = self.leaving_sheet(window, cx);
        let carried_over =
            !self.presentation.focus_targets.is_empty() || !self.presentation.fields.is_empty();
        if carried_over {
            let tree = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = tree.update(cx, |tree, _| tree.presentation = Default::default());
            });
        }
        // Host-owned clip box around the view root (view style never
        // reaches it): the pane's mask, which the view's layer (its
        // tooltips and deferred draws) is fitted and clipped to, unless that
        // layer is drawn over the window (`set_over_window`).
        let left_sheet = left_sheet.map(|sheet| deferred::Layer(sheet, None).into_any_element());
        let (lent_tip, layer) = match &self.lent {
            Some(lent) => {
                let tip = tip.map(|tip| pointer::lifted(cx.entity_id(), tip));
                self.owned().placed_in_an_outer_layer |= tip.is_some();
                (
                    tip.map(|tip| deferred::over_layer(tip, deferred::TIP, &lent.portal)),
                    None,
                )
            }
            None => (
                None,
                (self.layer.clone()).map(|layer| deferred::Portaled(layer, tip)),
            ),
        };
        let (in_pane, over_window) = match self.over_window {
            false => (layer, None),
            true => (None, layer.map(deferred::over_window)),
        };
        let mask = match (&self.lent, self.over_window) {
            (None, false) => Some(self.motions.mask_mark(self.goes_past())),
            _ => None,
        };
        let (mask, screens_mask) = match own_screen {
            Some(_) => (None, mask),
            None => (mask, None),
        };
        let text_scale = self.text_scale;
        let whole = || {
            #[expect(
                clippy::disallowed_methods,
                reason = "the text size chosen, which every word of the view is a multiple of"
            )]
            let scaled = |node: Div, by| node.text_size(gpui_kit::rems(by));
            div()
                .when_some(text_scale, scaled)
                .relative()
                .size_full()
                .min_w_0()
                .min_h_0()
        };
        let body = deferred::Layer(node, self.supplies.perf_key).into_any_element();
        let body = match self.over_all {
            true => body,
            false => pointer::pane(cx.entity_id(), body),
        };
        let pane = whole()
            .on_scroll(cx.listener(|tree, _, _, _| tree.acts(false)))
            .capture_any_mouse_down(cx.listener(|tree, _, _, _| tree.acts(false)))
            .capture_any_mouse_up(cx.listener(|tree, up, _, cx| {
                tree.acted = true;
                tree.released(up, cx);
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|tree, up, _, cx| tree.released(up, cx)),
            )
            .capture_key_down(cx.listener(|tree, _, _, _| tree.acts(true)))
            .child(self.motions.pane_mark())
            .children(mask)
            .child(body)
            // what nothing holds that stands, over the body or in the view's layer
            .children(ghosts)
            .children(left_sheet)
            .children(lent_tip)
            .children(in_pane)
            .children(over_window);
        let pane = screen::cut_below(pane, self.own_home_bar());
        match own_screen {
            Some(screen) => whole()
                .children(screens_mask)
                .child(pane)
                .child(screen.element())
                .into_any_element(),
            None => pane.into_any_element(),
        }
    }
}

pub fn raster_bytes(cx: &App) -> u64 {
    cx.try_global::<Rasters>()
        .map_or(0, |rasters| rasters.bytes() as u64)
}

pub fn svg_raster_bytes(window: gpui_kit::WindowId, cx: &App) -> u64 {
    svg_limits::svg_admitted_bytes(window, cx)
}
