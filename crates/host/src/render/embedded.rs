//! A frame (`wire::Node::Embed`): the seat its tree's seat holds for it, told its box and whether it shows;
//! its view, or how far that has come, or why it stopped (`Seated`); or a card where no view opens its link.
//! What a page frames goes with it as it moves beside another.
use super::*;
use crate::runtime::{Framed, Standin, Stop};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use view_wire::methods::FrameLayout;

#[derive(Clone, Debug, PartialEq)]
pub struct FramePlaced {
    pub path: AuthoredPath,
    pub body: (f32, f32),
    pub visible: bool,
}

impl EventEmitter<FramePlaced> for ViewTree {}

impl EventEmitter<crate::runtime::Reveal> for ViewTree {}

#[derive(Default)]
pub(super) struct Frames {
    shown: HashMap<AuthoredPath, Framed>,
    told: HashMap<AuthoredPath, ((f32, f32), bool)>,
    drawn: HashMap<AuthoredPath, Weak<Drawn>>,
    focus: HashMap<AuthoredPath, FocusHandle>,
    seated: HashMap<AuthoredPath, Entity<crate::session::Derived<Seated>>>,
    of_the_page: Option<AuthoredPath>,
    lent: Option<Lent>,
    _seats: Vec<Subscription>,
}

/// The frames the page beside the one on top draws, by their paths in the tree that lends them: a
/// seat is drawn in one tree at a time, and that tree alone says where it stands and whether it shows.
struct Lent {
    to: Entity<ViewTree>,
    around_the_page: AuthoredPath,
    frames: HashSet<AuthoredPath>,
    _placed: Subscription,
}

impl Lent {
    fn in_the_page(&self, path: &AuthoredPath) -> AuthoredPath {
        path[self.around_the_page.len()..].to_vec()
    }
}

/// What a frame draws of its seat: its view's tree and whether that fills the frame, the load it
/// waits on, or why its view stopped.
#[derive(Clone, Default, PartialEq)]
struct Seated {
    tree: Option<Entity<ViewTree>>,
    fills: bool,
    loads: Option<Standin>,
    stop: Option<Stop>,
}

/// Held by the owner whose drawing a frame is in.
pub(super) struct Drawn;

impl Frames {
    pub(super) fn of_the_page(page: AuthoredPath) -> Self {
        Self {
            of_the_page: Some(page),
            ..Default::default()
        }
    }

    fn is_lent(&self, path: &AuthoredPath) -> bool {
        (self.lent.as_ref()).is_some_and(|lent| lent.frames.contains(path))
    }

    fn is_drawn(&self, path: &AuthoredPath) -> bool {
        (self.drawn.get(path)).is_some_and(|drawn| drawn.strong_count() > 0)
    }

    fn is_left_unseen(&self, path: &AuthoredPath) -> bool {
        !self.is_drawn(path) & !self.is_lent(path)
    }
}

impl ViewTree {
    pub fn set_frames(&mut self, shown: HashMap<AuthoredPath, Framed>, cx: &mut Context<Self>) {
        let was = std::mem::take(&mut self.frames.shown);
        let mut moved: Vec<AuthoredPath> = (was.keys().chain(shown.keys()))
            .filter(|path| was.get(*path) != shown.get(*path))
            .cloned()
            .collect();
        let frames = &mut self.frames;
        frames
            .told
            .retain(|path, _| was.get(path) == shown.get(path));
        frames.focus.retain(|path, _| shown.contains_key(path));
        frames.drawn.retain(|path, _| shown.contains_key(path));
        let seated: HashMap<AuthoredPath, _> = (shown.iter())
            .filter_map(|(path, framed)| match framed {
                Framed::Seated(seat) => {
                    let read = seat.clone();
                    let drawn = cx.new(|cx| {
                        crate::session::Derived::new(
                            move |reads| {
                                let seat = reads.read(&read);
                                Seated {
                                    tree: seat.tree_in_its_frame(),
                                    fills: seat.fills_its_body(),
                                    loads: seat.loads_in_its_frame().cloned(),
                                    stop: seat.stop_in_its_frame(),
                                }
                            },
                            cx,
                        )
                    });
                    Some((path.clone(), drawn))
                }
                Framed::Card(_) | Framed::Asleep => None,
            })
            .collect();
        let reseated = |(path, now): &(&AuthoredPath, &Entity<crate::session::Derived<Seated>>)| {
            let was = frames.seated.get(*path).map(|was| was.read(cx).get());
            was != Some(now.read(cx).get())
        };
        moved.extend((seated.iter().filter(reseated)).map(|(path, _)| path.clone()));
        frames._seats = (seated.iter())
            .map(|(path, drawn)| {
                let path = path.clone();
                cx.observe(drawn, move |tree, _, cx| tree.touch(&path, cx))
            })
            .collect();
        frames.seated = seated;
        frames.shown = shown;
        self.touch_all(&moved, cx);
        let moves_a_lent_one = moved.iter().any(|path| self.frames.is_lent(path));
        if moves_a_lent_one {
            self.hand_the_lent_ones_on(cx);
        }
    }

