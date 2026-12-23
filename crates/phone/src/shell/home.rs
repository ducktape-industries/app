//! The tab roots: Home (the network's programs, IA B, wasm-mobile SPEC
//! §7.2: a tinted grid, four across, the ones with news first), Open (the
//! programs open, where they were left), Notifications (the notices the
//! programs posted, as the host's centre logs them), and the tab bar under
//! them (the Account tab is `account`'s). Drawn in the Expo kit's measures
//! ([`look`]); the words are the shell boards' (`design/canvas/shell`),
//! English as the Expo app's.

use super::Root;
use super::debug::Readout;
use super::drawn::Heading;
use super::look::{self, Palette};
use super::stack::{Opened, Tab};
use ducktape_host::a11y::Control as _;
use ducktape_host::runtime::notify::{EntriesRev, Entry, wall};
use ducktape_host::runtime::{Door, Prep, RailRow, Ships};
use ducktape_host::session::{Link, Notifications, Seats};
use gpui_kit::component::RoleOverride;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ListAlignment, ListOffset, ListSizingBehavior, ListState, MotionRound, PaintMotion, PaintPose,
    ParentElement as _, Pixels, PlayedExt as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, div, list, px, relative, svg,
};
use rt::time::Instant;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

/// The label over Home's grid of every program: the store's shape, never
/// the store's word (SPEC §7.2, App Store 4.7), on screen whenever Home is.
pub const ON_THIS_NETWORK: &str = "Programs on this network";

/// What a tab root draws from its slices: its heading, the rail's rows and their unread counts.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) network_title: gpui_kit::FocusHandle,
    pub(super) heading: Heading,
    pub(super) rows: Vec<RailRow>,
    pub(super) badges: BTreeMap<&'static str, i64>,
}

#[derive(Default)]
pub(super) enum Drawn {
    #[default]
    Unseen,
    Loading,
    Ready,
}

impl Drawn {
    fn frame(&mut self, ready: bool) -> Option<bool> {
        let (next, first) = match (&*self, ready) {
            (Self::Unseen, false) => (Self::Loading, true),
            (Self::Unseen, true) => (Self::Ready, true),
            (Self::Loading, true) => (Self::Ready, false),
            _ => return None,
        };
        *self = next;
        Some(first)
    }
}

/// A program's name before its view's manifest names it: its id with a
/// capital ("chat" -> "Chat"), as the desktop's bar shows it.
pub fn name_of(row: &RailRow) -> String {
    match row.note {
        None => row.label.clone(),
        Some(_) => {
            let spaced = row.label.replace('-', " ");
            let mut chars = spaced.chars();
            chars.next().map_or(spaced.clone(), |first| {
                first.to_uppercase().collect::<String>() + chars.as_str()
            })
        }
    }
}

/// Every program the network lists with a view, or still on its way, in
/// the roster's order (the desktop rail's), none privileged: what opens
/// (Home's grid leaves out the ones still on their way).
pub fn listed(rows: &[RailRow]) -> Vec<RailRow> {
    rows.iter()
        .filter(|row| row.ships == Ships::View && row.door == Door::Rail)
        .cloned()
        .collect()
}

/// `program`'s row, while the network lists it.
pub fn row_of(rows: &[RailRow], program: &str) -> Option<RailRow> {
    rows.iter()
        .find(|row| row.ships == Ships::View && row.program == program)
        .cloned()
}

/// A name's initial, as the Expo `Avatar` draws it.
pub fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|first| first.to_uppercase().collect())
        .unwrap_or_default()
}

/// An avatar (Expo `Avatar`): `name`'s initial on `surface_raised`, round,
/// at 32 (13 text) or 40 (16 text).
pub fn avatar(name: &str, side: f32, palette: Palette) -> Div {
    let text = if side >= 40. { 16. } else { 13. };
    div()
        .size(px(side))
        .flex_none()
        .rounded_full()
        .bg(palette.surface_raised())
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .font_family(ducktape_host::fonts::FAMILY_UI)
                .text_size(px(text))
                .line_height(px(text * 1.25))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.muted())
                .child(initial(name)),
        )
}

fn root_header(title: String, caption: String, palette: Palette) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .px(px(look::gap::SM))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            look::text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                .truncate()
                .child(title),
        )
        .child(
            look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                .truncate()
                .child(caption),
        );
    div()
        .h(px(look::HEADER))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(look::gap::XXS))
        .px(px(look::gap::SM))
        .child(words)
}

pub(super) fn caption(session: &Heading, on: String) -> String {
    if session.connected {
        match &session.link {
            Link::Connected => on,
            Link::Reconnecting => format!("{} · reconnecting", session.network),
            Link::Disconnected(_) => format!("{} · disconnected", session.network),
        }
    } else if session.connecting {
        format!("Connecting to {}…", session.reaching)
    } else if !session.error.is_empty() {
        session.error.clone()
    } else {
        "Not connected".to_owned()
    }
}

fn section_head(label: &'static str, palette: Palette) -> Div {
    div()
        .min_h(px(40.))
        .flex()
        .items_center()
        .pt(px(look::gap::LG))
        .pb(px(look::gap::XXS))
        .px(px(look::GUTTER))
        .child(look::text(look::CAPTION, FontWeight::MEDIUM, palette.muted()).child(label))
}

/// A program's glyph: the icon its view's manifest declares, or its name's
/// initial when it declares none, in the ink of the tint the manifest names
/// on that tint's ground (SPEC §7.7; no tint: the neutral filled tile).
pub fn glyph(row: &RailRow, side: f32, icon: f32, palette: Palette) -> Div {
    let (ground, ink) = palette.tint(row.tint);
    let tile = div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(ground);
    if row.icon.is_empty() {
        let initial = initial(&name_of(row));
        tile.child(look::text(look::BODY, FontWeight::MEDIUM, ink).child(initial))
    } else {
        tile.child(
            svg()
                .path(SharedString::from(row.icon.clone()))
                .size(px(icon))
                .text_color(ink),
        )
    }
}

