//! A frame (`wire::Node::Embed`): the seat its tree's seat holds for it, drawn in its box and told
//! the body it lays out in and whether it shows; its view, or how far that has come, or why it
//! stopped (`Seated`), or a card where no view opens its link.
use super::*;
use crate::runtime::{Framed, Standin, Stop};
use gpui_kit::prelude::FluentBuilder as _;
use std::rc::{Rc, Weak};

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
    _seats: Vec<Subscription>,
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
    fn is_drawn(&self, path: &AuthoredPath) -> bool {
        (self.drawn.get(path)).is_some_and(|drawn| drawn.strong_count() > 0)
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
            .filter(|(path, (_, visible))| *visible && !self.frames.is_drawn(path))
            .map(|(path, (body, _))| (path.clone(), *body))
            .collect();
        for (path, body) in unseen {
            self.frames.told.insert(path.clone(), (body, false));
            cx.emit(FramePlaced {
                path,
                body,
                visible: false,
            });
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
        let seat = match self.frames.shown.get(&path).cloned() {
            Some(Framed::Seated(seat)) => seat,
            Some(Framed::Asleep) => {
                self.frame_drawn(&path);
                let asleep = div().id(native_id(id)).relative().refine_style(&style);
                return asleep
                    .child(frame_body(*flows))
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
        let loads = loads.map(|loads| loads.in_its_frame(seat.read(cx), cx));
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
        let lent = match (*shares_layer, self.portal.clone()) {
            (true, Some(portal)) => Some(super::deferred::Lent {
                portal,
                mask: self.mask(),
                body: self
                    .lent
                    .as_ref()
                    .map_or(self.supplies.body, |lent| lent.body),
                screen: self.screen.clone(),
                under_the_bar: self.under_the_bar(),
                home_bar: self.home_bar(),
            }),
            _ => None,
        };
        self.owned().placed_in_an_outer_layer |= lent.is_some();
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
                    let told = (this.frames.told).insert(path.clone(), (body, visible));
                    if told != Some((body, visible)) {
                        cx.emit(FramePlaced {
                            path,
                            body,
                            visible,
                        });
                    }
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