    pub(super) fn frames_go_with_the_page_beside(&mut self, cx: &mut Context<Self>) {
        let beside = self.page_beside(cx).map(|(page, _)| page);
        let holds_them = self.frames.lent.as_ref().map(|lent| &lent.to);
        if holds_them == beside.as_ref() {
            return;
        }
        let lent = beside.map(|page| self.lends_its_frames(page, cx));
        let was = std::mem::replace(&mut self.frames.lent, lent);
        self.hand_the_lent_ones_on(cx);
        if let Some(was) = &was {
            was.to
                .update(cx, |page, cx| page.set_frames(HashMap::new(), cx));
        }
        let paths = |lent: Option<&Lent>| lent.map(|lent| lent.frames.clone()).unwrap_or_default();
        let (was, now) = (paths(was.as_ref()), paths(self.frames.lent.as_ref()));
        let moved: Vec<AuthoredPath> = was.symmetric_difference(&now).cloned().collect();
        self.touch_all(&moved, cx);
    }

    fn lends_its_frames(&self, to: Entity<ViewTree>, cx: &mut Context<Self>) -> Lent {
        let page = to.read(cx).frames.of_the_page.clone();
        let on_top = self.page.as_ref().map(|(path, _)| path);
        let stands_in = |path: &AuthoredPath, page: Option<&AuthoredPath>| {
            page.is_some_and(|page| path.starts_with(page))
        };
        let goes = |path: &AuthoredPath| stands_in(path, page.as_ref()) & !stands_in(path, on_top);
        let frames: HashSet<AuthoredPath> = (self.frames.shown.keys())
            .filter(|path| goes(path))
            .cloned()
            .collect();
        let mut around_the_page = page.unwrap_or_default();
        around_the_page.pop();
        let placed = cx.subscribe(&to, |tree, _, placed: &FramePlaced, cx| {
            tree.lent_frame_placed(placed, cx)
        });
        Lent {
            to,
            around_the_page,
            frames,
            _placed: placed,
        }
    }

    fn hand_the_lent_ones_on(&self, cx: &mut Context<Self>) {
        let Some(lent) = &self.frames.lent else {
            return;
        };
        let framed: Vec<(AuthoredPath, Framed)> = (lent.frames.iter())
            .filter_map(|path| Some((lent.in_the_page(path), self.frames.shown.get(path)?.clone())))
            .collect();
        let focus: Vec<(AuthoredPath, FocusHandle)> = (lent.frames.iter())
            .filter_map(|path| Some((lent.in_the_page(path), self.frames.focus.get(path)?.clone())))
            .collect();
        lent.to.update(cx, |page, cx| {
            let mut shown = page.frames.shown.clone();
            shown.extend(framed);
            page.set_frames(shown, cx);
            page.frames.focus.extend(focus);
        });
    }

    fn lent_frame_placed(&mut self, placed: &FramePlaced, cx: &mut Context<Self>) {
        let Some(lent) = &self.frames.lent else {
            return;
        };
        let path = [lent.around_the_page.as_slice(), placed.path.as_slice()].concat();
        if self.frames.shown.contains_key(&path) {
            self.frame_placed(path, placed.body, placed.visible, cx);
        }
    }

    fn frame_placed(
        &mut self,
        path: AuthoredPath,
        body: (f32, f32),
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        let told = (self.frames.told).insert(path.clone(), (body, visible));
        if told != Some((body, visible)) {
            cx.emit(FramePlaced {
                path,
                body,
                visible,
            });
        }
    }

    pub(super) fn a_page_beside_holds_no_keys(&self, window: &mut Window, cx: &mut App) {
        let is_beside = self.frames.of_the_page.is_some();
        let mut held = self.frames.focus.values();
        let holds_the_keys = is_beside && held.any(|focus| focus.contains_focused(window, cx));
        if holds_the_keys {
            window.blur(cx);
        }
    }