fn answers(row: &RailRow, query: &str) -> bool {
    query.is_empty() || name_of(row).to_lowercase().contains(query) || row.program.contains(query)
}

pub(super) const FILTER: &str = "Filter by name";

fn search(field: &Entity<InputState>, focused: bool, palette: Palette, cx: &gpui_kit::App) -> Div {
    let (edge, thick) = if focused {
        (palette.foreground(), 2.)
    } else {
        (palette.border_strong(), 1.)
    };
    div().px(px(look::GUTTER)).child(
        div()
            .h(px(look::CONTROL))
            .flex()
            .items_center()
            .gap(px(look::gap::SM))
            .px(px(look::gap::LG - (thick - 1.)))
            .border(px(thick))
            .border_color(edge)
            .bg(palette.background())
            .child(
                svg()
                    .path("icons/search.svg")
                    .size(px(look::ICON_ROW))
                    .flex_none()
                    .text_color(palette.muted()),
            )
            .child(div().flex_1().min_w_0().child(search_field(field, cx))),
    )
}

fn search_field(field: &Entity<InputState>, cx: &gpui_kit::App) -> Stateful<Div> {
    let input = Input::new(field)
        .appearance(false)
        .text_size(px(look::BODY.size()))
        .py_0()
        .px_0()
        .role(RoleOverride::Presentational);
    let set = field.clone();
    let set_value = move |value: String, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
        set.update(cx, |state, cx| state.replace_all(value, window, cx));
    };
    let focus = gpui_kit::Focusable::focus_handle(field.read(cx), cx);
    ducktape_host::a11y::text_field("home/search", &focus, set_value, input)
        .control(Role::TextInput, FILTER)
        .aria_placeholder(FILTER)
        .aria_value(field.read(cx).value().to_string())
}

/// The programs Home's caption counts while they are on their way: the
/// ones not settled when the run begins, until every one of them is. The
/// host reads every one's bytes before it prepares any: while some are still
/// being read the caption counts those read (`Loading 7/18`: on a first join
/// every program the roster lists, those that ship no view too, since
/// whether one does is known only once its bytes are here), then the ones
/// with a view as they are prepared (`Preparing 3/11 · Forge`). Later, the
/// ones the network moved to new code. The count never grows: a program
/// that starts while a run is on waits for the next run.
#[derive(Default)]
pub struct Run(Vec<&'static str>);

impl Run {
    /// The run once the rail reads `rows`: over when none it counts is
    /// being prepared, and then the next one begins with those that are.
    pub fn follow(&mut self, rows: &[RailRow]) {
        if !self.0.iter().any(|program| preparing(rows, program)) {
            self.0 = rows
                .iter()
                .filter(|row| row.prep != Prep::Settled)
                .map(|row| row.program)
                .collect();
        }
    }

    /// The caption while a run is on: `Loading 7/18` while some of its
    /// programs' bytes are being read (the place of the next one to come
    /// among them), then `Preparing 3/11 · Forge` (the place of the one in
    /// hand among those with a view, the settled ones before it, and that
    /// one's name while a loader is at it).
    pub fn caption(&self, rows: &[RailRow]) -> Option<String> {
        let run: Vec<&RailRow> = (rows.iter())
            .filter(|row| self.0.contains(&row.program))
            .collect();
        if run
            .iter()
            .any(|row| row.coming() || row.prep == Prep::Reading)
        {
            let read = run.iter().filter(|row| row.prep != Prep::Reading).count();
            let total = run.len();
            return Some(format!("Loading {}/{total}", (read + 1).min(total)));
        }
        let views: Vec<&RailRow> = (run.into_iter())
            .filter(|row| row.ships == Ships::View)
            .collect();
        let left = views.iter().filter(|row| row.prep != Prep::Settled).count();
        if left == 0 {
            return None;
        }
        let (total, place) = (views.len(), views.len() - left + 1);
        Some(match views.iter().find(|row| row.prep == Prep::Working) {
            Some(row) => format!("Preparing {place}/{total} · {}", name_of(row)),
            None => format!("Preparing {place}/{total}"),
        })
    }
}

fn preparing(rows: &[RailRow], program: &str) -> bool {
    rows.iter()
        .any(|row| row.program == program && row.prep != Prep::Settled)
}

fn ring(id: String, palette: Palette) -> AnyElement {
    let side = 60. + 2. * RING;
    let run = format!("{id}/run");
    let edge = move |edge: u8| {
        let run = run.clone();
        let [left, top, width, height] = match edge {
            0 => [0., 0., side, RING],
            1 => [side - RING, 0., RING, side],
            2 => [0., side - RING, side, RING],
            _ => [0., 0., RING, side],
        };
        let part = div()
            .debug_selector(move || run)
            .size_full()
            .bg(palette.foreground())
            .played(move |at, window| {
                let scale = window.scale_factor();
                let within = at.scale(scale);
                PaintMotion {
                    round: MotionRound::Smooth(RING_LAP),
                    delay: Duration::ZERO,
                    essential: false,
                    within,
                    pose: Rc::new(move |lap| {
                        let by = along(edge, lap, side) * scale;
                        let by = match edge {
                            0 => [by, 0.],
                            1 => [0., by],
                            2 => [-by, 0.],
                            _ => [0., -by],
                        };
                        PaintPose::about(within.center(), by, 1., 0.)
                    }),
                }
            });
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .child(part)
    };
    div()
        .debug_selector(move || id)
        .absolute()
        .top(px(-RING))
        .left(px(-RING))
        .size(px(side))
        .child(
            div()
                .absolute()
                .inset_0()
                .border(px(RING))
                .border_color(palette.border()),
        )
        .children((0..4).map(edge))
        .into_any_element()
}

const RING: f32 = 2.;
const RING_LAP: Duration = Duration::from_millis(1500);

// how far along `edge`, clockwise from the top's, the part one side long has its tail
fn along(edge: u8, lap: f32, side: f32) -> f32 {
    let round = 4. * side;
    let tail = ((lap * 4. - f32::from(edge)) * side).rem_euclid(round);
    match tail > round - side {
        true => tail - round,
        false => tail,
    }
}

fn sections<'a>(
    rows: &'a [RailRow],
    badges: &BTreeMap<&'static str, i64>,
) -> (Vec<&'a RailRow>, Vec<&'a RailRow>) {
    let new = rows
        .iter()
        .filter(|row| badges.get(row.program).is_some_and(|count| *count > 0))
        .collect();
    (new, rows.iter().collect())
}

