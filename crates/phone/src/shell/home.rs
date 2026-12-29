//! The tab roots: Home (the network's programs, IA B, wasm-mobile SPEC
//! §7.2: a tinted grid, four across, the ones with news first), the heading that stands in for
//! the Notifications tab's view until it draws, and the tab bar under them (the Account tab is
//! `account`'s). Drawn in the Expo kit's measures ([`look`]); the words are the shell boards'
//! (`design/canvas/shell`).

use super::Root;
use super::drawn::Heading;
use super::look::{self, Palette, Spoken as _};
use super::stack::Tab;
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::render::Worn;
use ducktape_host::runtime::{Door, Place, Prep, ProgramList, RailRow, Ships, name_as_read};
use ducktape_host::session::Link;
use gpui_kit::component::RoleOverride;
use gpui_kit::component::input::{Input, InputMode, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, PaintPose, ParentElement as _, Pixels, PosedExt as _, Rgba, Role, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    part, px, relative, svg,
};
use std::collections::BTreeMap;
use std::time::Duration;

/// The label over Home's grid of every program: the store's shape, never
/// the store's word (SPEC §7.2, App Store 4.7), on screen wherever that grid is.
pub const ON_THIS_NETWORK: Phrase = crate::sentences::programs_on_this_network;

/// What a tab root draws from its slices: its heading, the rail's rows and their unread counts.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) network_title: gpui_kit::FocusHandle,
    pub(super) landing: ducktape_host::render::Landing,
    pub(super) heading: Heading,
    pub(super) rows: Vec<RailRow>,
    pub(super) badges: BTreeMap<&'static str, i64>,
    pub(super) list: ProgramList,
    pub(super) scroll: ScrollHandle,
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

/// `program` by its `row`'s name, or by its own while the network lists none.
pub fn name_in(row: Option<&RailRow>, program: &str) -> Phrase {
    row.map_or_else(
        || Phrase::as_is(name_as_read(program)),
        |row| row.label.clone(),
    )
}

/// Every program the network lists with a view, or still on its way, in
/// the roster's order (the desktop rail's), none privileged: what opens
/// (Home's grid leaves out the ones still on their way).
pub fn listed(rows: &[RailRow]) -> Vec<RailRow> {
    rows.iter().filter(|row| has_a_tile(row)).cloned().collect()
}

fn has_a_tile(row: &RailRow) -> bool {
    row.ships == Ships::View && row.door == Door::Rail
}

