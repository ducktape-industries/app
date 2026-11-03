use std::cell::Cell;

use super::{Density, Tell, density, rezoom, tell};

#[test]
fn a_scale_change_alone_redraws_the_page_at_the_new_scale() {
    let (scale, size) = (Cell::new(1.0), Cell::new((800, 600)));
    let settled = tell(&scale, &size, 1.0667, (800, 600));
    assert_eq!(
        settled,
        Tell {
            screen: true,
            resize: true
        }
    );
    let still = tell(&scale, &size, 1.0667, (800, 600));
    assert_eq!(
        still,
        Tell {
            screen: false,
            resize: false
        }
    );
    let wider = tell(&scale, &size, 1.0667, (900, 600));
    assert_eq!(
        wider,
        Tell {
            screen: false,
            resize: true
        }
    );
    assert_eq!((scale.get(), size.get()), (1.0667, (900, 600)));
}

#[test]
fn a_page_paints_at_the_windows_scale_whichever_side_carries_it() {
    for scale in [1.0, 1.0667, 1.177, 1.25, 2.0] {
        let Density { told, view } = density(scale);
        assert!((told * view - scale).abs() < 1e-6);
        match cfg!(target_os = "linux") {
            true => assert_eq!((told, view), (1.0, scale)),
            false => assert_eq!((told, view), (scale, 1.0)),
        }
    }
}

#[test]
fn a_page_sets_its_zoom_when_it_moves_or_the_page_is_new_not_every_turn() {
    let last = Cell::new(None);
    assert!(rezoom(&last, 0.35, false));
    assert!(!rezoom(&last, 0.35, false));
    assert!(rezoom(&last, 0.35, true));
    assert!(rezoom(&last, 0.5, false));
    assert!(!rezoom(&last, 0.5, false));
    assert_eq!(last.get(), Some(0.5));
}
