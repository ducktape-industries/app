//! Text and RichText nodes. A RichText paragraph is wrapped in
//! `RichParagraph`, which registers it with gpui-base's cross-paragraph text
//! selection so a drag selects in reading order and copy yields the source
//! text; `DRAG_CLIP` keeps a drag inside the clip it began in.
use super::*;
use crate::render::native_id;

mod aux_words;
mod light;
pub(super) mod links;

pub(super) use light::Lighting;

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "what a view sends has whatever size it was given"
)]
mod tests;

thread_local! {
    static DRAG_CLIP: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
    static SETTLING: std::cell::Cell<Option<gpui_kit::WindowId>> = const { std::cell::Cell::new(None) };
}

const DRAG_THRESHOLD: f64 = 2.;

pub(super) fn dragged_over_words(
    down: Point<Pixels>,
    up: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(took) = super::pointer::took(window, cx) {
        return took;
    }
    (up - down).magnitude() > DRAG_THRESHOLD
        && !gpui_kit::base::TextSelection::selected_text(window, cx).is_empty()
}

/// On a phone each tap on what a press opens is a press of it, however fast it follows the last one:
/// no double tap on the words in it, which a finger held on them selects.
pub(super) fn pressed_again(press: &MouseDownEvent, _: &mut Window, cx: &mut App) {
    if press.click_count > 1 {
        gpui_kit::base::GlobalState::suppress_text_selection(cx);
    }
}

pub(super) fn joins_drag(drag: Option<Bounds<Pixels>>, clip: Bounds<Pixels>) -> bool {
    drag.is_none_or(|drag| drag == clip)
}

fn refresh_on_change(
    handle: &gpui_kit::base::TextSelectionHandle,
    window: &Window,
    cx: &mut App,
) -> Subscription {
    let window = window.window_handle();
    let mut shown = None;
    handle.subscribe(
        move |event, cx| {
            if let gpui_kit::base::TextSelectionEvent::SelectionChanged(snapshot) = event
                && *snapshot != shown
            {
                shown = *snapshot;
                _ = window.update(cx, |_, window, _| window.refresh());
            }
        },
        cx,
    )
}

pub(super) struct RichSelection {
    pub(super) handle: gpui_kit::base::TextSelectionHandle,
    pub(super) _refresh: Subscription,
}

pub(super) struct RichParagraph {
    pub(super) id: ElementId,
    pub(super) content: AnyElement,
    pub(super) text: SharedString,
    pub(super) layout: TextLayout,
    pub(super) active_handle:
        std::rc::Rc<std::cell::RefCell<Option<gpui_kit::base::TextSelectionHandle>>>,
    pub(super) selection: std::rc::Rc<std::cell::RefCell<Option<std::ops::Range<usize>>>>,
    pub(super) order: super::boundary::Order,
    pub(super) participant: Option<u64>,
    pub(super) tip_spans: Vec<std::ops::Range<usize>>,
}