pub(super) fn tile(
    row: &RailRow,
    section: &'static str,
    news: bool,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let program = row.program;
    let at = ducktape_host::runtime::slug(program);
    let (tile_id, note_id) = (format!("{section}/{at}"), format!("{section}/{at}/note"));
    let name = name_of(row);
    let prepared = row.prep == Prep::Settled;
    let mut face = glyph(row, 60., 30., palette);
    if !prepared {
        face = div().child(face.opacity(look::PREPARING));
    }
    if row.prep == Prep::Working {
        let id = format!("{section}/{at}/ring");
        face = face.child(ring(id, palette));
    }
    let mut face = face.relative();
    if news {
        face = face.child(
            dot(palette)
                .size(px(14.))
                .border_2()
                .border_color(palette.background())
                .absolute()
                .top(px(-5.))
                .right(px(-5.)),
        );
    }
    let mut tile = div()
        .id(SharedString::from(tile_id.clone()))
        .debug_selector(move || tile_id.clone())
        .control(Role::Button, name.clone())
        .w(relative(1. / 4.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(look::gap::SM))
        .pt(px(look::gap::SM))
        .pb(px(look::gap::MD))
        .px(px(look::gap::XXS))
        .active(|style| style.opacity(look::PRESSED))
        .child(face)
        .child(
            look::text(look::SECONDARY, FontWeight::NORMAL, palette.foreground())
                .max_w_full()
                .truncate()
                .child(name),
        )
        .on_click(cx.listener(move |root, _, window, cx| {
            window.blur(cx);
            root.open(program, cx);
        }));
    if let Some(stage) = row.note.filter(|_| prepared) {
        tile = tile.child(
            look::text(look::TINY, FontWeight::NORMAL, palette.muted())
                .debug_selector(move || note_id.clone())
                .mt(px(-look::gap::XS))
                .child(stage),
        );
    }
    tile
}

/// Home: the network's name over who reads and how many programs it
/// lists, a magnifier that opens the filter; then, while some program has
/// news, those programs' tiles under "New"; then every program the filter
/// answers in the roster's order, four across, under "Programs on this
/// network". New repeats a tile, it never moves one, so the grid's places
/// stay put. A tile comes once its program's code is read, and the host
/// shows every program a roster read read at once, so they come together;
/// while none is there and programs are still on their way, a `Loading` line
/// stands where the tiles go. While a `run` is on, the caption counts it.
pub fn home(
    shown: Shown,
    run: &Run,
    field: &Entity<InputState>,
    filtering: bool,
    palette: Palette,
    window: &gpui_kit::Window,
    cx: &mut Context<Root>,
) -> Div {
    let searching = gpui_kit::Focusable::focus_handle(field.read(cx), cx).is_focused(window);
    let query = field.read(cx).value().trim().to_lowercase();
    let counting = run.caption(&shown.rows);
    let all = listed(&shown.rows);
    let (loading, connected) = (waits(&shown.rows), shown.heading.connected);
    let count = all.len();
    let rows: Vec<RailRow> = all.into_iter().filter(|row| answers(row, &query)).collect();
    let badges: BTreeMap<&'static str, i64> = shown.badges.clone();
    let grid =
        |rows: &[&RailRow], section: &'static str, grouping: bool, cx: &mut Context<Root>| {
            let mut tiles: Vec<Stateful<Div>> = Vec::new();
            let mut groups: Vec<&str> = Vec::new();
            for &row in rows {
                match row.group.as_deref().filter(|_| grouping) {
                    Some(group) if groups.contains(&group) => {}
                    Some(group) => {
                        groups.push(group);
                        let members: Vec<&RailRow> = rows
                            .iter()
                            .copied()
                            .filter(|it| it.group.as_deref() == Some(group))
                            .collect();
                        let group = ducktape_host::runtime::intern(group);
                        tiles.push(super::group::tile(group, &members, palette, cx));
                    }
                    None => {
                        let news = badges.get(row.program).is_some_and(|count| *count > 0);
                        tiles.push(tile(row, section, news, palette, cx));
                    }
                }
            }
            div()
                .flex()
                .flex_wrap()
                .px(px(look::gap::SM))
                .py(px(look::gap::LG))
                .children(tiles)
        };
    let (new, every) = sections(&rows, &badges);
    let mut body = div().id("home").flex_1().min_h_0().overflow_y_scroll();
    if filtering {
        body = body.child(search(field, searching, palette, cx));
    }
    if !new.is_empty() {
        body = body
            .child(section_head("New", palette))
            .child(grid(&new, "new", false, cx));
    }
    body = body.child(section_head(ON_THIS_NETWORK, palette));
    let body = if !rows.is_empty() || !loading {
        body.child(grid(&every, "home", query.is_empty(), cx))
    } else {
        body.child(
            look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .px(px(look::GUTTER))
                .py(px(look::gap::LG))
                .child("Loading"),
        )
    };
    let on = {
        let programs = match count {
            1 => "1 program".to_owned(),
            count => format!("{count} programs"),
        };
        let on = match shown.heading.me.clone() {
            Some((_, name)) if !name.is_empty() => format!("{name} · {programs}"),
            _ => programs,
        };
        counting.unwrap_or(on)
    };
    let (icon, label) = match filtering {
        true => ("icons/x.svg", "Close the filter"),
        false => ("icons/search.svg", "Filter by name"),
    };
    let filter = div()
        .id("home/filter")
        .control(Role::Button, label)
        .size(px(look::HIT))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .active(|style| style.opacity(look::PRESSED))
        .child(
            svg()
                .path(icon)
                .size(px(look::ICON_HIT))
                .text_color(palette.foreground()),
        )
        .on_click(cx.listener(move |root, _, window, cx| root.filter(!filtering, window, cx)));
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(super::networks::header(&shown, on, palette, cx).child(filter))
        .child(body)
        .child({
            let root = cx.weak_entity();
            gpui_kit::canvas(
                |_, _, _| (),
                move |_, _, _, cx| {
                    if let Some(root) = root.upgrade() {
                        root.update(cx, |root, cx| {
                        if root.page(cx) != super::Page::Root(Tab::Home) {
                            return;
                        }
                        if !connected {
                            return;
                        }
                        if let (Some(first), Some(elapsed)) = (
                            root.home_drawn.frame(!loading),
                            ducktape_host::perf::startup_elapsed(),
                        ) {
                            tracing::info!(target: "ducktape::perf", first, ready = !loading, since_start_ms = elapsed.as_secs_f64() * 1000.0, "home_drawn");
                        }
                        });
                    }
                },
            ).absolute().size_0()
        })
}