    pub(super) fn frame_with_the_keys(
        &self,
        around: &AuthoredPath,
        window: &Window,
        cx: &App,
    ) -> Option<&AuthoredPath> {
        let mut frames = (self.frames.focus.iter()).filter(|(path, _)| path.starts_with(around));
        let (path, _) = frames.find(|(_, focus)| focus.contains_focused(window, cx))?;
        Some(path)
    }

    pub(crate) fn has_a_part_marked_busy(&self) -> bool {
        self.index.has_a_busy_part()
    }

    /// Each node that frames a program, by its path.
    pub(crate) fn embeds(&self) -> Vec<(AuthoredPath, &wire::Node)> {
        let framed = self.index.all(&self.tree, index::Kind::Embed).into_iter();
        let framed = framed.filter_map(|at| {
            let node = self.tree.node_at(&at.at)?;
            Some((at.path, node))
        });
        framed.collect()
    }

    pub(crate) fn covers_frame(&self, frame: &AuthoredPath) -> bool {
        self.index.covers_frame(&self.tree, frame)
    }

    pub(super) fn frames_drawing(&mut self, cx: &mut Context<Self>) {
        if self.frames.told.is_empty() {
            return;
        }
        let tree = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| tree.frames_left_unseen(cx));
        });
    }

    fn frames_left_unseen(&mut self, cx: &mut Context<Self>) {
        let unseen: Vec<(AuthoredPath, (f32, f32))> = (self.frames.told.iter())
            .filter(|(path, (_, visible))| *visible && self.frames.is_left_unseen(path))
            .map(|(path, (body, _))| (path.clone(), *body))
            .collect();
        for (path, body) in unseen {
            self.frame_placed(path, body, false, cx);
        }
    }

    fn drawn_frames(&self, cx: &gpui_kit::App) -> Vec<(AuthoredPath, Entity<ViewTree>)> {
        (self.frames.seated.iter())
            .filter(|(path, _)| self.frames.is_drawn(path))
            .filter_map(|(path, drawn)| Some((path.clone(), drawn.read(cx).get().tree.clone()?)))
            .collect()
    }

    pub(super) fn drawn_frame_trees(&self, cx: &gpui_kit::App) -> Vec<Entity<ViewTree>> {
        (self.drawn_frames(cx).into_iter())
            .map(|(_, tree)| tree)
            .collect()
    }

    /// What a frame that shares the layer this tree now draws in is lent. None where it has no layer.
    fn lends(&self) -> Option<super::deferred::Lent> {
        let body = (self.lent.as_ref()).map_or(&self.supplies.body, |lent| &lent.body);
        Some(super::deferred::Lent {
            portal: self.portal.clone()?,
            mask: self.mask(),
            body: body.clone(),
            screen: self.screen.clone(),
            under_the_bar: self.under_the_bar(),
            home_bar: self.home_bar(),
        })
    }

    /// Has the frames that share this tree's layer, which its drawing empties, place there again what
    /// they placed. One that is lent something else by now is drawn whole.
    pub(super) fn frames_place_again(&self, cx: &mut Context<Self>) {
        let lends = self.lends();
        for frame in self.drawn_frame_trees(cx) {
            frame.update(cx, |frame, cx| {
                if frame.lent.is_none() {
                    return;
                }
                if frame.lent != lends {
                    cx.notify();
                    return;
                }
                frame.touch_owners(cx, |owned| owned.placed_in_an_outer_layer);
                frame.frames_place_again(cx);
            });
        }
    }

    fn frame_drawn(&mut self, path: &AuthoredPath) {
        let drawn = Rc::new(Drawn);
        self.frames
            .drawn
            .insert(path.clone(), Rc::downgrade(&drawn));
        self.owned().frames.push(drawn);
    }

    pub(super) fn embedded(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Embed {
            id,
            link,
            style,
            flows,
            fits,
            body: is_a_part,
            shares_layer,
            ..
        } = node
        else {
            unreachable!()
        };
        let path = self.authored_path.clone();
        let mut style = (*self.style(*style)).clone();
        if *flows {
            in_its_page(&mut style);
        }
        let cap = style.max_size.height;
        if self.frames.is_lent(&path) {
            return div()
                .id(native_id(id))
                .refine_style(&style)
                .into_any_element();
        }
        let seat = match self.frames.shown.get(&path).cloned() {
            Some(Framed::Seated(seat)) => seat,
            Some(Framed::Asleep) => {
                self.frame_drawn(&path);
                let layout = FrameLayout::of(*flows, *fits);
                let wait = self.motions.wait.as_ref().filter(|_| *is_a_part);
                let comes = wait.map(|wait| Standin::before_its_frame_wakes(layout, wait, cx));
                let asleep = div().id(native_id(id)).relative().refine_style(&style);
                return asleep
                    .child(frame_body(*flows).children(comes))
                    .child(self.measure(path, cap, false, cx))
                    .into_any_element();
            }
            Some(Framed::Card(_)) => {
                return web::link_card(id, link, self.author_of(&native_id(id)), cx);
            }
            None => {
                return div()
                    .id(native_id(id))
                    .refine_style(&style)
                    .into_any_element();
            }
        };
        self.frame_drawn(&path);
        let Seated {
            tree,
            fills,
            loads,
            stop,
        } = (self.frames.seated.get(&path))
            .map(|drawn| drawn.read(cx).get().clone())
            .unwrap_or_default();
        let layout = FrameLayout::of(*flows, *fits);
        let loads = loads.map(|loads| loads.in_its_frame(layout, seat.read(cx), cx));
        let stop = stop.map(|stop| stop.element(seat.clone(), cx));
        if fills {
            style.size.height = cap;
        }
        let focus = (self.frames.focus.entry(path.clone()))
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let pressed = focus.clone();
        let left = focus.clone();
        let frame_tree = tree.as_ref().map(|tree| tree.entity_id());
        let lent = shares_layer.then(|| self.lends()).flatten();
        let frame = div().id(native_id(id)).relative().refine_style(&style);
        let viewport = (!flows).then(|| {
            self.scrolls
                .entry(path.clone())
                .or_insert_with(|| super::layout::Scroller {
                    stays: Default::default(),
                    handle: ScrollHandle::default(),
                    axis: gpui_base::ScrollbarAxis::Both,
                })
                .handle
                .clone()
        });
        self.stand_scroller_again(&path);
        let frame = frame.when_some(viewport.as_ref(), |frame, handle| {
            frame
                .overflow_x_scroll()
                .overflow_y_scroll()
                .track_scroll(handle)
        });
        let measure = self.measure(path.clone(), cap, viewport.is_some(), cx);
        let body = frame_body(*flows);
        let framed = tree.map(gpui_kit::AnyView::from);
        let framed = framed.map(|tree| match lent {
            Some(_) => tree.into_any_element(),
            None => tree.retained().into_any_element(),
        });
        frame
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, super::ripple::takes_presses(cx))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !pressed.contains_focused(window, cx) {
                    window.focus(&pressed, cx);
                }
            })
            .on_mouse_down_out(move |event, window, cx| {
                let its_own = frame_tree.is_some_and(|tree| {
                    super::pointer::presses_in(tree, event.position, window, cx)
                });
                if left.contains_focused(window, cx) && !its_own {
                    window.blur(cx);
                }
            })
            .child(super::deferred::Lending(
                body.children(framed)
                    .children(loads)
                    .children(stop)
                    .into_any_element(),
                lent,
            ))
            .when(self.follows.contains_key(&path), |frame| {
                frame.child(super::layout::over_padding(
                    &style.padding,
                    self.keeps_end(&path, cx),
                ))
            })
            .child(super::layout::over_padding(&style.padding, measure))
            .into_any_element()
    }

    fn measure(
        &self,
        path: AuthoredPath,
        cap: Option<gpui_kit::Length>,
        scrolls: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                let mask = window.content_mask().bounds;
                let visible = match scrolls {
                    true => !mask.is_empty(),
                    false => !mask.intersect(&bounds).is_empty(),
                };
                let viewport = window.viewport_size().height;
                let height = match cap {
                    Some(gpui_kit::Length::Definite(cap)) => cap.to_pixels(
                        gpui_kit::AbsoluteLength::Pixels(viewport),
                        window.rem_size(),
                    ),
                    _ => viewport,
                };
                let body = (f32::from(bounds.size.width), f32::from(height));
                let _ = weak.update(cx, |this, cx| {
                    this.frame_placed(path.clone(), body, visible, cx)
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

fn in_its_page(style: &mut gpui_kit::StyleRefinement) {
    style.size.height = None;
    style.min_size.height = None;
    style.max_size.height = None;
    style.flex_grow = None;
    style.flex_shrink = Some(0.);
    style.flex_basis = None;
}

fn frame_body(flows: bool) -> Div {
    let body = match flows {
        true => div().w_full(),
        false => div().size_full(),
    };
    body.min_h(px(1.))
}
