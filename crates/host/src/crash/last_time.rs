//! The card a start shows where the run before ended badly: once, over whatever is there, until the person sends the
//! report or closes it.

use super::asking::Closed;
use super::{Asking, Ended, Left};
use crate::letters::{Lettered as _, under_this_hand};
use crate::locale::Tongue;
use crate::render::Scrolls;
use design::type_scale::Step;
use gpui_kit::accesskit::Live;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AppContext as _, Context, Edges, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Role, Styled as _, Window, div, px,
};

const WIDE: f32 = 380.;
const FROM_THE_EDGES: f32 = 12.;

#[derive(Default)]
pub struct LastTime {
    asking: Option<Entity<Asking>>,
}

impl LastTime {
    pub(crate) fn asks_about(&mut self, left: Left, cx: &mut Context<Self>) {
        let own = match left {
            Left::Panicked(ended) => return self.asks(ended, cx),
            Left::Vanished(own) => own,
        };
        let looked = rt::task::blocking(move || own.ended());
        cx.spawn(async move |this, cx| {
            if let Ok(Some(ended)) = looked.await {
                super::found();
                let _ = this.update(cx, |this, cx| this.asks(ended, cx));
            }
        })
        .detach();
    }

    fn asks(&mut self, ended: Ended, cx: &mut Context<Self>) {
        let asking = cx.new(|cx| Asking::of_the_run_before(ended.copied, ended.report, cx));
        cx.subscribe(&asking, |this, _, _: &Closed, cx| {
            this.asking = None;
            cx.notify();
        })
        .detach();
        self.asking = Some(asking);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn asking(&self) -> Option<&Entity<Asking>> {
        self.asking.as_ref()
    }
}

/// Where a window has the card: at the end of its foot, inside `edges`, and never taller than what is between them.
pub fn at_the_foot(card: Entity<LastTime>, edges: Edges<Pixels>) -> gpui_kit::Div {
    div()
        .absolute()
        .top(edges.top + px(FROM_THE_EDGES))
        .bottom(edges.bottom + px(FROM_THE_EDGES))
        .left(edges.left + px(FROM_THE_EDGES))
        .right(edges.right + px(FROM_THE_EDGES))
        .flex()
        .justify_end()
        .items_end()
        .child(card)
}

impl Render for LastTime {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(asking) = self.asking.clone() else {
            return div().into_any_element();
        };
        let says = say!(Tongue::of(cx), something_went_wrong_in_ducktape);
        let title = div()
            .id("last-time-title")
            .flex_none()
            .set_in(under_this_hand(Step::Body))
            .font_weight(FontWeight::MEDIUM);
        let title =
            crate::a11y::live(title, Role::Status, Live::Polite, says.clone()).child(says.clone());
        div()
            .id("last-time")
            .occlude()
            .w_full()
            .max_w(px(WIDE))
            .max_h_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .shadow_lg()
            .child(title)
            .child(Scrolls::new("last-time-asks", says, div().child(asking)))
            .into_any_element()
    }
}