fn dot(palette: Palette) -> Div {
    div()
        .size(px(8.))
        .flex_none()
        .rounded_full()
        .bg(palette.accent())
}

/// How long ago `then` was, as a row's caption says it.
pub fn ago(since: Duration) -> String {
    let minutes = since.as_secs() / 60;
    match minutes {
        0 => "now".to_owned(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        1440..2880 => "yesterday".to_owned(),
        _ => format!("{}d ago", minutes / 1440),
    }
}

fn open_caption(title: Option<&str>, opened: &Opened, now: Instant) -> Option<String> {
    let title = title.filter(|title| !title.is_empty());
    let when = match opened.seated {
        true => Some(
            opened
                .left
                .map_or_else(|| "now".to_owned(), |left| ago(now - left)),
        ),
        false => None,
    };
    match (title, when) {
        (Some(title), Some(when)) => Some(format!("{title} · {when}")),
        (Some(title), None) => Some(title.to_owned()),
        (None, when) => when,
    }
}

/// Open: the programs open, the latest first, each with the title its view
/// gave its window and when it was last on screen; a press goes back to
/// where it was left, the × lets it go (it stays on Home). In debug mode
/// (`readout`) each says what it costs under its name, and the app's own
/// memory heads the list.
pub fn open(
    shown: Shown,
    seats: &Entity<Seats>,
    opened: &[Opened],
    titles: &BTreeMap<u64, String>,
    readout: Option<&Readout>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let mono = |text: String| {
        look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
            .font_family(ducktape_host::fonts::FAMILY_MONO)
            .child(text)
    };
    let on = {
        let network = shown.heading.network.clone();
        match shown.heading.me.clone() {
            Some((_, name)) if !name.is_empty() => format!("{network} · {name}"),
            _ => network,
        }
    };
    let header = root_header("Open".into(), caption(&shown.heading, on), palette);
    let app = readout.map(|readout| {
        let mut reading = ducktape_host::memory::read(false);
        ducktape_host::memory::drawn(&mut reading, &[], cx);
        div()
            .id("open/app")
            .debug_selector(|| "open/app".to_owned())
            .px(px(look::GUTTER))
            .py(px(look::gap::SM))
            .border_b_1()
            .border_color(palette.border())
            .child(mono(readout.app()))
            .children(
                cfg!(target_os = "ios")
                    .then(|| mono("View WASM is in WebKit's separate process".to_owned())),
            )
            .child(
                div()
                    .id("open/native")
                    .debug_selector(|| "open/native".to_owned())
                    .children(super::debug::native(&reading.owners).map(mono)),
            )
    });
    if opened.is_empty() {
        return div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .children(app)
            .child(empty(
                "icons/archive.svg",
                "Nothing open",
                "A program you open stays here, where you left it.",
                palette,
            ));
    }
    let badges = shown.badges.clone();
    let now = cx.background_executor().now();
    let rows = opened.iter().map(|opened| {
        let program = opened.program;
        let at = ducktape_host::runtime::slug(program);
        let row = row_of(&shown.rows, program);
        let name = row.as_ref().map_or_else(|| program.to_owned(), name_of);
        let title = titles.get(&opened.instance).map(String::as_str);
        let caption = open_caption(title, opened, now);
        let icon = row
            .as_ref()
            .map(|row| row.icon.clone())
            .filter(|icon| !icon.is_empty());
        let cost = readout.map(|readout| {
            let seat = seats.read(cx).seat(opened.instance);
            let memory = seat.and_then(|seat| seat.read(cx).memory_bytes());
            let id = format!("open/{at}/cost");
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .pt(px(look::gap::XXS))
                .children(
                    readout
                        .cost(program, opened.instance, memory)
                        .lines()
                        .map(mono),
                )
                .children(readout.activity(program, opened.instance).map(mono))
        });
        let mut line = div()
            .id(SharedString::from(format!("open/{at}")))
            .control(Role::Button, name.clone())
            .min_h(px(56.))
            .flex()
            .items_center()
            .gap(px(look::gap::LG))
            .pl(px(look::GUTTER))
            .border_b_1()
            .border_color(palette.border())
            .active(|style| style.opacity(look::PRESSED))
            .child(match icon {
                Some(icon) => svg()
                    .path(SharedString::from(icon))
                    .size(px(look::ICON_HIT))
                    .flex_none()
                    .text_color(palette.foreground())
                    .into_any_element(),
                None => div()
                    .size(px(look::ICON_HIT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        look::text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                            .child(initial(&name)),
                    )
                    .into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(look::gap::MD))
                    .flex()
                    .flex_col()
                    .child(
                        look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                            .truncate()
                            .child(name.clone()),
                    )
                    .children(caption.map(|caption| {
                        look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                            .truncate()
                            .child(caption)
                    }))
                    .children(cost),
            )
            .on_click(cx.listener(move |root, _, window, cx| {
                window.blur(cx);
                root.open(program, cx);
            }));
        if badges.get(program).is_some_and(|count| *count > 0) {
            line = line.child(dot(palette));
        }
        line.child(
            div()
                .id(SharedString::from(format!("open/{at}/close")))
                .control(Role::Button, format!("Close {name}"))
                .size(px(look::HIT))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path("icons/x.svg")
                        .size(px(look::ICON_SHEET))
                        .text_color(palette.muted()),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    cx.stop_propagation();
                    root.close_program(program, cx)
                })),
        )
    });
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .id("open")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(app)
                .children(rows)
                .child(
                    look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                        .px(px(look::GUTTER + 4.))
                        .py(px(look::gap::LG))
                        .child("A closed program stays on Home."),
                ),
        )
}

