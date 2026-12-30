//! Scan an invite: the camera over the whole window, a square for the QR code and a sentence under it. A network's link
//! goes to the join screens as it is, whole or broken, and so does its web address; any other code is said to be none,
//! and the camera looks on. Its colours are the dark appearance's whatever the phone's is, for it is drawn over a
//! picture.

use super::look::{self, Palette, Spoken as _};
use super::{Brought, Root, join};
use ducktape_av::{Kind, Scanned, Scanner, Status};
use ducktape_host::a11y;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::accesskit::Live;
use gpui_kit::{
    App, AppContext as _, Context, Div, Edges, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, Role, Stateful,
    Styled as _, Subscription, Window, div, px, svg,
};
use std::rc::Rc;
use view_wire::methods::Haptic;

const OF_THE_WINDOW: f32 = 0.72;
const CORNER: f32 = 28.;

enum Ends {
    Read(String),
    Shut,
}

/// Opens the camera to scan through, as the screen comes up and on each Try again.
pub(super) type Opens = Rc<dyn Fn(&mut App) -> Entity<Scanner>>;

struct Scan {
    opens: Opens,
    scanner: Entity<Scanner>,
    read_another: bool,
    _heard: [Subscription; 2],
    _in_front: Subscription,
}

impl EventEmitter<Ends> for Scan {}

pub(super) fn open(root: &mut Root, window: &mut Window, cx: &mut Context<Root>) {
    over(root, Rc::new(|cx| cx.new(Scanner::new)), window, cx);
}

pub(super) fn over(root: &mut Root, opens: Opens, window: &mut Window, cx: &mut Context<Root>) {
    window.blur(cx);
    let scan = cx.new(|cx| Scan::through(opens, window, cx));
    let ended = cx.subscribe_in(
        &scan,
        window,
        |root, _, ends: &Ends, window, cx| match ends {
            Ends::Read(read) => root.bring(&Brought::alone(read.clone()), window, cx),
            Ends::Shut => root.shut_scan(cx),
        },
    );
    root.scan = Some((scan.into(), ended));
    cx.notify();
}

impl Scan {
    fn through(opens: Opens, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let in_front = cx.observe_window_activation(window, |this, window, cx| {
            let opens_by_itself = matches!(
                this.scanner.read(cx).state(cx).status,
                Status::Starting | Status::Live | Status::Paused(_)
            );
            if window.is_window_active() & !opens_by_itself {
                this.try_again(cx);
            }
        });
        let scanner = opens(cx);
        Self {
            _heard: Self::hears(&scanner, cx),
            opens,
            scanner,
            read_another: false,
            _in_front: in_front,
        }
    }

    fn hears(scanner: &Entity<Scanner>, cx: &mut Context<Self>) -> [Subscription; 2] {
        [
            cx.observe(scanner, |_, _, cx| cx.notify()),
            cx.subscribe(scanner, |this, _, said: &Scanned, cx| {
                this.read(&said.0, cx)
            }),
        ]
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.scanner = (self.opens)(cx);
        self._heard = Self::hears(&self.scanner, cx);
        cx.notify();
    }

    fn read(&mut self, said: &str, cx: &mut Context<Self>) {
        if ducktape_host::backend::leads_to_a_network(said) {
            ducktape_host::haptics::play(Haptic::Done);
            return cx.emit(Ends::Read(said.to_owned()));
        }
        self.read_another = true;
        cx.notify();
    }

    fn sought(&self, side: Pixels, palette: Palette, t: Tongue) -> Div {
        let shade = || div().bg(palette.scrim());
        let said = match self.read_another {
            false => say!(t, point_camera_at_invites_qr),
            true => say!(t, this_qr_is_not_ducktape),
        };
        let from = say!(t, computer_on_network_makes_one);
        let status = a11y::live(
            div().id("scan/said"),
            Role::Status,
            Live::Polite,
            said.clone(),
        );
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .child(shade().flex_1())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(side)
                    .child(shade().flex_1())
                    .child(square(side, palette))
                    .child(shade().flex_1()),
            )
            .child(
                look::scrolls("scan/words", join::SCAN.said(t), palette)
                    .bg(palette.scrim())
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(look::gap::XS))
                    .pt(px(look::gap::XL))
                    .px(px(look::gap::XL))
                    .text_center()
                    .child(
                        status.child(
                            palette
                                .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                                .child(said),
                        ),
                    )
                    .child(
                        palette
                            .text(
                                look::SECONDARY,
                                FontWeight::NORMAL,
                                palette.foreground().opacity(0.72),
                            )
                            .says("scan/from", from),
                    ),
            )
    }
}

