//! A frame (`wire::Node::Embed`): the seat its tree's seat holds for it, drawn in its box and
//! told the body it lays out in and whether it shows; a card where no view opens its link.
use super::*;
use crate::runtime::Framed;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct FramePlaced {
    pub path: AuthoredPath,
    pub body: (f32, f32),
    pub visible: bool,
}

impl EventEmitter<FramePlaced> for ViewTree {}

#[derive(Default)]
pub(super) struct Frames {
    shown: HashMap<AuthoredPath, Framed>,
    told: HashMap<AuthoredPath, ((f32, f32), bool)>,
    drawn: HashSet<AuthoredPath>,
    focus: HashMap<AuthoredPath, (FocusHandle, Subscription)>,
    _seats: Vec<Subscription>,
}

impl ViewTree {
    pub fn set_frames(&mut self, shown: HashMap<AuthoredPath, Framed>, cx: &mut Context<Self>) {
        let was = std::mem::take(&mut self.frames.shown);
        let frames = &mut self.frames;
        frames
            .told
            .retain(|path, _| was.get(path) == shown.get(path));
        frames.focus.retain(|path, _| shown.contains_key(path));
        frames.drawn.retain(|path| shown.contains_key(path));
        frames._seats = (shown.values())
            .filter_map(|framed| match framed {
                Framed::Seated(seat) => Some(cx.observe(seat, |_, _, cx| cx.notify())),
                Framed::Card(_) => None,
            })
            .collect();
        frames.shown = shown;
        cx.notify();
    }

    pub fn fills_its_body(&self) -> bool {
        let Some(style) = self.root.style() else {
            return false;
        };
        let height = self.styles[style].size.height;
        matches!(
            height,
            Some(gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Fraction(fraction)))
                if fraction >= 1.
        )
    }

    pub(super) fn keys_go_to_a_frame(&self, window: &Window, cx: &App) -> bool {
        (self.frames.focus.values()).any(|(focus, _)| focus.contains_focused(window, cx))
    }

    pub(super) fn frames_drawing(&mut self, cx: &mut Context<Self>) {
        self.frames.drawn.clear();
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

    pub(super) fn embedded(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::Embed { id, link, style } = node else {
            unreachable!()
        };
        let path = self.authored_path.clone();
        let mut style = (*self.style(*style)).clone();
        let seat = match self.frames.shown.get(&path).cloned() {
            Some(Framed::Seated(seat)) => seat,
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
        let tree = seat.read(cx).tree();
        let fills = tree
            .as_ref()
            .is_some_and(|tree| tree.read(cx).fills_its_body());
        let cap = style.max_size.height;
        if fills {
            style.size.height = cap;
        }
        if !self.frames.focus.contains_key(&path) {
            let handle = cx.focus_handle();
            let entered = cx.on_focus_in(&handle, window, |tree, _, cx| tree.lift(None, cx));
            self.frames.focus.insert(path.clone(), (handle, entered));
        }
        let focus = self.frames.focus[&path].0.clone();
        let weak = cx.entity().downgrade();
        let measure = canvas(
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
                let _ = weak.update(cx, |this, cx| {
                    let told = this.frames.told.insert(path.clone(), (body, visible));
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
        .inset_0();
        let pressed = focus.clone();
        let left = focus.clone();
        div()
            .id(native_id(id))
            .relative()
            .refine_style(&style)
            .min_h(px(1.))
            .overflow_y_scroll()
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
            .children(tree.map(gpui_kit::AnyView::from))
            .child(measure)
            .into_any_element()
    }
}