/// Notifications: the notices the programs posted, as the host's centre
/// logs them (the desktop bell's list), newest first, each under its
/// program's name and how long ago it came, an unread one in medium with a
/// dot; a press reads it and opens what it is about as a tapped system
/// notice does ([`Root::open_notice`]). "Mark all read" at the header's
/// right while any is unread, "Clear read" under the rows while any is
/// read. Which notices there are, their words, their grouping and their
/// links are each program's own; this list carries them and decides none
/// of it.
pub fn notifications(
    heading: &Heading,
    listed: (usize, bool, ListState),
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let (unread, caught_up, state) = listed;
    let on = {
        let network = heading.network.clone();
        match unread {
            0 => network,
            unread => format!("{network} · {unread} unread"),
        }
    };
    let mut header = root_header("Notifications".into(), caption(heading, on), palette);
    if unread > 0 {
        header = header.child(
            div()
                .id("notifications/mark-all")
                .control(Role::Button, "Mark all read")
                .debug_selector(|| "notifications/mark-all".to_owned())
                .h(px(look::HIT))
                .flex_none()
                .px(px(look::gap::SM))
                .flex()
                .items_center()
                .active(|style| style.opacity(look::PRESSED))
                .child(
                    look::text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                        .child("Mark all read"),
                )
                .on_click(cx.listener(|root, _, _, cx| root.mark_all_read(cx))),
        );
    }
    let screen = div().flex_1().min_h_0().flex().flex_col().child(header);
    if caught_up {
        return screen.child(empty(
            "icons/bell.svg",
            "You\u{2019}re all caught up",
            "Notices from your programs land here.",
            palette,
        ));
    }
    let now = wall();
    let root = cx.entity().downgrade();
    let rows = list(state, move |index, _, cx| {
        root.update(cx, |root, cx| {
            let entry = root.notices.read(cx).entries.get(index).cloned();
            match entry {
                Some(entry) => {
                    let row = row_of(root.drawn.rows(cx), &entry.program);
                    notice(row, entry, now, palette, cx).into_any_element()
                }
                None => clear_read(palette, cx).into_any_element(),
            }
        })
        .unwrap_or_else(|_| div().into_any_element())
    })
    .with_sizing_behavior(ListSizingBehavior::Auto);
    screen.child(rows.flex_1().min_h_0().w_full().min_w_0())
}

fn clear_read(palette: Palette, cx: &mut Context<Root>) -> Stateful<Div> {
    div()
        .id("notifications/clear-read")
        .control(Role::Button, "Clear read")
        .debug_selector(|| "notifications/clear-read".to_owned())
        .w_full()
        .h(px(look::HIT))
        .px(px(look::GUTTER))
        .flex()
        .items_center()
        .active(|style| style.opacity(look::PRESSED))
        .child(look::text(look::SECONDARY, FontWeight::MEDIUM, palette.muted()).child("Clear read"))
        .on_click(cx.listener(|root, _, _, cx| root.clear_read(cx)))
}

/// One item of the Notifications list: a centre row by its id, or Clear read under them.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Listed {
    Notice(u64),
    ClearRead,
}

/// The Notifications tab's list and its unread count: the centre's rows as last read, at the rev
/// read.
pub(super) struct Notices {
    pub(super) state: ListState,
    read_at: Option<EntriesRev>,
    entries: Vec<Entry>,
    unread: usize,
    listed: Vec<Listed>,
    _following: Option<Subscription>,
}

impl Default for Notices {
    fn default() -> Self {
        Self {
            state: ListState::new(0, ListAlignment::Top, px(0.)),
            read_at: None,
            entries: Vec::new(),
            unread: 0,
            listed: Vec::new(),
            _following: None,
        }
    }
}

impl Notices {
    pub(super) fn following(notifications: &Entity<Notifications>, cx: &mut Context<Self>) -> Self {
        let mut notices = Self::default();
        notices.follow(notifications.read(cx));
        notices._following = Some(cx.observe(notifications, |notices, notifications, cx| {
            if notices.follow(notifications.read(cx)) {
                cx.notify();
            }
        }));
        notices
    }

    pub(super) fn listed(&self) -> (usize, bool, ListState) {
        (self.unread, self.entries.is_empty(), self.state.clone())
    }

