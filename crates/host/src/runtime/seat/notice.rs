//! What a seat says over the view it draws: a newer version of it that
//! did not load and is not asked for again by itself, and a view drawn from the developer's override.
use super::*;
use ducktape_locale::Tongue;

/// What the pane says over its drawn view: why a newer version of it is
/// not drawn, and the developer's file it was drawn from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    pub(super) outdated: Option<Failure>,
    pub(super) from_file: Option<PathBuf>,
}

impl Notice {
    pub(super) fn of(mounted: &Mounted) -> Self {
        let Slot::Ready(view) = &mounted.slot else {
            return Self::default();
        };
        Notice {
            outdated: (mounted.outdated.clone()).filter(|failure| !failure.asks_again_by_itself()),
            from_file: view.code.as_ref().and_then(|code| code.from_file.clone()),
        }
    }

    pub fn element(
        &self,
        entity: gpui_kit::Entity<Seat>,
        cx: &gpui_kit::App,
    ) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::component::button::Button;
        use gpui_kit::{
            InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
            StatefulInteractiveElement as _, Styled as _, div, px,
        };
        let seat = entity.read(cx);
        let network = seat.network();
        let program = seat.program();
        let instance = seat.instance();
        let t = Tongue::of(cx);
        let palette = crate::theme::palette(cx);
        let ground = crate::theme::hsla(palette.warning_soft);
        let ink = crate::theme::hsla(palette.foreground);
        let bar = |id: &'static str| {
            div()
                .id(id)
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_1()
                .bg(ground)
                .text_color(ink)
                .text_size(px(12.))
        };
        let outdated = self.outdated.as_ref().map(|outdated| {
            const RETRY: &str = "view-update-retry";
            let said = noded_client::words::because(
                "A newer version of this view didn't load",
                "이 화면의 새 버전을 불러오지 못했습니다",
                &outdated.said(),
            );
            let said = said.of(t).clone();
            let verb = super::standin::TRY_AGAIN.said(t);
            let button = Button::new(RETRY)
                .accessibility_id(crate::render::in_view(program, RETRY.to_owned()))
                .label(verb.clone())
                .outline()
                .on_click(crate::haptics::answered(move |_, _, cx| {
                    cx.stop_propagation();
                    retry(&network, program, instance);
                }));
            crate::a11y::live(
                bar("view-update"),
                Role::Status,
                gpui_kit::accesskit::Live::Polite,
                said.clone(),
            )
            .accessibility_id(crate::render::in_view(program, "view-update".to_owned()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(crate::a11y::words("view-update-reason", said).in_view(program)),
            )
            .child(crate::a11y::inspected(
                div().id(RETRY).child(button),
                move || super::standin::pressed(verb.clone()),
            ))
        });
        let overridden = self.from_file.as_ref().map(|path| {
            let path = path.display();
            let said = t.says(
                format!("This view runs {path} from DUCKTAPE_VIEWS_DIR, not this network's code."),
                format!("이 화면은 네트워크의 코드가 아니라 DUCKTAPE_VIEWS_DIR의 {path}에서 실행 중입니다."),
            );
            bar("view-override")
                .child(crate::a11y::words("view-override-file", said).in_view(program))
        });
        let says_anything = outdated.is_some() || overridden.is_some();
        says_anything.then(|| {
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .children(outdated)
                .children(overridden)
                .into_any_element()
        })
    }
}