impl Element for RichParagraph {
    type RequestLayoutState = ();
    type PrepaintState = (gpui_kit::Hitbox, Bounds<Pixels>);
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    /// What the pointer's router selects in it goes by its hitbox and its lines, and by its box what
    /// a selection of its own does.
    fn shows(&self) -> gpui_kit::Shows {
        match self.participant {
            Some(_) => gpui_kit::Shows::Nothing,
            None => gpui_kit::Shows::Box,
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.content.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.content.prepaint(window, cx);
        let clip = window.clipped_by();
        self.participant = super::pointer::register(
            &self.id,
            &self.order,
            &hitbox,
            &self.text,
            &self.layout,
            window,
            cx,
        );
        if self.participant.is_some() {
            return (hitbox, clip);
        }
        let tips = std::mem::take(&mut self.tip_spans);
        let beside_them = super::pointer::Holds::Beside(self.layout.clone(), tips);
        window.with_global_id(self.id.clone(), |_, window| {
            super::pointer::holds_long_press(&hitbox, beside_them, window, cx)
        });
        let joins = joins_drag(DRAG_CLIP.get(), clip);
        let text = self.text.clone();
        let layout_bounds = self.layout.bounds();
        let active = self.active_handle.clone();
        let order = self.order.now();
        let registration = || {
            gpui_kit::base::TextSelectionRegistration::new(hitbox.clone(), bounds)
                .with_text_bounds(vec![layout_bounds])
                .with_document_order(order)
        };
        window.with_global_id(self.id.clone(), |id, window| {
            window.with_element_state::<RichSelection, _>(id, |state, window| {
                let state = state.unwrap_or_else(|| {
                    let handle = gpui_kit::base::TextSelectionHandle::new(text.to_string(), cx);
                    let refresh = refresh_on_change(&handle, window, cx);
                    RichSelection {
                        handle,
                        _refresh: refresh,
                    }
                });
                state.handle.set_fallback_copy_text(text.to_string(), cx);
                *active.borrow_mut() = Some(state.handle.clone());
                if joins {
                    let joined = registration().with_rendered_element(&state.handle, window, cx);
                    state.handle.register(joined, window, cx);
                }
                ((), state)
            })
        });
        (hitbox, clip)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        (hitbox, clip): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(participant) = self.participant {
            *self.selection.borrow_mut() = super::pointer::painted(participant, window, cx);
            self.content.paint(window, cx);
            return;
        }
        let (hitbox, clip) = (hitbox.clone(), *clip);
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
            if phase != gpui_kit::DispatchPhase::Capture || event.button != MouseButton::Left {
                return;
            }
            if SETTLING.get() == Some(window.window_handle().window_id()) {
                SETTLING.set(None);
            }
            if hitbox.is_hovered(window) {
                DRAG_CLIP.set(Some(clip));
            }
        });
        window.on_mouse_event(|event: &MouseUpEvent, phase, window, _| {
            if phase == gpui_kit::DispatchPhase::Capture
                && event.button == MouseButton::Left
                && DRAG_CLIP.take().is_some()
            {
                window.refresh();
                SETTLING.set(Some(window.window_handle().window_id()));
            }
        });
        if SETTLING.get() == Some(window.window_handle().window_id()) {
            SETTLING.set(None);
            window.defer(cx, |window, cx| {
                if gpui_kit::base::TextSelection::selected_text(window, cx).is_empty() {
                    gpui_kit::base::TextSelection::clear(window, cx);
                }
            });
        }
        let run = gpui_kit::base::TextSelectionRun::new(
            self.text.clone(),
            self.layout.clone(),
            self.layout.bounds(),
        );
        if let Some(handle) = self.active_handle.borrow().as_ref() {
            let projection = handle.update_runs(&[run], cx);
            *self.selection.borrow_mut() = projection.ranges().first().cloned().flatten();
        }
        self.content.paint(window, cx);
    }
}

fn same_offsets(written: &str, drawn: &str) -> bool {
    written.len() == drawn.len()
        && written
            .char_indices()
            .map(|(at, _)| at)
            .eq(drawn.char_indices().map(|(at, _)| at))
}

fn text_backdrop(
    layout: TextLayout,
    code: Vec<std::ops::Range<usize>>,
    selection: std::rc::Rc<std::cell::RefCell<Option<std::ops::Range<usize>>>>,
    picked: Option<std::ops::Range<usize>>,
) -> impl IntoElement {
    let paint = canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            let selection = selection.borrow();
            let plain = code.is_empty() && selection.is_none() && picked.is_none();
            if plain {
                return;
            }
            let align = window.text_style().text_align;
            window.shows(match align {
                gpui_kit::TextAlign::Left => gpui_kit::Shows::Place,
                _ => gpui_kit::Shows::Box,
            });
            let geometry = gpui_base::text::TextRangeGeometry::new(&layout, align);
            if !code.is_empty() {
                let color = crate::theme::hsla(crate::theme::palette(cx).code);
                let corners = px(design::spacing::XXS as f32);
                let pad = px(design::spacing::HAIR as f32);
                let said = layout.text();
                let words =
                    |range: &std::ops::Range<usize>| geometry.bounds_of_words(&said, range.clone());
                for bounds in code.iter().flat_map(words) {
                    let from = (bounds.left() - pad).max(layout.bounds().left());
                    let to = point(bounds.right() + pad, bounds.bottom());
                    window.paint_quad(gpui_kit::quad(
                        Bounds::from_corners(point(from, bounds.top()), to),
                        corners,
                        color,
                        px(0.),
                        gpui_kit::transparent_black(),
                        gpui_kit::BorderStyle::Solid,
                    ));
                }
            }
            if let Some(range) = selection.as_ref() {
                let color = gpui_kit::base::Theme::global(cx).tokens.colors.selection;
                for bounds in geometry.bounds(range.clone()) {
                    window.paint_quad(fill(bounds, color));
                }
            }
            if let Some(range) = &picked {
                let ring = crate::a11y::ring(crate::a11y::ink(cx));
                for bounds in geometry.bounds(range.clone()) {
                    window.paint_quad(gpui_kit::quad(
                        bounds,
                        px(0.),
                        gpui_kit::transparent_black(),
                        ring.spread_radius,
                        ring.color,
                        gpui_kit::BorderStyle::Solid,
                    ));
                }
            }
        },
    );
    let paint = paint.moving_along().showing(gpui_kit::Shows::Nothing);
    paint.absolute().size_full()
}

