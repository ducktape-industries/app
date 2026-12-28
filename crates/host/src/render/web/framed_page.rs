//! An artifact's page where the host draws none itself and its shell frames one (`contract::ArtifactFrames`, a
//! browser's iframe): placed over the room its piece takes, above all the app draws, so it is out of sight while
//! something of the view lies over that room, and once its piece is drawn no more.

use super::*;
use crate::contract::{ArtifactFrame, FramedAt};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub(super) struct FramedPage {
    frame: Rc<dyn ArtifactFrame>,
    is_hidden: bool,
    drawn: Rc<RefCell<Weak<Drawn>>>,
    _follow: Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)>,
}

/// Where a page was painted. The window holds it as the state of the page's element, so it goes, and the frame out
/// of sight with it, at the first draw that paints no page.
struct Drawn {
    frame: Rc<dyn ArtifactFrame>,
    at: Cell<Option<FramedAt>>,
}

impl Drop for Drawn {
    fn drop(&mut self) {
        self.frame.place(None);
    }
}

impl FramedPage {
    pub(super) fn open(
        link: &str,
        frames: &dyn crate::contract::ArtifactFrames,
        cx: &mut App,
    ) -> Entity<Self> {
        let frame: Rc<dyn ArtifactFrame> = frames.open(link).into();
        cx.new(|cx| Self {
            _follow: reloading(link, frame.clone(), cx),
            frame,
            is_hidden: false,
            drawn: Default::default(),
        })
    }

    pub(super) fn set_hidden(&mut self, is_hidden: bool) {
        if self.is_hidden != is_hidden {
            self.is_hidden = is_hidden;
            self.place();
        }
    }

    fn place(&self) {
        let drawn = self.drawn.borrow().upgrade();
        let at = drawn.and_then(|drawn| drawn.at.get());
        self.frame.place(at.filter(|_| !self.is_hidden));
    }
}

fn reloading(
    link: &str,
    frame: Rc<dyn ArtifactFrame>,
    cx: &mut Context<FramedPage>,
) -> Option<(crate::runtime::artifact::Following, gpui_kit::Task<()>)> {
    use futures::StreamExt as _;
    let (following, mut changed) = crate::runtime::artifact::follow(link)?;
    let reloads = cx.spawn(async move |_, _| {
        while changed.next().await.is_some() {
            frame.reload();
        }
    });
    Some((following, reloads))
}

impl Render for FramedPage {
    /// Placed once the frame is painted.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            let _ = page.update(cx, |page, _| page.place());
        });
        let (drawn, frame) = (self.drawn.clone(), self.frame.clone());
        gpui_kit::canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let within = window.content_mask().bounds.intersect(&bounds);
                let at = FramedAt {
                    bounds: sides(bounds),
                    within: sides(within),
                };
                let kept = drawn.borrow().upgrade();
                let kept = kept.unwrap_or_else(|| {
                    let at = Cell::default();
                    Rc::new(Drawn { frame, at })
                });
                kept.at.set((!within.is_empty()).then_some(at));
                *drawn.borrow_mut() = Rc::downgrade(&kept);
                window.with_global_id("framed".into(), |id, window| {
                    window.with_element_state(id, |_: Option<Rc<Drawn>>, _| ((), kept))
                });
            },
        )
        .size_full()
    }
}

fn sides(bounds: gpui_kit::Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}