    fn follow(&mut self, notifications: &Notifications) -> bool {
        let rev = notifications.entries_rev();
        if self.read_at.as_ref() == Some(rev) {
            return false;
        }
        self.read_at = Some(rev.clone());
        let entries = notifications.rows_where(|_| true);
        self.unread = entries.iter().filter(|entry| !entry.read).count();
        let any_read = self.unread < entries.len();
        let listed: Vec<Listed> = entries
            .iter()
            .map(|entry| Listed::Notice(entry.id))
            .chain(any_read.then_some(Listed::ClearRead))
            .collect();
        let kept = kept_in_order(&self.listed, &listed);
        let mut was_kept = vec![false; self.listed.len()];
        let mut is_kept = vec![false; listed.len()];
        for &(was, is) in &kept {
            (was_kept[was], is_kept[is]) = (true, true);
        }
        let at_newest = self.state.logical_scroll_top() == ListOffset::default();
        for gone in unkept_runs(&was_kept).into_iter().rev() {
            self.state.splice(gone, 0);
        }
        for came in unkept_runs(&is_kept) {
            self.state.splice(came.start..came.start, came.len());
        }
        if at_newest {
            self.state.scroll_to(ListOffset::default());
        }
        for (was, is) in kept {
            if self.entries.get(was) != entries.get(is) {
                self.state.remeasure_items(is..is + 1);
            }
        }
        (self.entries, self.listed) = (entries, listed);
        true
    }
}

fn kept_in_order(was: &[Listed], is: &[Listed]) -> Vec<(usize, usize)> {
    let was_at: HashMap<Listed, usize> = was
        .iter()
        .enumerate()
        .map(|(at, item)| (*item, at))
        .collect();
    let both: Vec<(usize, usize)> = is
        .iter()
        .enumerate()
        .filter_map(|(is_at, item)| was_at.get(item).map(|&was_at| (was_at, is_at)))
        .collect();
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; both.len()];
    for (index, &(was_at, _)) in both.iter().enumerate() {
        let place = tails.partition_point(|&tail| both[tail].0 < was_at);
        before[index] = place.checked_sub(1).map(|prior| tails[prior]);
        match tails.get_mut(place) {
            Some(tail) => *tail = index,
            None => tails.push(index),
        }
    }
    let mut kept = Vec::with_capacity(tails.len());
    let mut next = tails.last().copied();
    while let Some(index) = next {
        kept.push(both[index]);
        next = before[index];
    }
    kept.reverse();
    kept
}

fn unkept_runs(kept: &[bool]) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (at, _) in kept.iter().enumerate().filter(|(_, kept)| !**kept) {
        match runs.last_mut() {
            Some(run) if run.end == at => run.end = at + 1,
            _ => runs.push(at..at + 1),
        }
    }
    runs
}

fn notice(
    row: Option<RailRow>,
    entry: Entry,
    now: i64,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let name = row.as_ref().map_or_else(|| entry.program.clone(), name_of);
    let lead = match &row {
        Some(row) => glyph(row, 32., look::ICON_ROW, palette),
        None => avatar(&name, 32., palette),
    };
    let when = ago(Duration::from_secs(
        u64::try_from(now - entry.at).unwrap_or(0),
    ));
    let (weight, ink) = match entry.read {
        true => (FontWeight::NORMAL, palette.muted()),
        false => (FontWeight::MEDIUM, palette.foreground()),
    };
    let said = format!(
        "{}{name}: {}",
        if entry.read { "" } else { "Unread. " },
        entry.title
    );
    let body = entry.body.replace('\n', " ");
    let id = entry.id;
    let selector = format!("notifications/{id}");
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(look::gap::SM))
                .child(
                    look::text(look::CAPTION, FontWeight::MEDIUM, palette.muted())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(name),
                )
                .child(
                    look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                        .flex_none()
                        .child(when),
                ),
        )
        .child(
            look::text(look::BODY, weight, ink)
                .truncate()
                .child(entry.title),
        )
        .children((!body.is_empty()).then(|| {
            look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .line_clamp(2)
                .child(body)
        }));
    div()
        .id(SharedString::from(selector.clone()))
        .control(Role::Button, said)
        .debug_selector(move || selector.clone())
        .w_full()
        .min_h(px(look::ROW_TALL))
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .py(px(look::gap::MD))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .active(|style| style.opacity(look::PRESSED))
        .child(lead)
        .child(words)
        .children((!entry.read).then(|| dot(palette)))
        .on_click(cx.listener(move |root, _, window, cx| {
            window.blur(cx);
            root.open_notice(id, cx);
        }))
}

fn empty(icon: &'static str, title: &str, body: &str, palette: Palette) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(look::gap::SM))
        .py(px(40.))
        .px(px(32.))
        .child(
            svg()
                .path(icon)
                .size(px(look::ICON_EMPTY))
                .text_color(palette.faint()),
        )
        .child(
            look::text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                .child(title.to_owned()),
        )
        .child(
            look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .max_w(px(280.))
                .text_center()
                .child(body.to_owned()),
        )
}

/// A program on its way (SPEC §7.3 "loading"): its glyph, its name and the
/// stage its rail row is at.
pub fn opening(row: &RailRow, palette: Palette) -> Div {
    let mut words = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(look::gap::XXS))
        .child(
            look::text(look::BODY, FontWeight::MEDIUM, palette.foreground()).child(name_of(row)),
        );
    if let Some(stage) = row.note {
        words = words
            .child(look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(stage));
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(look::gap::LG))
        .child(glyph(row, 64., 32., palette))
        .child(words)
}

