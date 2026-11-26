//! One window's sidebar slot: the view seated there (the network's `sidebar` program, in a
//! console in the Sidebar layout) under its own seat instance, and the body it is laid out in.
use super::Hosted;
use gpui_kit::Context;

#[derive(Default)]
pub(crate) struct SidebarSlot {
    hosted: Option<Hosted>,
}

impl SidebarSlot {
    pub(crate) fn hosted(&self) -> Option<Hosted> {
        self.hosted
    }

    pub(crate) fn seat(&mut self, program: Option<&'static str>, cx: &mut Context<Self>) {
        let kept = self.hosted.filter(|hosted| Some(hosted.program) == program);
        let next = match (kept, program) {
            (Some(kept), _) => Some(kept),
            (None, Some(program)) => Some(Hosted {
                program,
                instance: crate::ui::layout::fresh_instance(),
                body: None,
            }),
            (None, None) => None,
        };
        if next != self.hosted {
            self.hosted = next;
            cx.notify();
        }
    }

    pub(crate) fn measured(&mut self, body: (f32, f32), cx: &mut Context<Self>) {
        let Some(hosted) = &mut self.hosted else {
            return;
        };
        if hosted.body != Some(body) {
            hosted.body = Some(body);
            cx.notify();
        }
    }
}
