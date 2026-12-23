//! A frame (`wire::Node::Embed`): the seat its tree's seat holds for it, drawn in its box and
//! told the body it lays out in and whether it shows; a card where no view opens its link; and, its
//! box styled by the view alone, always holding a body of the least height that can show.
use super::*;
use crate::runtime::Framed;
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::HashSet;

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
    drawn: HashSet<AuthoredPath>,
    drawn_faded: HashSet<AuthoredPath>,
    focus: HashMap<AuthoredPath, FocusHandle>,
    seated: HashMap<AuthoredPath, Entity<crate::session::Derived<Seated>>>,
    _seats: Vec<Subscription>,
}

type Seated = (Option<Entity<ViewTree>>, bool);

impl ViewTree {
    pub fn set_frames(&mut self, shown: HashMap<AuthoredPath, Framed>, cx: &mut Context<Self>) {
        let was = std::mem::take(&mut self.frames.shown);
        let frames = &mut self.frames;
        frames
            .told
            .retain(|path, _| was.get(path) == shown.get(path));
        frames.focus.retain(|path, _| shown.contains_key(path));
        frames.drawn.retain(|path| shown.contains_key(path));
        frames.drawn_faded.retain(|path| shown.contains_key(path));
        let seated: HashMap<AuthoredPath, _> = (shown.iter())
            .filter_map(|(path, framed)| match framed {
                Framed::Seated(seat) => {
                    let read = seat.clone();
                    let drawn = cx.new(|cx| {
                        crate::session::Derived::new(
                            move |reads| {
                                let seat = reads.read(&read);
                                (seat.tree(), seat.fills_its_body())
                            },
                            cx,
                        )
                    });
                    Some((path.clone(), drawn))
                }
                Framed::Card(_) | Framed::Asleep => None,
            })
            .collect();
        frames._seats = (seated.values())
            .map(|drawn| cx.observe(drawn, |_, _, cx| cx.notify()))
            .collect();
        frames.seated = seated;
        frames.shown = shown;
        cx.notify();
    }

    pub(super) fn frames_drawing(&mut self, cx: &mut Context<Self>) {
        self.frames.drawn.clear();
        self.frames.drawn_faded.clear();
        if self.frames.told.is_empty() {
            return;
        }
        let tree = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = tree.update(cx, |tree, cx| tree.frames_left_unseen(cx));
        });
    }

    fn frames_left_unseen(&mut self, cx: &mut Context<Self>) {
        let drawn = &self.frames.drawn;
        let unseen: Vec<(AuthoredPath, (f32, f32))> = (self.frames.told.iter())
            .filter(|(path, (_, visible))| *visible && !drawn.contains(*path))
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
            .filter(|(path, _)| self.frames.drawn.contains(*path))
            .filter_map(|(path, drawn)| Some((path.clone(), drawn.read(cx).get().0.clone()?)))
            .collect()
    }

    pub(super) fn drawn_frame_trees(&self, cx: &gpui_kit::App) -> Vec<Entity<ViewTree>> {
        (self.drawn_frames(cx).into_iter())
            .map(|(_, tree)| tree)
            .collect()
    }

    pub(super) fn frames_seated(&self, cx: &mut Context<Self>) {
        let lets_fields_float = self.seated && !self.float_blocked;
        for (path, tree) in self.drawn_frames(cx) {
            let floats_inside = lets_fields_float && !self.frames.drawn_faded.contains(&path);
            tree.update(cx, |tree, _| tree.seated = floats_inside);
        }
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
        match self.frames.shown.get(&path).cloned() {
            Some(Framed::Seated(_)) => {}
            Some(Framed::Asleep) => {
                self.frames.drawn.insert(path.clone());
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
        self.frames.drawn.insert(path.clone());
        if self.faded {
            self.frames.drawn_faded.insert(path.clone());
        }
        let (tree, fills) = (self.frames.seated.get(&path))
            .map_or((None, false), |drawn| drawn.read(cx).get().clone());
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
                body: self.lent.as_ref().map_or(self.body, |lent| lent.body),
                screen: self.screen.clone(),
            }),
            _ => None,
        };
        let frame = div().id(native_id(id)).relative().refine_style(&style);
        let viewport = (!flows).then(|| {
            self.scrolls
                .entry(path.clone())
                .or_insert_with(|| super::layout::Scroller {
                    handle: ScrollHandle::default(),
                    axis: gpui_base::ScrollbarAxis::Both,
                })
                .handle
                .clone()
        });
        let frame = frame.when_some(viewport.as_ref(), |frame, handle| {
            frame
                .overflow_x_scroll()
                .overflow_y_scroll()
                .track_scroll(handle)
        });
        let measure = self.measure(path.clone(), cap, viewport.is_some(), cx);
        let body = frame_body(*flows);
        let frame = frame
            .track_focus(&focus)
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
                body.children(tree.map(gpui_kit::AnyView::from))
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
            .into_any_element();
        match viewport {
            Some(handle) => deferred::ScrollPage(frame, handle).into_any_element(),
            None => frame,
        }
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