impl ViewTree {
    pub(super) fn text(&mut self, node: &wire::Node) -> AnyElement {
        let wire::Node::Text(view_wire::TextNode {
            id,
            style,
            content,
            transform,
        }) = node
        else {
            unreachable!()
        };
        let native_id = id.as_ref().map(native_id).unwrap_or_else(|| {
            let index = self.render_index;
            self.render_index += 1;
            host_id(format!("text-{index}"))
        });
        let shared: SharedString = content.clone().into();
        let drawn: SharedString = match transform {
            Some(view_wire::TextTransform::Uppercase) => content.to_uppercase().into(),
            None => shared.clone(),
        };
        let unselected = self.unselected || (transform.is_some() && !same_offsets(content, &drawn));
        let styled = StyledText::new(drawn);
        let layout = styled.layout().clone();
        let selection_range = std::rc::Rc::new(std::cell::RefCell::new(None));
        let mut element = div().relative();
        *element.style() = Arc::unwrap_or_clone(self.style(*style));
        crate::fonts::refine_fallbacks(element.style());
        let mut element = element.id(native_id.clone());
        element = element.children(self.inks_words(&layout));
        if !unselected {
            element = element.child(text_backdrop(
                layout.clone(),
                Vec::new(),
                selection_range.clone(),
                None,
            ));
        }
        let styled = light::lit(styled, self.light.take());
        let heard = match self.is_heard(node) {
            true => accessible(node),
            false => Accessible::default(),
        };
        let element = self.named(announce(element.child(styled), heard));
        #[cfg(any(test, feature = "test-support"))]
        let element = {
            use gpui_kit::test::TestSupportExt as _;
            element.test_support()
        };
        if unselected {
            return element.into_any_element();
        }
        let tip_spans = Vec::new();
        RichParagraph {
            id: native_id,
            content: element.into_any_element(),
            text: shared,
            layout,
            active_handle: Default::default(),
            selection: selection_range,
            order: self.order(),
            participant: None,
            tip_spans,
        }
        .into_any_element()
    }

    fn drawn_over_words(
        &mut self,
        children: &[wire::Node],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let unselected = std::mem::replace(&mut self.unselected, true);
        let unseen = std::mem::replace(&mut self.unseen, true);
        let drawn = (children.iter())
            .map(|child| self.node(child, window, cx))
            .collect();
        self.unselected = unselected;
        self.unseen = unseen;
        drawn
    }

