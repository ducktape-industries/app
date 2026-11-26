//! Text and RichText nodes. A RichText paragraph is wrapped in
//! `RichParagraph`, which registers it with gpui-base's cross-paragraph text
//! selection so a drag selects in reading order and copy yields the source
//! text; `DRAG_CLIP` keeps a drag inside the clip it began in.
use super::*;
use crate::render::native_id;

pub(super) mod links;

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
    pub(super) order: u64,
    pub(super) participant: Option<u64>,
    pub(super) tip_spans: Vec<std::ops::Range<usize>>,
}

impl IntoElement for RichParagraph {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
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
        let clip = window.content_mask().bounds;
        let order = self.order;
        self.participant = super::pointer::register(
            &self.id,
            order,
            &hitbox,
            &self.text,
            &self.layout,
            window,
            cx,
        );
        if self.participant.is_some() {
            return (hitbox, clip);
        }
        let spans = (self.layout.clone(), std::mem::take(&mut self.tip_spans));
        window.with_global_id(self.id.clone(), |_, window| {
            super::pointer::holds_long_press(&hitbox, Some(spans), window, cx)
        });
        let joins = joins_drag(DRAG_CLIP.get(), clip);
        let text = self.text.clone();
        let layout_bounds = self.layout.bounds();
        let active = self.active_handle.clone();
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
            *self.selection.borrow_mut() = super::pointer::range_of(participant, window, cx);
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

fn line_boxes(layout: &TextLayout, range: &std::ops::Range<usize>) -> Vec<Bounds<Pixels>> {
    let mut boxes = Vec::new();
    let (Some(start), Some(end)) = (
        layout.position_for_index(range.start),
        layout.position_for_index(range.end),
    ) else {
        return boxes;
    };
    let height = layout.line_height();
    if height <= px(0.) {
        return boxes;
    }
    let mut y = start.y;
    while y <= end.y {
        let left = if y == start.y {
            start.x
        } else {
            layout.bounds().left()
        };
        let right = if y == end.y {
            end.x
        } else {
            layout.bounds().right()
        };
        boxes.push(Bounds::from_corners(
            point(left, y),
            point(right, y + height),
        ));
        y += height;
    }
    boxes
}

pub(super) fn paint_rich_selection(
    layout: &TextLayout,
    range: &std::ops::Range<usize>,
    window: &mut Window,
    cx: &App,
) {
    let color = gpui_kit::base::Theme::global(cx).tokens.colors.selection;
    for bounds in line_boxes(layout, range) {
        window.paint_quad(fill(bounds, color));
    }
}

fn paint_picked_link(
    layout: &TextLayout,
    range: &std::ops::Range<usize>,
    window: &mut Window,
    cx: &App,
) {
    let ring = crate::a11y::ring(crate::a11y::ink(cx));
    for bounds in line_boxes(layout, range) {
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

fn code_fill_canvas(layout: TextLayout, ranges: Vec<std::ops::Range<usize>>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            let fill = crate::theme::hsla(crate::theme::palette(cx).code);
            let corners = px(design::spacing::XXS as f32);
            let outset = px(design::spacing::HAIR as f32);
            for range in &ranges {
                for bounds in line_boxes(&layout, range) {
                    window.paint_quad(gpui_kit::quad(
                        bounds.dilate(outset),
                        corners,
                        fill,
                        px(0.),
                        gpui_kit::transparent_black(),
                        gpui_kit::BorderStyle::Solid,
                    ));
                }
            }
        },
    )
    .absolute()
    .size_full()
}

fn selection_canvas(
    layout: TextLayout,
    range: std::rc::Rc<std::cell::RefCell<Option<std::ops::Range<usize>>>>,
    picked: Option<std::ops::Range<usize>>,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            if let Some(range) = range.borrow().as_ref() {
                paint_rich_selection(&layout, range, window, cx);
            }
            if let Some(range) = &picked {
                paint_picked_link(&layout, range, window, cx);
            }
        },
    )
    .absolute()
    .size_full()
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
        if !unselected {
            element = element.child(selection_canvas(
                layout.clone(),
                selection_range.clone(),
                None,
            ));
        }
        let element = self.named(announce(element.child(styled), accessible(node)));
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
        } = node
        else {
            unreachable!()
        };
        let native_id = id.as_ref().map(native_id).unwrap_or_else(|| {
            let index = self.render_index;
            self.render_index += 1;
            host_id(format!("rich-{index}"))
        });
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
        styled = styled.with_font_family_overrides(families);
        let layout = styled.layout().clone();
        let rich_id: ElementId = "rich-text".into();
        let mut interactive = InteractiveText::new(rich_id, styled);
        let linked = match on_click {
            Some(handler) if !clickable_ranges.is_empty() => {
                Some(self.linked_box(&native_id, text, clickable_ranges, *handler, window, cx))
            }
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
        let selection = selection_canvas(layout.clone(), selection_range.clone(), picked);
        let code_fills =
            (!code_ranges.is_empty()).then(|| code_fill_canvas(layout.clone(), code_ranges));
        let content = match linked {
            Some((mut boxed, linking)) => {
                *boxed.style() = Arc::unwrap_or_clone(self.style(*style));
                let interactive = links::Linked::new(
                    interactive,
                    layout.clone(),
                    linking,
                    cx.entity().downgrade(),
                );
                boxed
                    .children(code_fills)
                    .child(selection)
                    .child(interactive)
                    .into_any_element()
            }
            None => {
                let mut content = div()
                    .id(native_id.clone())
                    .relative()
                    .children(code_fills)
                    .child(selection)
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
