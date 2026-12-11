//! A frame (`wire::Node::Embed`): the seat its tree's seat holds for it, drawn in its box and
//! told the body it lays out in and whether it shows; a card where no view opens its link, and an
//! empty box of its last height while it is out of sight and its seat let go.
use super::*;
use crate::runtime::Framed;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct FramePlaced {
    pub path: AuthoredPath,
    pub body: (f32, f32),
    pub visible: bool,
    pub height: f32,
}

impl EventEmitter<FramePlaced> for ViewTree {}

/// What a tree asks of the scroller above its root, which it doesn't hold.
#[derive(Clone, Debug, PartialEq)]
pub enum RevealAbove {
    /// The least move that shows this row.
    Row(Bounds<Pixels>),
    /// The scroller's end, which it then follows.
    End,
}

impl EventEmitter<RevealAbove> for ViewTree {}

#[derive(Default)]
pub(super) struct Frames {
    shown: HashMap<AuthoredPath, Framed>,
    told: HashMap<AuthoredPath, ((f32, f32), bool, f32)>,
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
                Framed::Card(_) | Framed::Asleep(_) => None,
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
        let unseen: Vec<(AuthoredPath, (f32, f32), f32)> = (self.frames.told.iter())
            .filter(|(path, (_, visible, _))| *visible && !drawn.contains(*path))
            .map(|(path, (body, _, height))| (path.clone(), *body, *height))
            .collect();
        for (path, body, height) in unseen {
            self.frames.told.insert(path.clone(), (body, false, height));
            cx.emit(FramePlaced {
                path,
                body,
                visible: false,
                height,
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
            Some(Framed::Asleep(height)) => {
                self.frames.drawn.insert(path.clone());
                let asleep = div()
                    .id(native_id(id))
                    .relative()
                    .min_h(px(1.))
                    .refine_style(&style);
                let asleep = match height {
                    Some(height) => asleep.h(px(height.max(1.))),
                    None => asleep,
                };
                return asleep.child(self.measure(path, cap, cx)).into_any_element();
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
        let measure = self.measure(path, cap, cx);
        let pressed = focus.clone();
        let left = focus.clone();
        let frame = div()
            .id(native_id(id))
            .relative()
            .min_h(px(1.))
            .refine_style(&style);
        let frame = if *flows {
            frame
        } else {
            frame.overflow_x_scroll().overflow_y_scroll()
        };
        let body = if *flows {
            div().w_full()
        } else {
            div().size_full()
        };
        frame
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !pressed.contains_focused(window, cx) {
                    window.focus(&pressed, cx);
                }
            })
            .on_mouse_down_out(move |_, window, cx| {
                if left.contains_focused(window, cx) {
                    window.blur(cx);
                }
            })
            .children(tree.map(|tree| body.child(gpui_kit::AnyView::from(tree))))
            .child(measure)
            .into_any_element()
    }

    fn measure(
        &self,
        path: AuthoredPath,
        cap: Option<gpui_kit::Length>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                let visible = window.content_mask().bounds.intersects(&bounds);
                let viewport = window.viewport_size().height;
                let height = match cap {
                    Some(gpui_kit::Length::Definite(cap)) => cap.to_pixels(
                        gpui_kit::AbsoluteLength::Pixels(viewport),
                        window.rem_size(),
                    ),
                    _ => viewport,
                };
                let body = (f32::from(bounds.size.width), f32::from(height));
                let drawn = f32::from(bounds.size.height);
                let _ = weak.update(cx, |this, cx| {
                    let told = (this.frames.told).insert(path.clone(), (body, visible, drawn));
                    let moved =
                        told.map(|(body, visible, _)| (body, visible)) != Some((body, visible));
                    if moved {
                        cx.emit(FramePlaced {
                            path,
                            body,
                            visible,
                            height: drawn,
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
