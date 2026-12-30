//! The icon the home screen shows this app by, picked in Settings among those the app ships. The OS keeps which one, so
//! it is asked at each draw and kept nowhere here.

use super::Root;
use super::look::{self, Palette, Spoken as _};
use crate::os::{app_icon, wear_app_icon};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Phrase, Tongue};
use gpui_kit::{
    Context, Div, FocusHandle, FontWeight, Image, ImageFormat, InteractiveElement as _,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, div, img,
    px,
};
use std::sync::{Arc, LazyLock};

/// An icon set of `phone/ios/Assets.xcassets`, and how Settings shows it.
pub(super) struct AppIcon {
    pub set: &'static str,
    name: Phrase,
    picture: &'static [u8],
}

macro_rules! icons {
    ($($set:literal $name:ident,)*) => {
        &[$(AppIcon {
            set: $set,
            name: crate::sentences::$name,
            picture: include_bytes!(concat!("../../../../assets/app-icons/", $set, ".png")),
        }),*]
    };
}

pub(super) const ICONS: &[AppIcon] = icons![
    "AppIcon" duck,
    "Kiwi" kiwi,
    "Penguin" penguin,
    "Dachshund" dachshund,
    "Badger" badger,
];

/// The picture of the icon `set`, for what the launcher draws itself.
#[cfg(target_os = "ios")]
pub(crate) fn picture_of(set: &str) -> Option<&'static [u8]> {
    let icon = ICONS.iter().find(|icon| icon.set == set)?;
    Some(icon.picture)
}

static PICTURES: LazyLock<Vec<Arc<Image>>> = LazyLock::new(|| {
    let picture = |icon: &AppIcon| Image::from_bytes(ImageFormat::Png, icon.picture.to_vec());
    ICONS.iter().map(picture).map(Arc::new).collect()
});

const HOME_SCREEN_SIDE: f32 = 60.;
const HOME_SCREEN_CORNER: f32 = 13.5;
const RING: f32 = 2.;
const FRAME: f32 = HOME_SCREEN_SIDE + 4. * RING;

pub(super) fn picker(stop: &FocusHandle, palette: Palette, cx: &mut Context<Root>) -> Option<Div> {
    let worn = app_icon()?;
    let t = Tongue::of(cx);
    let title = say!(t, app_icon);
    let worn_at = ICONS.iter().position(|icon| icon.set == worn);
    let stop_at = worn_at.unwrap_or_default();
    let choices = ICONS.iter().zip(&*PICTURES).enumerate();
    let choices = choices.map(|(here, (icon, picture))| {
        let chosen = icon.set == worn;
        let id = SharedString::from(format!("app-icon/{}", icon.set));
        let selector = id.to_string();
        let ring = match chosen {
            true => palette.foreground(),
            false => gpui_kit::transparent_black(),
        };
        let choice = div()
            .id(id)
            .control(Role::RadioButton, icon.name.said(t))
            .aria_toggled(chosen.into())
            .debug_selector(move || selector)
            .size(px(FRAME))
            .flex_none()
            .p(px(RING))
            .border(px(RING))
            .border_color(ring)
            .rounded(px(HOME_SCREEN_CORNER + 2. * RING))
            .active(|style| style.opacity(look::PRESSED))
            .child(
                img(picture.clone())
                    .size(px(HOME_SCREEN_SIDE))
                    .rounded(px(HOME_SCREEN_CORNER)),
            )
            .on_press(cx.listener(move |root, _, _, cx| root.wear(icon, cx)));
        a11y::roving_item(
            choice,
            (here == stop_at).then_some(stop),
            palette.foreground(),
        )
    });
    let group = div()
        .id("app-icon")
        .control(Role::RadioGroup, title.clone())
        .debug_selector(|| "app-icon".to_owned())
        .flex()
        .flex_wrap()
        .mx(px(-2. * RING))
        .gap(px(look::gap::XXS))
        .children(choices);
    let arrows = gpui_kit::accesskit::Orientation::Horizontal;
    let walked = [stop_at, ICONS.len()];
    let picks = cx.listener(|root, at: &usize, _, cx| root.wear(&ICONS[*at], cx));
    let group = a11y::roving(group, stop, arrows, walked, move |at, window, cx| {
        picks(&at, window, cx)
    });
    let title = palette
        .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
        .says("app-icon/title", title);
    Some(
        div()
            .pt(px(look::gap::MD))
            .pb(px(look::gap::LG))
            .px(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::SM))
            .border_b_1()
            .border_color(palette.border())
            .child(title)
            .child(group),
    )
}

impl Root {
    fn wear(&mut self, icon: &'static AppIcon, cx: &mut Context<Self>) {
        if app_icon().as_deref() == Some(icon.set) {
            return;
        }
        let (told, heard) = futures::channel::oneshot::channel();
        wear_app_icon(
            icon.set,
            Box::new(move |answer| {
                if told.send(answer).is_err() {
                    tracing::debug!(target: "ducktape::phone", "the home screen answered after the shell went");
                }
            }),
        );
        cx.spawn(async move |root, cx| {
            let answer = heard.await.unwrap_or(Ok(()));
            root.update(cx, |root, cx| root.icon_answered(answer, cx))
                .unwrap_or_default();
        })
        .detach();
    }

    fn icon_answered(&mut self, answer: Result<(), String>, cx: &mut Context<Self>) {
        cx.notify();
        if let Err(why) = answer {
            let said = phrase!(apps_icon_was_not_changed, why);
            self.refused(said, cx);
        }
    }
}
