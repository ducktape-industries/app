//! What looks different as time passes, as elements: a part of what a view renders that is drawn
//! again without the view, and an element painted other than it was laid out.

use crate::{
    AnyElement, AnyView, App, AppContext as _, Bounds, Context, Element, ElementId, Entity,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Point, Render,
    ScaledPixels, Shows, TransformationMatrix, Window,
};
use std::panic::Location;

type RenderPart = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Makes a part of what a view renders that is drawn again with nothing around it, whenever
/// [`Window::moves`] was said in it. `render` is called at each of its drawings, so it holds all it
/// needs, and nothing it renders is remembered from one drawing of the view to the next.
#[track_caller]
pub fn part<E: IntoElement>(render: impl Fn(&mut Window, &mut App) -> E + 'static) -> Part {
    Part {
        render: Some(Box::new(move |window, cx| {
            render(window, cx).into_any_element()
        })),
        made_at: Location::caller(),
    }
}

/// See [`part`].
pub struct Part {
    render: Option<RenderPart>,
    made_at: &'static Location<'static>,
}

struct PartView {
    render: RenderPart,
}

impl Render for PartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.render)(window, cx)
    }
}

/// A part between its layout and its paint.
#[doc(hidden)]
pub struct LaidOutPart {
    id: ElementId,
    view: AnyElement,
}

impl Part {
    fn within<R>(&self, id: ElementId, window: &mut Window, f: impl FnOnce(&mut Window) -> R) -> R {
        window.with_id(ElementId::CodeLocation(*self.made_at), |window| {
            window.with_id(id, f)
        })
    }
}

impl Element for Part {
    type RequestLayoutState = LaidOutPart;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        Some(self.made_at)
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> Shows {
        Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LaidOutPart) {
        let mut render = self.render.take();
        let made_at = ElementId::CodeLocation(*self.made_at);
        let id = window.with_id(made_at, |window| window.next_part_id());
        self.within(id.clone(), window, |window| {
            let state = window.element_id_stack.global_id();
            let view = window.with_element_state(&state, |view: Option<Entity<PartView>>, _| {
                let render = render.take().expect("a part is laid out once");
                let view = match view {
                    Some(view) => {
                        view.update(cx, |view, _| view.render = render);
                        view
                    }
                    None => cx.new(|_| PartView { render }),
                };
                (view.clone(), view)
            });
            window.draw_now(view.entity_id());
            let mut view = AnyView::from(view).retained().into_any_element();
            let layout_id = view.request_layout(window, cx);
            (layout_id, LaidOutPart { id, view })
        })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        LaidOutPart { id, view }: &mut LaidOutPart,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(id.clone(), window, |window| {
            view.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        LaidOutPart { id, view }: &mut LaidOutPart,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(id.clone(), window, |window| view.paint(window, cx));
    }
}

/// How an element is painted other than it was laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintPose {
    /// What it is painted through.
    pub transformation: TransformationMatrix,
    /// How much of it shows through.
    pub opacity: f32,
}

impl PaintPose {
    /// As it was laid out.
    pub const RESTING: Self = Self {
        transformation: TransformationMatrix {
            rotation_scale: [[1., 0.], [0., 1.]],
            translation: [0., 0.],
        },
        opacity: 1.,
    };

    /// Moved `by`, and scaled and turned by `turns` full rounds about `centre`.
    pub fn about(centre: Point<ScaledPixels>, by: [f32; 2], scale: f32, turns: f32) -> Self {
        Self {
            transformation: TransformationMatrix::about(centre, by, scale, turns),
            ..Self::RESTING
        }
    }
}

/// Paints an element other than it was laid out.
pub trait PosedExt: IntoElement + Sized + 'static {
    /// Paints this element as `pose` says for the box it was laid out in. Where that changes as
    /// time passes, `pose` says so with [`Window::moves`] and goes by [`Window::draw_clock`], and
    /// the element is best a [`part`]. Layout and hit testing stay where the element rests.
    fn posed(
        self,
        pose: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> PaintPose + 'static,
    ) -> Posed {
        Posed {
            child: self.into_any_element(),
            pose: Some(Box::new(pose)),
        }
    }
}

impl<E: IntoElement + 'static> PosedExt for E {}

/// See [`PosedExt::posed`].
pub struct Posed {
    child: AnyElement,
    #[expect(clippy::type_complexity, reason = "named by what it is given to")]
    pose: Option<Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> PaintPose>>,
}

impl PaintPose {
    fn paints<R>(self, window: &mut Window, f: impl FnOnce(&mut Window) -> R) -> R {
        window.with_element_opacity(Some(self.opacity), |window| {
            window.with_element_transform(self.transformation, f)
        })
    }
}

impl Element for Posed {
    type RequestLayoutState = ();
    type PrepaintState = PaintPose;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PaintPose {
        let pose = match self.pose.take() {
            Some(pose) => pose(bounds, window, cx),
            None => PaintPose::RESTING,
        };
        pose.paints(window, |window| self.child.prepaint(window, cx));
        pose
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        pose: &mut PaintPose,
        window: &mut Window,
        cx: &mut App,
    ) {
        pose.paints(window, |window| self.child.paint(window, cx));
    }
}