    pub(super) fn rich_text(
        &mut self,
        node: &wire::Node,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wire::Node::RichText {
            id,
            style,
            text,
            runs,
            font_family_overrides,
            clickable_ranges,
            on_click,
            on_hover,
            tooltip,
            marks,
            language,
            code_line,
            drawn_ranges,
            children,
            aux_ranges,
        } = node
        else {
            unreachable!()
        };
        let native_id = id.as_ref().map(native_id).unwrap_or_else(|| {
            let index = self.render_index;
            self.render_index += 1;
            host_id(format!("rich-{index}"))
        });
        let drawn = self.drawn_over_words(children, window, cx);
        let shared: SharedString = text.clone().into();
        let code_ranges: Vec<std::ops::Range<usize>> = marks
            .iter()
            .filter(|mark| mark.mark == wire::Mark::Code)
            .map(|mark| mark.range.start as usize..mark.range.end as usize)
            .collect();
        let colours = self.code_colours(language.as_deref(), *code_line, text, cx);
        let mut styled = StyledText::new(shared.clone());
        styled = match runs {
            wire::RichTextRuns::Highlights(highlights) => {
                let drawn: Vec<_> = highlights
                    .iter()
                    .cloned()
                    .map(|(range, style)| (range, super::gpui_of::highlight(&style)))
                    .collect();
                let code = code_ranges
                    .iter()
                    .map(|range| (range.clone(), gpui_kit::HighlightStyle::default()));
                let coloured = gpui_kit::combine_highlights(colours, drawn);
                styled.with_highlights(gpui_kit::combine_highlights(coloured, code))
            }
            wire::RichTextRuns::Runs(runs) => styled.with_runs(super::code::painted(
                runs.iter()
                    .map(|run| {
                        let mut run = super::gpui_of::text_run(run);
                        run.font.family = crate::fonts::app_family(&run.font.family);
                        run
                    })
                    .collect(),
                &colours,
            )),
        };
        let mono = crate::fonts::app_family(&design::fonts::FAMILY_MONO.into());
        let mut families: Vec<(std::ops::Range<usize>, SharedString)> = font_family_overrides
            .iter()
            .map(|(range, family)| (range.clone(), crate::fonts::app_family(family)))
            .chain(
                code_ranges
                    .iter()
                    .map(|range| (range.clone(), mono.clone())),
            )
            .collect();
        families.sort_by_key(|(range, _)| range.start);
        styled = styled
            .with_font_family_overrides(families)
            .with_elements(drawn_ranges.iter().cloned().zip(drawn));
        let layout = styled.layout().clone();
        let rich_id: ElementId = "rich-text".into();
        let mut interactive = InteractiveText::new(rich_id, styled);
        self.lifts = pointer::LiftSpec::links(text, marks, || pointer::Laid::Text(layout.clone()));
        let aux = aux_words::AuxWords::new(aux_ranges, &layout, cx);
        let linked = match on_click {
            Some(handler) if !clickable_ranges.is_empty() => Some(self.linked_box(
                &native_id,
                text,
                (clickable_ranges, marks),
                (*handler, aux.clone()),
                window,
                cx,
            )),
            _ => None,
        };
        if let Some(handler) = *on_hover {
            let view = cx.entity().downgrade();
            interactive = interactive.on_hover(move |index, event, _, cx| {
                let index = index.and_then(|index| u32::try_from(index).ok());
                let _ = view.update(cx, |_, cx| {
                    cx.emit(wire::Event::RichTextHover {
                        handler,
                        event: wire::RichTextHover {
                            index,
                            position: super::gpui_of::view::position(event.position),
                            pressed_button: event
                                .pressed_button
                                .map(|button| super::gpui_of::view::button(button).into()),
                            modifiers: super::gpui_of::view::modifiers(event.modifiers),
                        },
                    });
                });
            });
        }
        if let Some(request) = *tooltip {
            self.tip_source = Some(super::pointer::TipSpec {
                request,
                hoverable: false,
                text: Some(layout.clone()),
            });
        }
        let picked = linked
            .as_ref()
            .and_then(|(_, linking)| linking.picked)
            .map(|index| clickable_ranges[index].clone());
        let selection_range = std::rc::Rc::new(std::cell::RefCell::new(None));
        let ink = self.inks_words(&layout);
        let backdrop = text_backdrop(layout.clone(), code_ranges, selection_range.clone(), picked);
        let hears_aux = aux.map(aux_words::AuxWords::over_the_text);
        let content = match linked {
            Some((mut boxed, linking)) => {
                *boxed.style() = Arc::unwrap_or_clone(self.style(*style));
                let interactive = links::Linked::new(
                    interactive,
                    layout.clone(),
                    linking,
                    cx.entity().downgrade(),
                );
                (boxed.children(ink).child(backdrop))
                    .children(hears_aux)
                    .child(interactive)
                    .into_any_element()
            }
            None => {
                let heard = match self.is_heard(node) {
                    true => accessible(node),
                    false => Accessible::default(),
                };
                let mut content = self
                    .named(announce(div().id(native_id.clone()), heard))
                    .relative()
                    .children(ink)
                    .child(backdrop)
                    .children(hears_aux)
                    .child(interactive);
                *content.style() = Arc::unwrap_or_clone(self.style(*style));
                content.into_any_element()
            }
        };
        if self.unselected {
            return content;
        }
        let tip_spans = match tooltip {
            Some(_) => clickable_ranges.clone(),
            None => Vec::new(),
        };
        RichParagraph {
            id: native_id,
            content,
            text: shared,
            layout,
            active_handle: Default::default(),
            selection: selection_range,
            order: self.order(),
            participant: None,
            tip_spans,
        }
        .into_any_element()
    }
}