/// The tab bar (Expo `TabBar`): 56 over the bottom inset, icon 22 over an 11
/// label; the chosen tab in the foreground with a 2 rule over it. Each item
/// picks its tab's root. Notifications carries a dot while a notice is
/// unread (Expo's tab dot: 8 in a 2 ring of the ground, never a count), and
/// says how many to a screen reader as the desktop's bell does.
pub fn tab_bar(
    on: Tab,
    unread: usize,
    inset: Pixels,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let tabs = [
        (Tab::Home, "tab/home", "Home", "icons/house.svg"),
        (Tab::Open, "tab/open", "Open", "icons/archive.svg"),
        (
            Tab::Notifications,
            "tab/notifications",
            "Notifications",
            "icons/bell.svg",
        ),
        (
            Tab::Account,
            "tab/account",
            "Settings",
            "icons/circle-user.svg",
        ),
    ];
    let items = tabs.map(|(tab, id, label, icon)| {
        let chosen = on == tab;
        let (tone, weight) = match chosen {
            true => (palette.foreground(), FontWeight::MEDIUM),
            false => (palette.muted(), FontWeight::NORMAL),
        };
        let mut glyph = div()
            .relative()
            .child(svg().path(icon).size(px(look::ICON_HIT)).text_color(tone));
        let name = match (tab, unread) {
            (Tab::Notifications, 1..) => SharedString::from(format!("{label}, {unread} unread")),
            _ => SharedString::from(label),
        };
        if unread > 0 && tab == Tab::Notifications {
            let marker = dot(palette)
                .id("tab/notifications/dot")
                .debug_selector(|| "tab/notifications/dot".to_owned())
                .size(px(12.))
                .border_2()
                .border_color(palette.background())
                .absolute()
                .top(px(-2.))
                .right(px(-6.));
            #[cfg(test)]
            let marker = {
                use gpui_kit::test::TestSupportExt as _;
                marker.test_support()
            };
            glyph = glyph.child(marker);
        }
        let mut item = div()
            .id(id)
            .control(Role::Tab, name)
            .aria_selected(chosen)
            .debug_selector(move || id.to_owned())
            .flex_1()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .child(glyph)
            .child(look::text(look::TINY, weight, tone).child(label))
            .on_click(cx.listener(move |root, _, window, cx| {
                window.blur(cx);
                root.pick(tab, cx);
            }));
        if chosen {
            item = item.child(
                div()
                    .absolute()
                    .top(px(-1.))
                    .left(px(look::GUTTER))
                    .right(px(look::GUTTER))
                    .h(px(2.))
                    .bg(palette.foreground()),
            );
        }
        item
    });
    div()
        .flex_none()
        .h(px(look::TAB_BAR) + inset)
        .pb(inset)
        .flex()
        .border_t_1()
        .border_color(palette.border())
        .bg(palette.background())
        .children(items)
}

