//! A program on top of the stack: its view fills the screen inside the safe
//! area, and the shell draws nothing over it. The shell's `←` and `···`
//! stand in the title row the view marks (view-wire, level 94), and a view
//! that marks none is drawn under a row of the shell's with its name.
//! Over it, and over every other screen, stands the one view the network keeps there ([`over_all`]).
//!
//! The view is laid out at the screen's width whatever its manifest's
//! `min_width` (the narrowest pointer window): never widened, scrolled or
//! zoomed for it (the seat sends it the body as it is under touch).

use super::Root;
use super::look::{self, Palette, Spoken as _};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::render::{KeysHome, Risen, RowEnd, RowEnds, ViewTree, at_home};
use ducktape_host::runtime::{Network, Seat, Standin};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, KeyContext, ParentElement as _, Stateful, Styled as _, WeakEntity, Window, div,
    px,
};
use std::rc::Rc;

/// What the seat shows: its standin (a load, a failure, a stopped view)
/// over any tree it keeps, else its tree, else what a load stands as. `view` says whose it is to be
/// while no seat is there to say it.
pub fn body(
    seat: Option<&Entity<Seat>>,
    view: Option<(&Network, &'static str)>,
    cx: &App,
) -> AnyElement {
    let Some(entity) = seat else {
        return Standin::before_its_seat(view, cx);
    };
    let seat = entity.read(cx);
    match (seat.standin(), seat.tree()) {
        (Some(standin), _) => standin.element(entity.clone(), cx),
        (None, Some(tree)) => {
            let drawn = viewed(seat, tree).w_full().flex_1().min_h_0();
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(drawn)
                .children(seat.notice().element(entity.clone(), cx))
                .into_any_element()
        }
        (None, None) => Standin::before_it_draws(seat, cx),
    }
}

fn viewed(seat: &Seat, tree: Entity<ViewTree>) -> Stateful<Div> {
    let mut context = KeyContext::default();
    context.set("ducktape_view", format!("view{}", seat.instance()));
    let whole = gpui_kit::StyleRefinement::default().size_full();
    div()
        .id(seat.ax_mark())
        .key_context(context)
        .child(gpui_kit::AnyView::from(tree).cached(whole))
}

/// The view that stays over every screen, for the whole of the screen's safe area: nothing stands
/// in for one on its way or one that stopped, and a press beside what it draws is of what lies
/// beneath. `home` is where its keys are.
pub fn over_all(seat: &Entity<Seat>, home: &KeysHome, cx: &App) -> Option<AnyElement> {
    let seat = seat.read(cx);
    let tree = seat.tree().filter(|_| seat.standin().is_none())?;
    let drawn = viewed(seat, tree).size_full().into_any_element();
    Some(at_home(home, drawn))
}

/// Whether [`body`] shows the view of `seat`, and nothing in its place.
pub fn is_drawn(seat: &Entity<Seat>, cx: &App) -> bool {
    let seat = seat.read(cx);
    seat.tree().is_some() && seat.standin().is_none()
}

/// Where the title row that rises into the header stands, in the view this seat shows
/// ([`body`]), or nothing when what it shows has none.
pub fn risen(seat: &Entity<Seat>, cx: &App) -> Option<Risen> {
    let seat = seat.read(cx);
    let tree = seat.tree().filter(|_| seat.standin().is_none())?;
    tree.read(cx).risen(cx)
}

/// `shell` draws by [`risen`] and [`holds_the_controls`], and is drawn again as they change.
pub fn goes_by(seat: Option<&Entity<Seat>>, shell: gpui_kit::EntityId, cx: &App) {
    if let Some(tree) = seat.and_then(|seat| seat.read(cx).tree()) {
        tree.read(cx).tell_of_title_row(shell, cx);
    }
}

/// `shell` draws by whether this seat [`is_covered`], and is drawn again as that changes.
pub fn goes_by_the_cover(seat: &Entity<Seat>, shell: gpui_kit::EntityId, cx: &App) {
    if let Some(tree) = seat.read(cx).tree() {
        tree.read(cx).tell_of_cover(shell, cx);
    }
}

/// Whether a sheet or a dialog of the view this seat shows lies over all of its screen.
pub fn is_covered(seat: &Entity<Seat>, cx: &App) -> bool {
    let seat = seat.read(cx);
    let tree = seat.tree().filter(|_| seat.standin().is_none());
    tree.is_some_and(|tree| tree.read(cx).is_covered(cx))
}

/// Whether the view on screen has a title row of its own, with the shell's controls in it.
pub fn holds_the_controls(seat: &Entity<Seat>, cx: &App) -> bool {
    let tree = seat.read(cx).tree();
    tree.is_some_and(|tree| tree.read(cx).holds_row_ends())
}

/// The shell's own title row, over what has none: a view that marks none (a web page, a game), a
/// view on its way or failed. `name` is the program's, and `seat`, over `view`, says whether it may stand
/// there yet.
pub fn title_row(
    name: Words,
    seat: Option<&Entity<Seat>>,
    view: (&Network, &'static str, u64),
    ends: &RowEnds,
    palette: Palette,
    cx: &App,
) -> Div {
    let name = palette
        .in_a_bar()
        .line(look::HEADING, FontWeight::MEDIUM, palette.foreground())
        .flex_1()
        .min_w_0()
        .px(px(look::gap::SM))
        .heads("title-row/name", 1, name);
    let name = div().flex_1().min_w_0().flex().child(name);
    let name = Seat::names_while_it_loads(seat.map(|seat| seat.read(cx)), view, name);
    look::bar(palette)
        .child(ends(RowEnd::Back, cx))
        .child(name)
        .child(ends(RowEnd::More, cx))
}

/// The shell's controls in a title row, a view's or its own: `←` goes back as the swipe
/// does, `···` opens the menu of the program on top.
pub fn controls(root: WeakEntity<Root>) -> RowEnds {
    Rc::new(move |end, cx| {
        let palette = look::palette(cx);
        let root = root.clone();
        let t = Tongue::of(cx);
        let (id, name, icon, act): (_, _, _, fn(&mut Root, &mut Context<Root>)) = match end {
            RowEnd::Back => (
                "title-row/back",
                say!(t, back),
                "icons/arrow-left.svg",
                Root::back,
            ),
            RowEnd::More => (
                "title-row/more",
                say!(t, more),
                "icons/ellipsis.svg",
                Root::more,
            ),
        };
        let press = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            if let Some(root) = root.upgrade() {
                root.update(cx, act);
            }
        };
        look::hit(id, name, icon, press, palette).into_any_element()
    })
}