fn square(side: Pixels, palette: Palette) -> Div {
    let corner = || {
        let edge = palette.foreground();
        div().absolute().size(px(CORNER)).border_color(edge)
    };
    div()
        .debug_selector(|| "scan/square".to_owned())
        .relative()
        .flex_none()
        .size(side)
        .child(corner().top_0().left_0().border_t_4().border_l_4())
        .child(corner().top_0().right_0().border_t_4().border_r_4())
        .child(corner().bottom_0().left_0().border_b_4().border_l_4())
        .child(corner().bottom_0().right_0().border_b_4().border_r_4())
}

fn blocked(status: &Status, t: Tongue) -> Option<(Words, Words)> {
    let unusable = || say!(t, camera_cant_be_used_right);
    Some(match status {
        Status::Starting | Status::Live => return None,
        Status::Denied => (
            say!(t, camera_is_off_for_ducktape),
            say!(t, turn_it_on_in_settings),
        ),
        Status::Busy => (unusable(), say!(t, another_app_or_call_is)),
        Status::NoDevice => (unusable(), say!(t, this_phone_has_none_that)),
        Status::Paused(why) => (say!(t, camera_is_paused), why.said(t)),
        Status::Gone(why) | Status::Failed(why) => (unusable(), why.said(t)),
    })
}

/// Why nothing is read, in the middle of the screen and clear of its header, `top` of the notch, and what may
/// change it: the system's settings where the camera is off, else another try.
fn refused(
    status: &Status,
    (said, why): (Words, Words),
    top: Pixels,
    palette: Palette,
    t: Tongue,
    cx: &mut Context<Scan>,
) -> Stateful<Div> {
    let page = ducktape_av::settings_page(Kind::Camera).filter(|_| *status == Status::Denied);
    let pressed = |id, label| {
        join::button(id, label, join::Kind::Small, None, false, palette).mt(px(look::gap::LG))
    };
    let way_on = match page {
        Some(page) => pressed("scan/settings", say!(t, open_settings))
            .on_press(move |_, _, cx| ducktape_host::contract::open_web_page(page, cx)),
        None => pressed("scan/again", say!(t, try_again))
            .on_press(cx.listener(|this, _, _, cx| this.try_again(cx))),
    };
    let paste = say!(t, or_go_back_and_paste);
    let line = || palette.text(look::SECONDARY, FontWeight::NORMAL, palette.muted());
    let status = a11y::live(
        div().id("scan/refused"),
        Role::Status,
        Live::Polite,
        Words::joined([said.clone(), why.clone()], ". "),
    );
    let words = div()
        .my_auto()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(look::gap::XS))
        .text_center()
        .child(
            svg()
                .path("icons/camera-off.svg")
                .size(px(CORNER))
                .mb(px(look::gap::SM))
                .text_color(palette.muted()),
        )
        .child(
            status
                .flex()
                .flex_col()
                .gap(px(look::gap::XS))
                .child(
                    palette
                        .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                        .child(said),
                )
                .children((!why.is_empty()).then(|| line().child(why))),
        )
        .child(line().says("scan/paste", paste))
        .child(way_on);
    look::scrolls("scan/refused/page", join::SCAN.said(t), palette)
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .px(px(look::gap::XL))
        .py(top + px(look::HEADER))
        .child(words)
}

fn header(safe: &Edges<Pixels>, palette: Palette, t: Tongue, cx: &mut Context<Scan>) -> Div {
    let palette = palette.in_a_bar();
    let title = join::SCAN.said(t);
    let shut = cx.listener(|_, _, _, cx| cx.emit(Ends::Shut));
    let close = say!(t, close);
    div()
        .absolute()
        .top(safe.top)
        .left(safe.left)
        .right(safe.right)
        .h(px(look::HEADER))
        .flex()
        .items_center()
        .px(px(look::gap::SM))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    palette
                        .text(look::TITLE, FontWeight::MEDIUM, palette.foreground())
                        .heads("scan/title", 1, title),
                ),
        )
        .child(look::hit("scan/close", close, "icons/x.svg", shut, palette))
}

impl Render for Scan {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tongue::of(cx);
        let palette = Palette::over_a_picture(cx);
        let safe = ducktape_host::contract::os().insets(window).effective();
        let viewport = window.viewport_size();
        let side = viewport.width.min(viewport.height) * OF_THE_WINDOW;
        let scanner = self.scanner.read(cx);
        let status = scanner.state(cx).status;
        let camera = scanner.camera().cloned();
        let why = blocked(&status, t);
        let screen = div()
            .id("scan")
            .relative()
            .size_full()
            .bg(palette.background());
        let screen = match why {
            None => screen
                .children(camera.map(|camera| div().absolute().inset_0().child(camera)))
                .child(self.sought(side, palette, t)),
            Some(why) => screen.child(refused(&status, why, safe.top, palette, t, cx)),
        };
        screen.child(header(&safe, palette, t, cx))
    }
}