fn waits(rail: &[RailRow]) -> bool {
    let coming = rail
        .iter()
        .any(|row| row.coming() && row.door == Door::Rail);
    rail.is_empty() || coming
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_wire::manifest::Tint;

    #[test]
    fn home_waits_while_the_rail_is_empty_or_a_program_is_still_read() {
        let failed_unread = RailRow {
            ships: Ships::Unknown,
            ..row("Chat", None)
        };
        let reading = RailRow {
            ships: Ships::Unknown,
            prep: Prep::Reading,
            ..row("Chat", None)
        };
        assert!(waits(&[]), "an empty rail is still on its way");
        assert!(
            !waits(&[failed_unread]),
            "a program that failed before its manifest ends the wait"
        );
        assert!(waits(&[reading]), "a program still read keeps it");
        assert!(
            !waits(&[row("Chat", None)]),
            "a program with a view ends it"
        );
    }

    #[test]
    fn home_lists_only_the_views_with_a_door_on_the_rail() {
        let doorless = RailRow {
            program: "conversations",
            door: Door::LinksOnly,
            ..row("Conversations", None)
        };
        let settings = RailRow {
            program: "identity",
            door: Door::Settings,
            ..row("Account", None)
        };
        let shown: Vec<&str> = listed(&[row("Chat", None), doorless, settings])
            .into_iter()
            .map(|row| row.program)
            .collect();
        assert_eq!(shown, ["chat"]);
    }

    #[test]
    fn a_doorless_view_stays_off_home_once_the_phone_started_it() {
        use ducktape_host::runtime::{Network, Roster, seat_started_for_test};
        let network = Network::new();
        let (doorless, chat) = ("home-started-doorless", "home-started-chat");
        seat_started_for_test(&network, doorless, &[("name", "Rooms"), ("doorless", "1")]);
        seat_started_for_test(&network, chat, &[("name", "Chat")]);
        let shown: Vec<String> = listed(&network.rail(&Roster::listing(&[doorless, chat])))
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(shown, ["Chat"]);
    }

    #[test]
    fn home_paint_reports_first_draw_and_readiness_once() {
        let mut drawn = Drawn::default();
        assert_eq!(drawn.frame(false), Some(true));
        assert_eq!(drawn.frame(false), None);
        assert_eq!(drawn.frame(true), Some(false));
        assert_eq!(drawn.frame(true), None);
        assert_eq!(drawn.frame(false), None);
        let mut ready = Drawn::default();
        assert_eq!(ready.frame(true), Some(true));
        assert_eq!(ready.frame(true), None);
    }

    fn row(label: &str, note: Option<&'static str>) -> RailRow {
        RailRow {
            program: "chat",
            label: label.into(),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: String::new(),
            note,
            ships: Ships::View,
            prep: Prep::Settled,
            door: Door::Rail,
        }
    }

    #[test]
    fn an_open_row_says_its_age_only_once_it_is_seated_in_this_run() {
        let then = Instant::now();
        let later = then + Duration::from_secs(180);
        let opened = |left, seated| Opened {
            program: "chat",
            instance: 1,
            left,
            seated,
        };
        let listed = opened(None, false);
        assert_eq!(
            open_caption(None, &listed, later),
            None,
            "from the last launch"
        );
        assert_eq!(open_caption(Some(""), &listed, later), None);
        assert_eq!(
            open_caption(Some("general"), &listed, later),
            Some("general".to_owned())
        );
        let on_top = opened(None, true);
        assert_eq!(open_caption(None, &on_top, later), Some("now".to_owned()));
        let left = opened(Some(then), true);
        assert_eq!(
            open_caption(Some("general"), &left, later),
            Some("general · 3m ago".to_owned())
        );
    }

    #[test]
    fn a_tile_names_its_program_by_manifest_else_by_id() {
        assert_eq!(name_of(&row("Chat rooms", None)), "Chat rooms");
        assert_eq!(name_of(&row("forge-view", Some("Loading"))), "Forge view");
    }

    #[test]
    fn new_holds_the_programs_with_news_and_the_grid_keeps_its_order() {
        let rows: Vec<RailRow> = ["arcade", "chat", "files", "forge"]
            .into_iter()
            .map(|program| RailRow {
                program,
                ..row(program, None)
            })
            .collect();
        let programs = |rows: Vec<&RailRow>| rows.iter().map(|row| row.program).collect::<Vec<_>>();
        assert!(sections(&rows, &BTreeMap::new()).0.is_empty());
        assert!(sections(&rows, &BTreeMap::from([("chat", 0)])).0.is_empty());
        let badges = BTreeMap::from([("forge", 2), ("chat", 1)]);
        let (new, grid) = sections(&rows, &badges);
        assert_eq!(programs(new), ["chat", "forge"]);
        assert_eq!(programs(grid), ["arcade", "chat", "files", "forge"]);
    }

    #[test]
    fn a_run_counts_them_read_then_prepared_and_ends_when_all_are_settled() {
        let rows = |states: &[(&'static str, char)]| -> Vec<RailRow> {
            (states.iter())
                .map(|&(program, state)| {
                    let (prep, ships) = match state {
                        'R' => (Prep::Reading, Ships::Unknown),
                        'r' => (Prep::Waiting, Ships::Unknown),
                        'W' => (Prep::Waiting, Ships::View),
                        'K' => (Prep::Working, Ships::View),
                        'H' => (Prep::Reading, Ships::View),
                        'N' => (Prep::Settled, Ships::Nothing),
                        _ => (Prep::Settled, Ships::View),
                    };
                    RailRow {
                        program,
                        prep,
                        ships,
                        ..row(program, (prep != Prep::Settled).then_some("Loading"))
                    }
                })
                .collect()
        };
        let mut run = Run::default();
        let mut step = |states: &[(&'static str, char)]| {
            let rows = rows(states);
            run.follow(&rows);
            run.caption(&rows)
        };
        let at = |caption: &str| Some(caption.to_owned());
        assert_eq!(step(&[("chat", 'S'), ("forge", 'S')]), None, "all settled");
        assert_eq!(
            step(&[("chat", 'R'), ("forge", 'R'), ("none", 'R')]),
            at("Loading 1/3")
        );
        assert_eq!(
            step(&[("chat", 'r'), ("forge", 'R'), ("none", 'r')]),
            at("Loading 3/3")
        );
        assert_eq!(
            step(&[("chat", 'r'), ("forge", 'r'), ("none", 'r')]),
            at("Loading 3/3"),
            "prepared before the tiles came"
        );
        assert_eq!(
            step(&[("chat", 'W'), ("forge", 'W'), ("none", 'N')]),
            at("Preparing 1/2")
        );
        assert_eq!(
            step(&[("chat", 'K'), ("forge", 'W'), ("none", 'N'), ("trade", 'R')]),
            at("Preparing 1/2 · Chat"),
            "grew with a program that started meanwhile"
        );
        assert_eq!(
            step(&[("chat", 'S'), ("forge", 'K'), ("none", 'N'), ("trade", 'R')]),
            at("Preparing 2/2 · Forge")
        );
        assert_eq!(
            step(&[("chat", 'S'), ("forge", 'S'), ("none", 'N'), ("trade", 'R')]),
            at("Loading 1/1"),
            "the next run did not begin as this one ended"
        );
        assert_eq!(step(&[("trade", 'S'), ("chat", 'H')]), at("Loading 1/1"));
        assert_eq!(
            step(&[("trade", 'S'), ("chat", 'K')]),
            at("Preparing 1/1 · Chat")
        );
        assert_eq!(step(&[("trade", 'S'), ("chat", 'S')]), None);
    }

    #[test]
    fn the_rings_part_is_one_side_long_and_cut_at_a_corner() {
        let side = 64.;
        let shown = |lap: f32| {
            [0, 1, 2, 3].map(|edge| (side - super::along(edge, lap, side).abs()).max(0.))
        };
        for lap in [0., 0.1, 0.25, 0.4, 0.8, 0.95] {
            let length: f32 = shown(lap).iter().sum();
            assert!((length - side).abs() < 1e-3, "{lap}: {length}");
        }
        assert_eq!(shown(0.), [side, 0., 0., 0.]);
        assert_eq!(shown(0.125), [32., 32., 0., 0.]);
        assert_eq!(shown(0.875), [32., 0., 0., 32.]);
    }

    #[test]
    fn the_filter_reads_names_and_ids() {
        assert!(answers(&row("Chat rooms", None), ""));
        assert!(answers(&row("Chat rooms", None), "rooms"));
        assert!(answers(&row("Rooms", None), "chat"));
        assert!(!answers(&row("Rooms", None), "forge"));
    }

    #[test]
    fn ago_says_minutes_hours_then_days() {
        let minutes = |m: u64| ago(Duration::from_secs(m * 60));
        assert_eq!(minutes(0), "now");
        assert_eq!(minutes(4), "4m ago");
        assert_eq!(minutes(130), "2h ago");
        assert_eq!(minutes(1500), "yesterday");
        assert_eq!(minutes(3 * 1440), "3d ago");
    }
}
