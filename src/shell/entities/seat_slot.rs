//! A place in a window that a view is seated in, under its own seat instance, and the body it is laid
//! out in: the sidebar's (the network's `sidebar` program, in a console in the Sidebar layout), the
//! bell's (the view that lists the person's notices), and the one over every screen of a console, whose
//! view hears each time the person calls for it. A place is measured by the layer that draws it, and
//! what is seated there next stands in the same body.
use super::Hosted;
use gpui_kit::Context;

#[derive(Default)]
pub(crate) struct SeatSlot {
    seated: Option<(&'static str, u64)>,
    body: Option<(f32, f32)>,
    calls: u32,
}

impl SeatSlot {
    pub(crate) fn hosted(&self) -> Option<Hosted> {
        let body = self.body;
        self.seated.map(|(program, instance)| Hosted {
            program,
            instance,
            body,
        })
    }

    pub(crate) fn body(&self) -> Option<(f32, f32)> {
        self.body
    }

    /// How many times the person called for what is seated here since it was.
    pub(crate) fn calls(&self) -> u32 {
        self.calls
    }

    pub(crate) fn seat(&mut self, program: Option<&'static str>, cx: &mut Context<Self>) {
        if self.seated.map(|(seated, _)| seated) != program {
            self.seated = program.map(|program| (program, crate::ui::layout::fresh_instance()));
            self.calls = 0;
            cx.notify();
        }
    }

    pub(crate) fn measured(&mut self, body: (f32, f32), cx: &mut Context<Self>) {
        if self.body != Some(body) {
            self.body = Some(body);
            cx.notify();
        }
    }

    pub(crate) fn called(&mut self, cx: &mut Context<Self>) {
        self.calls += 1;
        cx.notify();
    }
}
