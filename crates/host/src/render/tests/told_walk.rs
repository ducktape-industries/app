//! What a window tells of itself to a screen reader as parts of it are drawn alone: a tree the OS's
//! adapter takes, whatever left, came back or changed its size in the same draw. The test window hands
//! each telling to `accesskit_consumer`, which every adapter keeps its tree by and which stops the app
//! at one that is no tree.

use super::gpui_reuse::{Piece, boxed, change_at_once, column, open, piece, sized};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyView, App, Entity, ListAlignment, ListState, Role, TestAppContext, Window, deferred, div, px,
};
use rand::Rng;
use rand::rngs::StdRng;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ROWS: usize = 12;

/// A box as high as it is told to be, that holds so many buttons, each a view of its own.
struct Holder {
    high: Rc<Cell<f32>>,
    holds: Rc<Cell<usize>>,
    view: Entity<Piece>,
}

impl Holder {
    fn new(name: &'static str, role: Role, nth: usize, cx: &mut TestAppContext) -> Self {
        let high = Rc::new(Cell::new(20.));
        let holds = Rc::new(Cell::new(nth % 4));
        let buttons: [_; 4] = std::array::from_fn(|at| {
            piece(cx, move |_, _| {
                let mark = boxed(4., 4.).id("mark").role(Role::Image);
                boxed(10., 10.).id(at).role(Role::Button).child(mark)
            })
        });
        let (tall, has) = (high.clone(), holds.clone());
        let view = piece(cx, move |_, _| {
            let held = buttons[..has.get()].iter();
            let row = boxed(150., tall.get()).id((name, nth)).role(role).flex();
            row.children(held.map(|button| button.clone().retained()))
        });
        Self { high, holds, view }
    }

    fn changes(&self, rng: &mut StdRng) -> Entity<Piece> {
        match rng.gen_bool(0.5) {
            true => self.high.set([10., 20., 35., 60.][rng.gen_range(0..4)]),
            false => self.holds.set(rng.gen_range(0..=4)),
        }
        self.view.clone()
    }
}

struct Pane {
    order: Rc<RefCell<Vec<usize>>>,
    state: ListState,
    list: Entity<Piece>,
    over: Holder,
    under: Holder,
    view: Entity<Piece>,
}

impl Pane {
    fn new(nth: usize, rows: &[Holder], order: Vec<usize>, cx: &mut TestAppContext) -> Self {
        let alignment = [ListAlignment::Bottom, ListAlignment::Top][nth % 2];
        let state = ListState::new(order.len(), alignment, px(0.));
        let order = Rc::new(RefCell::new(order));
        let views: Rc<Vec<_>> = Rc::new(rows.iter().map(|row| row.view.clone()).collect());
        let (shown, stands) = (state.clone(), order.clone());
        let list = piece(cx, move |_, _| {
            let (views, stands) = (views.clone(), stands.clone());
            let row = move |at: usize, _: &mut Window, _: &mut App| {
                let row = stands.borrow()[at];
                views[row].clone().retained().into_any_element()
            };
            let list = gpui_kit::list(shown.clone(), row).size_full();
            div().id("list").role(Role::List).size_full().child(list)
        });
        let over = Holder::new("over", Role::Banner, nth, cx);
        let under = Holder::new("under", Role::Form, nth + 1, cx);
        let held = (over.view.clone(), list.clone(), under.view.clone());
        let view = piece(cx, move |_, _| {
            let filled = div().flex_1().w_full().min_h_0().style().clone();
            let list = AnyView::from(held.1.clone()).cached(filled);
            let pane = column().size_full().child(held.0.clone().retained());
            pane.child(list).child(held.2.clone().retained())
        });
        Self {
            order,
            state,
            list,
            over,
            under,
            view,
        }
    }
}

struct Walk {
    rows: Vec<Holder>,
    panes: [Pane; 2],
    menu: Holder,
    has_menu: Rc<Cell<bool>>,
    root: Entity<Piece>,
    page: Entity<Piece>,
}