/// `program`'s row, while the network lists it, whether or not it has a view.
pub fn row_of(rows: &[RailRow], program: &str) -> Option<RailRow> {
    rows.iter().find(|row| row.program == program).cloned()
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

/// A person's round face at `side`, as every view draws it: their picture, the plain ground while it is on its
/// way, or the pattern their name makes where they have none.
pub fn person(name: &str, wears: &Worn, side: f32, palette: Palette) -> Div {
    let face = div().size(px(side)).flex_none().rounded_full();
    match wears {
        Worn::Nothing => patterned(name, face),
        Worn::Unread => face.bg(palette.surface_raised()),
        Worn::Picture(picture) => {
            let drawn = picture.disc(px(side));
            face.bg(palette.surface_raised()).child(drawn)
        }
    }
}

fn patterned(name: &str, face: Div) -> Div {
    let drawn = design::pattern(name, 0.5);
    let [ground, ink] =
        [drawn.ground, drawn.ink].map(|[r, g, b, a]| Hsla::from(Rgba { r, g, b, a }));
    let shapes = svg()
        .data(drawn.shapes.as_bytes())
        .size_full()
        .text_color(ink)
        .debug_selector(|| "face/pattern".into());
    face.bg(ground).child(shapes)
}

fn root_header(id: &str, title: Words, caption: Words, palette: Palette) -> Div {
    let palette = palette.in_a_bar();
    let words = div()
        .flex_1()
        .min_w_0()
        .px(px(look::gap::SM))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            palette
                .line(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                .heads(SharedString::from(format!("{id}/title")), 1, title),
        )
        .child(
            palette
                .line(look::CAPTION, FontWeight::NORMAL, palette.muted())
                .says(SharedString::from(format!("{id}/caption")), caption),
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

pub(super) fn caption(session: &Heading, on: Words, t: Tongue) -> Words {
    let network = &session.network;
    if session.connected {
        match &session.link {
            Link::Connected => on,
            Link::Away(silence) => (silence.caption(network, t))
                .unwrap_or_else(|| say!(t, network_reconnecting, network)),
            Link::Disconnected(_) | Link::Down(_) => say!(t, network_disconnected, network),
        }
    } else if session.connecting {
        connecting(&session.reaching.said(t), t)
    } else if !session.error.is_empty() {
        session.error.said(t)
    } else {
        say!(t, not_connected)
    }
}

pub(super) fn connecting(node: &str, t: Tongue) -> Words {
    say!(t, connecting_to_node, node)
}

fn section_head(id: &'static str, label: Words, palette: Palette) -> Div {
    div()
        .min_h(px(40.))
        .flex()
        .items_center()
        .pt(px(look::gap::LG))
        .pb(px(look::gap::XXS))
        .px(px(look::GUTTER))
        .child(
            palette
                .text(look::CAPTION, FontWeight::MEDIUM, palette.muted())
                .heads(id, 2, label),
        )
}

/// A program's glyph: the icon its view's manifest declares, or its name's
/// initial when it declares none, in the ink of the tint the manifest names
/// on that tint's ground (SPEC §7.7; no tint: the neutral filled tile). The
/// name it stands by says the initial.
pub fn glyph(row: &RailRow, side: f32, icon: f32, palette: Palette, t: Tongue) -> Div {
    let (ground, ink) = palette.tint(row.tint);
    let tile = div()
        .size(px(side))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(ground);
    if row.icon.is_empty() {
        let initial = initial(&row.label.said(t));
        let word = palette.in_a_mark();
        tile.child(a11y::said_otherwise(
            word.text(look::BODY, FontWeight::MEDIUM, ink)
                .child(initial),
        ))
    } else {
        tile.child(
            svg()
                .path(SharedString::from(row.icon.clone()))
                .size(px(icon))
                .text_color(ink),
        )
    }
}

fn answers(row: &RailRow, query: &str, t: Tongue) -> bool {
    let names = [row.label.said(t), row.label.english()];
    let is_named = names.iter().any(|name| name.to_lowercase().contains(query));
    is_named || row.program.contains(query)
}

pub(super) const FILTER: Phrase = crate::sentences::filter_by_name;

fn search(field: &Entity<InputState>, focused: bool, palette: Palette, cx: &gpui_kit::App) -> Div {
    let (edge, thick) = palette.field_edge(false, focused);
    div().px(px(look::GUTTER)).child(
        div()
            .min_h(px(look::CONTROL))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(search_field(field, palette, cx)),
            ),
    )
}

fn search_field(
    field: &Entity<InputState>,
    palette: Palette,
    cx: &gpui_kit::App,
) -> a11y::TextField<InputMode> {
    let [size, _] = palette.letters().of(look::BODY);
    let input = Input::new(field)
        .appearance(false)
        .text_size(size)
        .py_0()
        .px_0()
        .role(RoleOverride::Presentational);
    let named = FILTER.said(Tongue::of(cx));
    a11y::text_field("home/search", field, input)
        .control(Role::TextInput, named)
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
    pub fn caption(&self, rows: &[RailRow], t: Tongue) -> Option<Words> {
        let run: Vec<&RailRow> = (rows.iter())
            .filter(|row| self.0.contains(&row.program))
            .collect();
        if run
            .iter()
            .any(|row| row.coming() || row.prep == Prep::Reading)
        {
            let read = run.iter().filter(|row| row.prep != Prep::Reading).count();
            let total = run.len();
            let place = (read + 1).min(total);
            return Some(say!(t, loading_place_total, place, total));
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
            Some(row) => {
                let name = &row.label;
                say!(t, preparing_place_total_name, place, total, name)
            }
            None => say!(t, preparing_place_total, place, total),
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
        let runs = part(move |_, _| {
            let run = run.clone();
            let run = div()
                .debug_selector(move || run)
                .size_full()
                .bg(palette.foreground());
            run.posed(move |bounds, window, cx| {
                let lap = ducktape_host::motion::goes_round(bounds, RING_LAP, window, cx);
                let scale = window.scale_factor();
                let by = along(edge, lap, side) * scale;
                let by = match edge {
                    0 => [by, 0.],
                    1 => [0., by],
                    2 => [-by, 0.],
                    _ => [0., -by],
                };
                PaintPose::about(bounds.center().scale(scale), by, 1., 0.)
            })
        });
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .child(runs)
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

/// Four tiles in a row, and fewer as larger letters take their names' room.
pub(super) fn tiles_in_a_row(palette: Palette) -> f32 {
    (4. / palette.letters().by()).round().clamp(1., 4.)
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
    let t = Tongue::of(cx);
    let name = row.label.said(t);
    let prepared = row.prep == Prep::Settled;
    let mut face = glyph(row, 60., 30., palette, t);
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
    let called = match news {
        true => say!(t, name_new, name),
        false => name.clone(),
    };
    let stage = row.note.map(|stage| stage.said(t));
    let tile = div()
        .id(SharedString::from(tile_id.clone()))
        .debug_selector(move || tile_id.clone())
        .control(Role::Button, called)
        .when_some(stage.clone(), |tile, stage| {
            tile.aria_description(SharedString::from(stage))
        })
        .w(relative(1. / tiles_in_a_row(palette)))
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
            palette
                .line(look::SECONDARY, FontWeight::NORMAL, palette.foreground())
                .max_w_full()
                .text_center()
                .child(name),
        )
        .on_press(cx.listener(move |root, _, window, cx| {
            window.blur(cx);
            root.open(program, cx);
        }))
        .children(stage.filter(|_| prepared).map(|stage| {
            palette
                .text(look::TINY, FontWeight::NORMAL, palette.muted())
                .text_center()
                .debug_selector(move || note_id.clone())
                .mt(px(-look::gap::XS))
                .child(stage)
        }));
    let tile = a11y::keyboard(tile, palette.foreground());
    match prepared {
        true => tile,
        false => Patch::default().busy().on(tile),
    }
}

pub(super) fn try_again(id: &'static str, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    super::join::button(
        id,
        say!(Tongue::of(cx), try_again),
        super::join::Kind::Small,
        None,
        false,
        palette,
    )
    .on_press(cx.listener(|root, _, _, cx| {
        (root.shared.session).update(cx, |session, cx| session.poll_now(cx));
        (root.shared.rail).update(cx, |rail, cx| rail.ask_again(cx));
    }))
}

/// Under the network's still mark, once its node refused the app: that it did, and Try again.
pub(super) fn refusal(link: &Link, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let (_, refuses) = link.away("", t);
    let stays = Link::stays_here(t);
    let said = Words::joined([refuses.clone(), stays.clone()], " ");
    let words = div()
        .when(!palette.stacked(), |words| words.flex_1().min_w_0())
        .child(
            palette
                .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                .child(refuses),
        )
        .child(
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .child(stays),
        );
    let row = div().id("home/refused");
    let row = a11y::live(row, Role::Status, accesskit::Live::Polite, said);
    look::apart(row, palette)
        .flex_none()
        .px(px(look::GUTTER))
        .py(px(look::gap::SM))
        .border_color(palette.border())
        .child(words)
        .child(div().flex().child(try_again("home/again", palette, cx)))
}

fn why_not_listed(
    (why, next): (Words, Words),
    palette: Palette,
    cx: &mut Context<Root>,
) -> AnyElement {
    div()
        .max_w(px(280.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(look::gap::SM))
        .child(
            palette
                .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                .child(why),
        )
        .child(
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .child(next),
        )
        .child(
            div()
                .pt(px(look::gap::SM))
                .child(try_again("home/again", palette, cx)),
        )
        .into_any_element()
}

/// Home's caption: that the network is away is not said there again where Home's body says it.
fn caption_over(heading: &Heading, on: Words, body_says_away: bool, t: Tongue) -> Words {
    match body_says_away {
        true => on,
        false => super::networks::caption(heading, on, t),
    }
}

/// Home's caption: who reads, and how many programs the network lists, once it was read.
fn who_and_how_many(
    me: Option<&(u64, String)>,
    list: ProgramList,
    count: usize,
    t: Tongue,
) -> Words {
    let is_known = count > 0 || list == ProgramList::Read;
    let programs = is_known.then(|| say!(t, count_programs, count));
    let me = me.filter(|(_, name)| !name.is_empty());
    let me = me.map(|(_, name)| Words::as_is(name.clone()));
    Words::joined(me.into_iter().chain(programs), " · ")
}

fn no_match(sought: &str, palette: Palette, t: Tongue) -> Stateful<Div> {
    let said = say!(t, no_program_matches_sought, sought);
    let line = palette
        .text(look::BODY, FontWeight::NORMAL, palette.muted())
        .id("home/no-match")
        .debug_selector(|| "home/no-match".to_owned())
        .py(px(look::gap::XL))
        .px(px(look::GUTTER))
        .text_center();
    a11y::live(line, Role::Status, accesskit::Live::Polite, said.clone()).child(said)
}

pub fn home(
    shown: Shown,
    run: &Run,
    field: &Entity<InputState>,
    filtering: bool,
    palette: Palette,
    window: &gpui_kit::Window,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let searching = gpui_kit::Focusable::focus_handle(field.read(cx), cx).is_focused(window);
    let sought = field.read(cx).value().trim().to_owned();
    let query = sought.to_lowercase();
    let counting = run.caption(&shown.rows, t);
    let all = listed(&shown.rows);
    let (loading, connected) = (waits(&shown.rows), shown.heading.connected);
    let count = all.len();
    let rows: Vec<RailRow> = all
        .into_iter()
        .filter(|row| answers(row, &query, t))
        .collect();
    let badges: BTreeMap<&'static str, i64> = shown.badges.clone();
    let grid =
        |rows: &[&RailRow], section: &'static str, grouping: bool, cx: &mut Context<Root>| {
            let mut tiles: Vec<Stateful<Div>> = Vec::new();
            let mut groups: Vec<Words> = Vec::new();
            for &row in rows {
                match row.group_name().filter(|_| grouping) {
                    Some(group) if groups.contains(&group) => {}
                    Some(group) => {
                        let members: Vec<&RailRow> = rows
                            .iter()
                            .copied()
                            .filter(|it| it.group_name().as_ref() == Some(&group))
                            .collect();
                        let known_by = ducktape_host::runtime::intern(&group);
                        tiles.push(super::group::tile(known_by, &members, palette, cx));
                        groups.push(group);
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
    let mut body = look::scrolls("home", say!(t, home), palette)
        .track_scroll(&shown.scroll)
        .flex_1();
    if filtering {
        body = body.child(search(field, searching, palette, cx));
    }
    if !new.is_empty() {
        body = body
            .child(section_head("new/title", say!(t, new), palette))
            .child(grid(&new, "new", false, cx));
    }
    let nothing_to_show = rows.is_empty() && loading;
    let nothing_answers = rows.is_empty() && !query.is_empty();
    let heading = &shown.heading;
    let body = match nothing_to_show {
        false if nothing_answers => body.child(no_match(&sought, palette, t)),
        false => body
            .child(section_head(
                "home/programs",
                ON_THIS_NETWORK.said(t),
                palette,
            ))
            .child(grid(&every, "home", query.is_empty(), cx)),
        true => {
            let why = (shown.list).why(&heading.network, &heading.link, t);
            let said = match &why {
                Some((why, next)) => Words::joined([why.clone(), next.clone()], ". "),
                None if shown.list == ProgramList::Read => say!(t, loading),
                None => say!(t, connecting),
            };
            let words = why.map(|why| why_not_listed(why, palette, cx));
            let (worn, landing) = (&heading.mark, &shown.landing);
            let mark = ducktape_host::render::mark_in_the_middle(said, words, worn, landing);
            body.flex().flex_col().child(mark)
        }
    };
    let on = counting
        .unwrap_or_else(|| who_and_how_many(shown.heading.me.as_ref(), shown.list, count, t));
    let away = shown.list.says_away(&shown.heading.link) && !shown.heading.connecting;
    let body_says_away = nothing_to_show && away;
    let refused = shown.heading.refused() && !body_says_away;
    let refusal = refused.then(|| refusal(&shown.heading.link, palette, cx).border_b_1());
    let caption = caption_over(&shown.heading, on, body_says_away || refused, t);
    let awaits_the_mark = nothing_to_show && shown.list.unread();
    let (icon, label) = match filtering {
        true => ("icons/x.svg", say!(t, close_filter)),
        false => ("icons/search.svg", FILTER.said(t)),
    };
    let press = cx.listener(move |root, _, window, cx| root.filter(!filtering, window, cx));
    let filter = look::hit("home/filter", label, icon, press, palette);
    let header =
        super::networks::header(&shown, caption, awaits_the_mark, None, palette, window, cx);
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(header.child(filter))
        .children(refusal)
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

/// The Notifications tab's heading until its view draws one of its own.
pub(super) fn notices_on_their_way(heading: &Heading, palette: Palette, cx: &gpui_kit::App) -> Div {
    let t = Tongue::of(cx);
    root_header(
        "notifications",
        say!(t, notifications),
        caption(heading, Words::as_is(heading.network.clone()), t),
        palette,
    )
}

fn dot(palette: Palette) -> Div {
    div()
        .size(px(8.))
        .flex_none()
        .rounded_full()
        .bg(palette.accent())
}

/// The tab bar (Expo `TabBar`): 56 over the bottom inset, icon 22 over an 11
/// label; the chosen tab in the foreground with a 2 rule over it. Each item
/// picks its tab's root. Notifications carries a dot while a notice is
/// unread (Expo's tab dot: 8 in a 2 ring of the ground, never a count), and
/// says how many to a screen reader as the desktop's bell does.
pub struct Dock {
    pub bar: Vec<Tab>,
    pub places: Vec<Place>,
    pub showing: Option<String>,
}

struct DockCell {
    id: SharedString,
    label: Words,
    icon: SharedString,
    chosen: bool,
    tab: Tab,
    route: Option<String>,
}

fn cells(on: Tab, dock: Dock, t: Tongue) -> Vec<DockCell> {
    let place_cell = |place: &Place| DockCell {
        id: format!("tab/place/{}", place.route).into(),
        label: place.name.said(t),
        icon: place.icon.clone().into(),
        chosen: on == Tab::Main && dock.showing.as_deref() == Some(place.route.as_str()),
        tab: Tab::Main,
        route: Some(place.route.clone()),
    };
    let tab_cell = |tab: Tab| {
        let (id, label, icon) = match tab {
            Tab::Home | Tab::Main => ("tab/home", say!(t, home), "icons/house.svg"),
            Tab::Notifications => (
                "tab/notifications",
                say!(t, notifications),
                "icons/bell.svg",
            ),
            Tab::Account => ("tab/account", say!(t, settings), "icons/circle-user.svg"),
        };
        DockCell {
            id: id.into(),
            label,
            icon: icon.into(),
            chosen: on == tab,
            tab,
            route: None,
        }
    };
    (dock.bar.iter())
        .flat_map(|tab| match tab {
            Tab::Main => dock.places.iter().map(place_cell).collect(),
            tab => vec![tab_cell(*tab)],
        })
        .collect()
}

pub fn tab_bar(
    on: Tab,
    dock: Dock,
    unread: usize,
    (inset, stop): (Pixels, &FocusHandle),
    palette: Palette,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let cells = cells(on, dock, t);
    let at = (cells.iter().position(|cell| cell.chosen)).unwrap_or_default();
    let count = cells.len();
    let goes: Vec<_> = (cells.iter())
        .map(|cell| (cell.tab, cell.route.clone()))
        .collect();
    let root = cx.weak_entity();
    let turn = move |to: usize, _: &mut Window, cx: &mut App| {
        let (tab, route) = &goes[to];
        root.update(cx, |root, cx| root.turn(*tab, route.as_deref(), cx))
            .unwrap_or_default();
    };
    let items = cells.into_iter().enumerate().map(|(nth, cell)| {
        let DockCell {
            id,
            label,
            icon,
            chosen,
            tab,
            route,
        } = cell;
        let (tone, weight) = match chosen {
            true => (palette.foreground(), FontWeight::MEDIUM),
            false => (palette.muted(), FontWeight::NORMAL),
        };
        let mut glyph = div()
            .relative()
            .child(svg().path(icon).size(px(look::ICON_HIT)).text_color(tone));
        let name = match (tab, unread) {
            (Tab::Notifications, 1..) => say!(t, label_unread_unread, label, unread),
            _ => label.clone(),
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
        let selector = id.to_string();
        let mut item = div()
            .id(id)
            .control(Role::Tab, name)
            .aria_selected(chosen)
            .debug_selector(move || selector)
            .flex_1()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .child(glyph)
            .child({
                let words = palette.in_a_mark().text(look::TINY, weight, tone);
                words.child(label)
            })
            .on_press(cx.listener(move |root, _, window, cx| {
                if !root.dock_stop.is_focused(window) {
                    window.blur(cx);
                }
                root.turn(tab, route.as_deref(), cx);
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
        a11y::roving_item(item, (nth == at).then_some(stop), palette.foreground())
    });
    let bar = div().id("tab").control(Role::TabList, say!(t, tab_bar));
    a11y::roving(
        bar,
        stop,
        accesskit::Orientation::Horizontal,
        [at, count],
        turn,
    )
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

pub(super) fn waits_for_its_first_tile(rail: &[RailRow]) -> bool {
    waits(rail) && !rail.iter().any(has_a_tile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::runtime::{Note, shown_for_test};
    use ducktape_host::session::Silence;
    use view_wire::manifest::Tint;

    #[test]
    fn the_dock_draws_the_main_views_places_first_and_lights_the_one_it_shows() {
        let place = |route: &str, name: Phrase| Place {
            route: route.into(),
            icon: "icons/house.svg".into(),
            name,
        };
        let dock = |showing: Option<&str>| Dock {
            bar: vec![Tab::Main, Tab::Notifications, Tab::Account],
            places: vec![
                place("desk", shown_for_test("Desk", "데스크")),
                place("workspace", Phrase::as_is("Workspace")),
            ],
            showing: showing.map(str::to_owned),
        };
        let read = |on: Tab, dock: Dock, t: Tongue| -> Vec<(String, bool, Option<String>)> {
            (cells(on, dock, t).into_iter())
                .map(|cell| (cell.label.to_string(), cell.chosen, cell.route))
                .collect()
        };
        let drawn = |on: Tab, dock: Dock| read(on, dock, Tongue::ENGLISH);
        assert_eq!(
            drawn(Tab::Main, dock(Some("workspace"))),
            [
                ("Desk".to_owned(), false, Some("desk".to_owned())),
                ("Workspace".to_owned(), true, Some("workspace".to_owned())),
                ("Notifications".to_owned(), false, None),
                ("Settings".to_owned(), false, None),
            ]
        );
        let in_korean = read(Tab::Main, dock(None), Tongue::brought("ko")).into_iter();
        let in_korean: Vec<_> = in_korean.map(|(label, ..)| label).collect();
        assert_eq!(in_korean, ["데스크", "Workspace", "알림", "설정"]);
        let lit: Vec<_> = (drawn(Tab::Account, dock(Some("desk"))).into_iter())
            .filter(|(_, chosen, _)| *chosen)
            .map(|(label, ..)| label)
            .collect();
        assert_eq!(lit, ["Settings"], "a place lit while another tab is on");
        let own = Dock {
            bar: vec![Tab::Home, Tab::Notifications, Tab::Account],
            places: Vec::new(),
            showing: None,
        };
        let labels: Vec<_> = (drawn(Tab::Home, own).into_iter())
            .map(|(label, ..)| label)
            .collect();
        assert_eq!(labels, ["Home", "Notifications", "Settings"]);
    }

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
    fn home_counts_the_programs_only_once_they_were_read() {
        let me = (7, "eddy".to_owned());
        let said = |list, count| who_and_how_many(Some(&me), list, count, Tongue::ENGLISH);
        assert_eq!(said(ProgramList::Unreached, 0), "eddy");
        assert_eq!(said(ProgramList::Coming, 0), "eddy");
        assert_eq!(said(ProgramList::Read, 0), "eddy · 0 programs");
        assert_eq!(said(ProgramList::Read, 1), "eddy · 1 program");
        let nobody = who_and_how_many(None, ProgramList::Read, 8, Tongue::brought("ko"));
        assert_eq!(nobody, "프로그램 8개");
    }

    #[test]
    fn a_network_that_is_away_is_said_once_on_home() {
        let blocked = "The link is blocked";
        for (silence, said) in [
            (Silence::Unexplained, "lab · reconnecting"),
            (Silence::Barred, blocked),
        ] {
            let heading = Heading {
                network: "lab".into(),
                connected: true,
                link: Link::Away(silence),
                ..Default::default()
            };
            let over = |body_says_away| {
                caption_over(
                    &heading,
                    Words::as_is("eddy"),
                    body_says_away,
                    Tongue::ENGLISH,
                )
            };
            assert_eq!(over(true), "eddy");
            assert_eq!(over(false), said);
            assert!(heading.reached_for(), "its mark does not breathe");
        }
        let refused = Heading {
            connected: true,
            link: Link::Disconnected(Phrase::as_is("node answered 403: forbidden")),
            ..Default::default()
        };
        assert!(refused.refused() && !refused.reached_for());
        let answers = Heading::default();
        assert!(!answers.refused() && !answers.reached_for());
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
        let shown: Vec<Phrase> = listed(&network.rail(&Roster::listing(&[doorless, chat])))
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(shown, [Phrase::as_is("Chat")]);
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

    fn row(label: &str, note: Option<Note>) -> RailRow {
        RailRow {
            program: "chat",
            label: Phrase::as_is(label.to_owned()),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note,
            ships: Ships::View,
            prep: Prep::Settled,
            door: Door::Rail,
        }
    }

    #[test]
    fn a_program_is_found_by_its_name_as_its_reader_reads_it_by_the_english_one_and_by_its_id() {
        let files = RailRow {
            program: "ducktape-industries/files",
            label: shown_for_test("Files", "파일"),
            ..row("", None)
        };
        let korean = Tongue::brought("ko");
        for typed in ["", "file", "파일", "ducktape-ind"] {
            assert!(answers(&files, typed, korean), "{typed}");
        }
        assert!(!answers(&files, "채팅", korean));
        assert!(!answers(&files, "파일", Tongue::ENGLISH));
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
                        ..row(program, (prep != Prep::Settled).then_some(Note::Loading))
                    }
                })
                .collect()
        };
        let mut run = Run::default();
        let mut step = |states: &[(&'static str, char)]| {
            let rows = rows(states);
            run.follow(&rows);
            run.caption(&rows, Tongue::ENGLISH)
        };
        let at = |caption: &str| Some(Words::as_is(caption.to_owned()));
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
            at("Preparing 1/2 · chat"),
            "grew with a program that started meanwhile"
        );
        assert_eq!(
            step(&[("chat", 'S'), ("forge", 'K'), ("none", 'N'), ("trade", 'R')]),
            at("Preparing 2/2 · forge")
        );
        assert_eq!(
            step(&[("chat", 'S'), ("forge", 'S'), ("none", 'N'), ("trade", 'R')]),
            at("Loading 1/1"),
            "the next run did not begin as this one ended"
        );
        assert_eq!(step(&[("trade", 'S'), ("chat", 'H')]), at("Loading 1/1"));
        assert_eq!(
            step(&[("trade", 'S'), ("chat", 'K')]),
            at("Preparing 1/1 · chat")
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
        let finds = |label, typed| answers(&row(label, None), typed, Tongue::ENGLISH);
        assert!(finds("Chat rooms", ""));
        assert!(finds("Chat rooms", "rooms"));
        assert!(finds("Rooms", "chat"));
        assert!(!finds("Rooms", "forge"));
    }
}
