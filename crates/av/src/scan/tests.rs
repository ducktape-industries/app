use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AppContext as _, TestAppContext};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};

use super::{Scanned, Scanner, away};
use crate::backend::Picture;
use crate::feed::CameraFeed;
use crate::{Camera, CameraDevice, Device, Facing};

const PAGE: &str = "https://example.org/link/#";
const DARK: u8 = 40;
const LIGHT: u8 = 220;

/// As many letters as an invite over one coordinator carries.
fn held() -> String {
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let picked = (0..380u32).map(|at| letters[(at * at * 7 + at * 13) as usize % 32]);
    picked.map(char::from).collect()
}

fn grey(shade: impl Fn(f32, f32) -> u8) -> Picture {
    let (width, height) = (1280u32, 720u32);
    let shades = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let bgra = shades.flat_map(|(x, y)| {
        let shade = shade(x as f32 - 640., y as f32 - 360.);
        [shade, shade, shade, 255]
    });
    Picture {
        width,
        height,
        bgra: bgra.collect(),
    }
}

/// The invite's code on a white plate, `module` pixels a module and turned by `turn` degrees.
fn seen(module: f32, turn: f32) -> Picture {
    let parts = [
        QrSegment::make_bytes(PAGE.as_bytes()),
        QrSegment::make_alphanumeric(&held()),
    ];
    let (from, to) = (Version::MIN, Version::MAX);
    let code = QrCode::encode_segments_advanced(&parts, QrCodeEcc::Low, from, to, None, true);
    let code = code.expect("an invite fits a code");
    let side = code.size() as f32;
    let (sin, cos) = turn.to_radians().sin_cos();
    grey(|x, y| {
        let along = (x * cos + y * sin) / module + side / 2.;
        let down = (y * cos - x * sin) / module + side / 2.;
        let plate = -4. ..side + 4.;
        let dark = code.get_module(along.floor() as i32, down.floor() as i32);
        match (plate.contains(&along) && plate.contains(&down), dark) {
            (_, true) => DARK,
            (true, false) => LIGHT,
            (false, false) => 90,
        }
    })
}

#[gpui_kit::test]
fn an_invites_code_is_said_as_the_camera_shows_it_and_a_picture_without_one_says_nothing(
    cx: &mut TestAppContext,
) {
    let feed = Arc::new(CameraFeed::default());
    let camera = cx.new(|cx| Camera::fed(feed.clone(), cx));
    let scanner = cx.new(|cx| {
        let mut scanner = Scanner::default();
        scanner.read(camera, cx);
        scanner
    });
    let heard = Rc::new(RefCell::new(Vec::new()));
    let hears = heard.clone();
    let _told = cx.update(|cx| {
        cx.subscribe(&scanner, move |_, said: &Scanned, _| {
            hears.borrow_mut().push(said.0.clone())
        })
    });
    cx.run_until_parked();
    feed.give(grey(|x, _| if x < 0. { DARK } else { LIGHT }));
    cx.run_until_parked();
    assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    for turn in [0., 11., 90.] {
        feed.give(seen(3.5, turn));
        cx.run_until_parked();
        let said = heard.borrow_mut().pop();
        assert_eq!(said, Some(format!("{PAGE}{}", held())), "turned {turn}");
    }
}

#[test]
fn the_camera_that_looks_away_is_the_one_read() {
    let camera = |id: &str, facing| CameraDevice {
        device: Device {
            id: id.into(),
            name: Default::default(),
            default: facing == Facing::Front,
        },
        facing,
        handle: id.into(),
    };
    let both = vec![camera("front", Facing::Front), camera("back", Facing::Back)];
    assert_eq!(away(both).as_deref(), Some("back"));
    assert_eq!(away(vec![camera("front", Facing::Front)]), None);
}