impl Walk {
    fn new(cx: &mut TestAppContext) -> Self {
        let row = |nth| Holder::new("row", Role::ListItem, nth, cx);
        let rows: Vec<_> = (0..ROWS).map(row).collect();
        let panes = [
            Pane::new(0, &rows, vec![0, 1, 2, 3], cx),
            Pane::new(1, &rows, vec![4, 5, 6], cx),
        ];
        let menu = Holder::new("menu", Role::Menu, 2, cx);
        let has_menu = Rc::new(Cell::new(false));
        let held = (
            panes.each_ref().map(|pane| pane.view.clone()),
            menu.view.clone(),
        );
        let has = has_menu.clone();
        let page = piece(cx, move |_, _| {
            let panes = held.0.iter().map(|pane| {
                let sized = sized(160., 110.);
                AnyView::from(pane.clone()).cached(sized)
            });
            let menu = has.get().then(|| deferred(held.1.clone().retained()));
            div().flex().children(panes).children(menu)
        });
        let held = page.clone();
        let root = piece(cx, move |_, _| div().child(held.clone().retained()));
        Self {
            rows,
            panes,
            menu,
            has_menu,
            root,
            page,
        }
    }

    /// The first row that no list has comes into `pane` at `at`.
    fn comes_in(&self, pane: &Pane, at: usize) -> Vec<Entity<Piece>> {
        let shown = |row: &usize| self.panes.iter().any(|p| p.order.borrow().contains(row));
        let Some(row) = (0..ROWS).find(|row| !shown(row)) else {
            return Vec::new();
        };
        pane.order.borrow_mut().insert(at, row);
        pane.state.splice(at..at, 1);
        vec![pane.list.clone()]
    }

    /// One thing that changes, and the views told of it.
    fn step(&self, rng: &mut StdRng) -> Vec<Entity<Piece>> {
        let pane = &self.panes[rng.gen_range(0..2)];
        let len = pane.order.borrow().len();
        match rng.gen_range(0..14) {
            0 | 1 => {
                let at = match rng.gen_bool(0.6) {
                    true => len,
                    false => rng.gen_range(0..=len),
                };
                self.comes_in(pane, at)
            }
            2 if len > 0 => {
                let at = rng.gen_range(0..len);
                pane.order.borrow_mut().remove(at);
                pane.state.splice(at..at + 1, 0);
                vec![pane.list.clone()]
            }
            3 if len > 0 => {
                let at = rng.gen_range(0..len);
                let row = pane.order.borrow_mut().remove(at);
                pane.state.splice(at..at + 1, 0);
                let other = &self.panes[rng.gen_range(0..2)];
                let to = rng.gen_range(0..=other.order.borrow().len());
                other.order.borrow_mut().insert(to, row);
                other.state.splice(to..to, 1);
                vec![pane.list.clone(), other.list.clone()]
            }
            4 => vec![pane.over.changes(rng)],
            5 | 6 => vec![pane.under.changes(rng)],
            7 => {
                pane.state.scroll_by(px(rng.gen_range(-50. ..50.)));
                vec![pane.list.clone()]
            }
            8 => {
                pane.state.scroll_to_end();
                vec![pane.list.clone()]
            }
            9 => {
                self.has_menu.set(!self.has_menu.get());
                vec![self.page.clone(), self.menu.changes(rng)]
            }
            // A message is typed, or sent: a row comes in as what is under the list gets smaller.
            10 | 11 => {
                let is_typed = pane.under.high.get() > 20.;
                pane.under.high.set(if is_typed { 10. } else { 60. });
                let mut told = vec![pane.under.view.clone()];
                if is_typed {
                    told.extend(self.comes_in(pane, len));
                }
                told
            }
            _ if len > 0 => {
                let row = pane.order.borrow()[rng.gen_range(0..len)];
                vec![self.rows[row].changes(rng)]
            }
            _ => Vec::new(),
        }
    }
}

/// `SEED` runs a walk again. The parts of a draw are drawn in an order that goes by the views' numbers,
/// so the walks begin at different ones.
#[gpui_kit::test(iterations = 60)]
fn what_is_told_of_parts_drawn_alone_is_a_tree(cx: &mut TestAppContext, mut rng: StdRng) {
    let made_before = rng.gen_range(0..8);
    let _before: Vec<_> = (0..made_before).map(|_| piece(cx, |_, _| div())).collect();
    let walk = Walk::new(cx);
    let mut native = open(&walk.root, cx);
    native.update(|window, _| window.simulate_a11y());
    native.run_until_parked();
    for step in 0..60 {
        let steps = rng.gen_range(1..=3);
        let told: Vec<_> = (0..steps).flat_map(|_| walk.step(&mut rng)).collect();
        change_at_once(&told.iter().collect::<Vec<_>>(), &mut native);
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        if step % 7 == 6 {
            let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
            assert!(unlike.is_empty(), "step {step}: {unlike:#?}");
        }
    }
}
