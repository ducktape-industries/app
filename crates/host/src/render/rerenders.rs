//! Passive authored-node reconstruction, layout-request and paint diagnostics.

use super::*;
use gpui_kit::component::ActiveTheme as _;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

#[derive(Default)]
pub(super) struct Rerenders {
    trace: Option<Rc<Trace>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NodeKey {
    path: AuthoredPath,
    anonymous: Option<u64>,
}

#[derive(Default)]
struct Trace {
    active: Cell<bool>,
    renders: Cell<u64>,
    arrivals: Cell<u64>,
    changes: Cell<u64>,
    activations: Cell<u64>,
    selected: RefCell<Option<(Bounds<Pixels>, Weak<Counts>)>>,
    nodes: RefCell<HashMap<NodeKey, Rc<Counts>>>,
}

impl Trace {
    fn retain_nodes(&self) {
        self.nodes
            .borrow_mut()
            .retain(|_, node| node.seen.get() || Rc::strong_count(node) > 1);
    }
}

#[derive(Default)]
struct Counts {
    path: String,
    seen: Cell<bool>,
    builds: Cell<u64>,
    layouts: Cell<u64>,
    paints: Cell<u64>,
}

fn increment(value: &Cell<u64>) {
    value.set(value.get().saturating_add(1));
}

impl Rerenders {
    pub(super) fn sync(&mut self, enabled: bool) {
        if !enabled {
            if let Some(trace) = self.trace.take() {
                trace.active.set(false);
                trace.nodes.borrow_mut().clear();
                trace.selected.borrow_mut().take();
            }
            return;
        }
        self.trace.get_or_insert_with(|| {
            Rc::new(Trace {
                active: Cell::new(true),
                ..Default::default()
            })
        });
    }

    pub(super) fn arrived(
        &self,
        root: &wire::Node,
        styles: &wire::Styles,
        previous: &wire::Node,
        previous_styles: &wire::Styles,
    ) {
        let Some(trace) = &self.trace else { return };
        let same_definitions = previous_styles.len() <= styles.len()
            && (0..previous_styles.len()).all(|index| {
                let id = wire::StyleId(index as u32);
                styles.get(id) == previous_styles.get(id)
            });
        let unchanged = root == previous && same_definitions;
        increment(&trace.arrivals);
        if !unchanged {
            increment(&trace.changes);
        }
    }

    pub(super) fn activated(&self) {
        if let Some(trace) = &self.trace {
            increment(&trace.activations);
        }
    }

    pub(super) fn rendered(&self) {
        if let Some(trace) = &self.trace {
            increment(&trace.renders);
            for counts in trace.nodes.borrow().values() {
                counts.seen.set(false);
            }
        }
    }

    pub(super) fn node(
        &mut self,
        element: AnyElement,
        path: &AuthoredPath,
        place: u64,
        entered: bool,
    ) -> AnyElement {
        let Some(trace) = &self.trace else {
            return element;
        };
        let key = NodeKey {
            path: path.clone(),
            anonymous: (!entered).then_some(place),
        };
        let counts = trace
            .nodes
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let path = match entered {
                    true => format!("{path:?}"),
                    false => format!("{path:?} / anonymous #{place}"),
                };
                Rc::new(Counts {
                    path,
                    ..Default::default()
                })
            })
            .clone();
        counts.seen.set(true);
        increment(&counts.builds);
        Recorded {
            element,
            trace: trace.clone(),
            counts: Some(counts),
            name: String::new(),
        }
        .into_any_element()
    }
}

impl Rerenders {
    pub(super) fn summary(&self, element: AnyElement, key: Option<crate::perf::Key>) -> AnyElement {
        let Some(trace) = &self.trace else {
            return element;
        };
        let name = match key {
            Some(crate::perf::Key::View { program, instance }) => format!("{program:?}/{instance}"),
            _ => "view".into(),
        };
        Recorded {
            element,
            trace: trace.clone(),
            counts: None,
            name,
        }
        .into_any_element()
    }
}

struct Recorded {
    element: AnyElement,
    trace: Rc<Trace>,
    counts: Option<Rc<Counts>>,
    name: String,
}

impl IntoElement for Recorded {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Recorded {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        match &self.counts {
            Some(counts) if self.trace.active.get() => increment(&counts.layouts),
            _ => {}
        }
        (self.element.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.prepaint(window, cx);
        if self.counts.is_none() {
            self.trace.retain_nodes();
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.counts.is_none() {
            self.trace.selected.borrow_mut().take();
        }
        self.element.paint(window, cx);
        if !self.trace.active.get() {
            return;
        }
        let visible = window.content_mask().bounds.intersect(&bounds);
        let has_area = visible.size.width > px(0.) && visible.size.height > px(0.);
        if !has_area {
            return;
        }
        match &self.counts {
            Some(counts) => paint_node(counts, &self.trace, visible, window, cx),
            None => paint_summary(&self.name, &self.trace, visible, window, cx),
        }
    }
}

fn paint_node(
    counts: &Rc<Counts>,
    trace: &Trace,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    increment(&counts.paints);
    let color = match counts.builds.get() % 2 {
        0 => cx.theme().muted_foreground,
        _ => cx.theme().accent,
    };
    window.paint_quad(gpui_kit::outline(
        bounds,
        color,
        gpui_kit::BorderStyle::Solid,
    ));
    if !bounds.contains(&window.mouse_position()) {
        return;
    }
    let mut selected = trace.selected.borrow_mut();
    let nearer = selected.as_ref().is_none_or(|(was, _)| {
        bounds.size.width + bounds.size.height < was.size.width + was.size.height
    });
    if nearer {
        *selected = Some((bounds, Rc::downgrade(counts)));
    }
}

fn paint_summary(
    name: &str,
    trace: &Trace,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut lines = vec![
        name.to_owned(),
        format!(
            "Tree changes {}/{} arrivals",
            trace.changes.get(),
            trace.arrivals.get()
        ),
        format!("Host renders {}", trace.renders.get()),
        format!("Observed activations {}", trace.activations.get()),
    ];
    let selected = trace
        .selected
        .borrow()
        .as_ref()
        .and_then(|(_, node)| node.upgrade());
    if let Some(counts) = selected {
        lines.push(counts.path.clone());
        lines.push(format!(
            "Builds {} · Layout req {} · Paints {}",
            counts.builds.get(),
            counts.layouts.get(),
            counts.paints.get()
        ));
    }
    window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let mut origin = bounds.origin;
        for text in lines {
            let runs = [gpui_kit::TextRun {
                len: text.len(),
                font: style.font(),
                color: cx.theme().foreground,
                ..Default::default()
            }];
            let line = window
                .text_system()
                .shape_line(text.into(), font_size, &runs, None);
            let height = line.ascent + line.descent;
            window.paint_quad(fill(
                Bounds::new(origin, size(line.width, height)),
                cx.theme().background,
            ));
            if let Err(error) =
                line.paint(origin, height, gpui_kit::TextAlign::Left, None, window, cx)
            {
                tracing::warn!(%error, "rerender annotation did not paint");
            }
            origin.y += height;
        }
    });
}

#[cfg(test)]
mod tests;
