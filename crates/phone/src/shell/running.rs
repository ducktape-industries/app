//! A program on top of the stack: its view fills the screen inside the safe
//! area, and the shell draws nothing over it. The shell's `←` and `···`
//! stand in the title row the view marks (view-wire, level 94), and a view
//! that marks none is drawn under a row of the shell's with its name.
//!
//! The view is laid out at the screen's width whatever its manifest's
//! `min_width` (the narrowest pointer window): never widened, scrolled or
//! zoomed for it (the seat sends it the body as it is under touch).

use super::look::{self, Palette, Spoken as _};
use super::{Root, home};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::render::{Risen, RowEnd, RowEnds};
use ducktape_host::runtime::{Network, RailRow, Seat};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, KeyContext, ParentElement as _, Styled as _, WeakEntity, Window, div, px,
};
use std::rc::Rc;

/// What the seat shows: its standin (a load, a failure, a stopped view)
/// over any tree it keeps, else its tree, else the program's opening state,
/// unseen as a load is until it is a wait.
pub fn body(
    seat: Option<&Entity<Seat>>,
    row: Option<&RailRow>,
    palette: Palette,
    cx: &App,
) -> AnyElement {
    let Some(entity) = seat else {
        return opening(None, row, palette, cx);
    };
    let seat = entity.read(cx);
    match (seat.standin(), seat.tree()) {
        (Some(standin), _) => standin.element(entity.clone(), cx),
        (None, Some(tree)) => {
            let mut context = KeyContext::default();
            context.set("ducktape_view", format!("view{}", seat.instance()));
            let drawn = div()
                .id(seat.ax_mark())
                .key_context(context)
                .w_full()
                .flex_1()
                .min_h_0()
                .child(
                    gpui_kit::AnyView::from(tree)
                        .cached(gpui_kit::StyleRefinement::default().size_full()),
                );
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(drawn)
                .children(seat.notice().element(entity.clone(), cx))
                .into_any_element()
        }
        (None, None) => opening(Some(seat), row, palette, cx),
    }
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

fn opening(seat: Option<&Seat>, row: Option<&RailRow>, palette: Palette, cx: &App) -> AnyElement {
    let opens = row.map(|row| home::opening(row, palette, Tongue::of(cx)));
    div()
        .id("on-its-way")
        .size_full()
        .children(opens.map(|opens| Seat::once_it_is_a_wait(seat, opens)))
        .into_any_element()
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
                t.says("Back", "뒤로"),
                "icons/arrow-left.svg",
                Root::back,
            ),
            RowEnd::More => (
                "title-row/more",
                t.says("More", "더 보기"),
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
