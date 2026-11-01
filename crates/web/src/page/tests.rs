use std::cell::Cell;

use super::{Tell, tell};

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
