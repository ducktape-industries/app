//! A link as a QR code that another device's camera reads off this screen. It is dark on a light plate in either
//! appearance, since some readers know no code turned light on dark, and each of its modules is the same whole number of
//! the screen's own pixels, so that none is blurred or wider than the next.

use crate::a11y::Control as _;
use ducktape_locale::Tongue;
use gpui_kit::*;
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use std::rc::Rc;

const QUIET: i32 = 4;

/// The code of a link, encoded once and kept for as long as it is drawn, on a plate `side` wide.
#[derive(IntoElement)]
pub struct Qr {
    id: SharedString,
    link: SharedString,
    side: Pixels,
}

impl Qr {
    pub fn new(id: impl Into<SharedString>, link: impl Into<SharedString>, side: Pixels) -> Self {
        Self {
            id: id.into(),
            link: link.into(),
            side,
        }
    }
}

impl RenderOnce for Qr {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { id, link, side } = self;
        let of_this_link = SharedString::from(format!("{id}/{link}"));
        let code = window.use_keyed_state(of_this_link, cx, |_, _| encoded(&link).map(Rc::new));
        let code = code.read(cx).clone();
        let painted = canvas(
            |_, _, _| (),
            move |at, (), window, _| {
                window.paint_quad(fill(at, white()));
                let dark = (code.as_ref())
                    .map(|code| dark_of(code, at, window.scale_factor()))
                    .unwrap_or_default();
                for run in dark {
                    window.paint_quad(fill(run, black()));
                }
            },
        );
        div()
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .control(Role::Image, say!(Tongue::of(cx), qr_code_of_the_link))
            .size(side)
            .flex_none()
            .child(painted.moving_along().size_full())
    }
}

fn encoded(text: &str) -> Option<QrCode> {
    let (before, after) = text.split_at(text.find('#').map_or(0, |at| at + 1));
    let parts: Vec<QrSegment> = [before, after]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| match QrSegment::is_alphanumeric(part) {
            true => QrSegment::make_alphanumeric(part),
            false => QrSegment::make_bytes(part.as_bytes()),
        })
        .collect();
    let ecc = QrCodeEcc::Low;
    QrCode::encode_segments_advanced(&parts, ecc, Version::MIN, Version::MAX, None, true).ok()
}

/// The dark modules of `code` in the middle of the plate `at`, one bounds for each run of them along a row, where `scale`
/// of the screen's pixels stand along one of `at`'s.
fn dark_of(code: &QrCode, at: Bounds<Pixels>, scale: f32) -> Vec<Bounds<Pixels>> {
    let across = code.size() + 2 * QUIET;
    let room = f32::from(at.size.width) * scale;
    let module = (room / across as f32).floor().max(1.);
    let margin = (room - module * across as f32) / 2.;
    let corner = |origin: Pixels| (f32::from(origin) * scale + margin).round();
    let (left, top) = (corner(at.origin.x), corner(at.origin.y));
    let on_screen = |pixels: f32| px(pixels / scale);
    let of_a_row = |y: i32| {
        runs(code, y).map(move |(x, long)| {
            let from = |corner: f32, modules: i32| corner + (modules + QUIET) as f32 * module;
            Bounds {
                origin: point(on_screen(from(left, x)), on_screen(from(top, y))),
                size: size(on_screen(long as f32 * module), on_screen(module)),
            }
        })
    };
    (0..code.size()).flat_map(of_a_row).collect()
}

/// Where each run of dark modules in the row `y` begins, and how long it is.
fn runs(code: &QrCode, y: i32) -> impl Iterator<Item = (i32, i32)> {
    let mut x = 0;
    std::iter::from_fn(move || {
        let is_dark = |x: &i32| code.get_module(*x, y);
        let start = (x..code.size()).find(is_dark)?;
        let end = (start..code.size()).find(|x| !is_dark(x));
        x = end.unwrap_or(code.size());
        Some((start, x - start))
    })
}

#[cfg(test)]
mod tests {
    use super::{QUIET, dark_of, encoded};
    use gpui_kit::{Bounds, Pixels, point, px, size};
    use std::collections::BTreeSet;

    fn access_info() -> String {
        let letters: String = "DUCK7".chars().cycle().take(365).collect();
        format!("duck://#{letters}")
    }

    #[test]
    fn every_module_stands_on_whole_pixels_of_the_screen_where_the_code_has_it() {
        let code = encoded(&access_info()).expect("it fits");
        for scale in [1., 1.5, 2., 3.] {
            let side = px(196.);
            let at = Bounds::new(point(px(20.3), px(7.8)), size(side, side));
            let dark = dark_of(&code, at, scale);
            let on_screen = |pixels: Pixels| {
                let whole = (f32::from(pixels) * scale).round();
                assert!(
                    (f32::from(pixels) * scale - whole).abs() < 0.01,
                    "at {scale}"
                );
                whole as i32
            };
            let module = on_screen(dark[0].size.height);
            let left = dark.iter().map(|run| on_screen(run.origin.x)).min();
            let top = dark.iter().map(|run| on_screen(run.origin.y)).min();
            let (left, top) = left.zip(top).expect("a code has dark modules");
            let mut seen = BTreeSet::new();
            for run in &dark {
                assert_eq!(on_screen(run.size.height), module);
                let x = (on_screen(run.origin.x) - left) / module;
                let y = (on_screen(run.origin.y) - top) / module;
                seen.extend((0..on_screen(run.size.width) / module).map(|along| (x + along, y)));
            }
            let modules = (0..code.size()).flat_map(|y| (0..code.size()).map(move |x| (x, y)));
            let has: BTreeSet<_> = modules.filter(|(x, y)| code.get_module(*x, *y)).collect();
            assert_eq!(seen, has, "at {scale}");
            let quiet = left as f32 / scale - f32::from(at.origin.x);
            assert!(quiet * scale >= (QUIET * module) as f32 - 1., "at {scale}");
        }
    }

    #[test]
    fn capitals_after_the_hash_keep_access_info_to_a_code_a_phone_reads_off_a_screen() {
        let side = |text: &str| encoded(text).expect("it fits").size();
        assert_eq!(side(&access_info()), 57);
        assert!(side(&access_info().to_lowercase()) > 57);
    }
}
