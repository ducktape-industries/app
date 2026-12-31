//! What a tree draws with beside the frame its view sent: the view's pictures and what reads more of them, what
//! colours its code, its live session, its devices, its web profile, the key it is counted and named under, and the
//! body and text size it is laid out in. The seat supplies them. A tree drawn beside the view's own (a tooltip's, a
//! page sliding away) takes them whole (`ViewTree::beside`), and is told a body or a text size that changes after.
use super::*;

/// The size of the box a view's sheets stand in. Whoever draws one there asks it here, as the view of
/// a frame that shares the layer does, so with none open nothing is drawn for another size.
pub(super) type Body = std::rc::Rc<std::cell::Cell<Option<Size<Pixels>>>>;

#[derive(Clone, Default)]
pub(super) struct Supplies {
    /// Of the frame drawn, which names them by hash alone.
    pub(super) pictures: Arc<PictureBytes>,
    pub(super) reader: Option<crate::runtime::pictures::PictureReader>,
    pub(super) code: Option<crate::runtime::code::CodeReader>,
    pub(super) live: Option<crate::runtime::HostLive>,
    #[cfg(any(feature = "av", feature = "web"))]
    pub(super) asker: Option<crate::runtime::devices::Asker>,
    #[cfg(feature = "av")]
    pub(super) holds: Option<Holds>,
    /// The view's own cookies and cache. A tree no seat mounted has none, and opens no page.
    #[cfg(feature = "web")]
    pub(super) web_profile: Option<std::path::PathBuf>,
    /// The seat's: a tree's renders, their time and gpui's passes over what they build
    /// (`deferred::Layer`) count under it (docs/perf/view-draw.md).
    pub(super) perf_key: Option<crate::perf::Key>,
    /// As the seat last told the view (`Event::Viewport`): its width class docks a sheet or centres
    /// it. `None` before a seat tells it: the window's.
    pub(super) body: Body,
    pub(super) text_size: Option<crate::session::TextSize>,
    pub(super) spotlight_rows: Option<spotlight::SpotlightRows>,
}

impl ViewTree {
    /// A tree of this view's drawn beside this one.
    pub(super) fn beside(&self, tree: Tree) -> Self {
        Self {
            supplies: self.supplies.clone(),
            ..Self::new(tree)
        }
    }

    pub fn set_body(&mut self, body: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let laid = body.map(|(width, height)| size(px(width), px(height)));
        if self.supplies.body.replace(laid) != laid {
            self.stands_in_another_body(cx);
        }
    }

    /// Has what holds a sheet drawn by the body as it is now, in the trees beside this one too and in
    /// those of the frames that share its layer.
    fn stands_in_another_body(&mut self, cx: &mut Context<Self>) {
        self.tell_beside(cx, Self::stands_in_another_body);
        for frame in self.drawn_frame_trees(cx) {
            frame.update(cx, |frame, cx| {
                if frame.lent.is_some() {
                    frame.stands_in_another_body(cx);
                }
            });
        }
        self.touch_owners(cx, |owned| owned.goes_by_the_body);
    }

    pub fn set_text_size(
        &mut self,
        text_size: Option<crate::session::TextSize>,
        cx: &mut Context<Self>,
    ) {
        if self.supplies.text_size != text_size {
            self.supplies.text_size = text_size;
            self.tell_beside(cx, |tree, cx| tree.set_text_size(text_size, cx));
            cx.notify();
        }
    }

    fn tell_beside(&self, cx: &mut Context<Self>, tell: impl Fn(&mut Self, &mut Context<Self>)) {
        let tip = self.tip.as_ref().and_then(tips::Tip::tree);
        let leaving = self.page_motion.as_ref().map(|moving| &moving.leaving);
        let beside = tip.into_iter().chain(leaving).chain(self.kept.values());
        for tree in beside {
            tree.update(cx, &tell);
        }
    }

    pub fn with_perf_key(mut self, key: crate::perf::Key) -> Self {
        self.supplies.perf_key = Some(key);
        self
    }

    pub fn with_live(mut self, live: crate::runtime::HostLive) -> Self {
        self.supplies.live = Some(live);
        self
    }

    pub fn with_reader(mut self, reader: crate::runtime::pictures::PictureReader) -> Self {
        self.supplies.reader = Some(reader);
        self
    }

    pub fn with_code(mut self, reader: crate::runtime::code::CodeReader) -> Self {
        self.supplies.code = Some(reader);
        self
    }

    #[cfg(feature = "av")]
    pub fn with_holder(mut self, holds: Holds) -> Self {
        self.supplies.holds = Some(holds);
        self
    }

    pub fn set_pictures(&mut self, pictures: Arc<PictureBytes>) {
        self.supplies.pictures = pictures;
    }
}
