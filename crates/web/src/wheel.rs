//! A gesture's wheel deltas as the whole pixels CEF takes: each event sends the nearest whole
//! number to what the gesture moved so far less what it sent, so no fraction is lost or gained.

#[derive(Default)]
pub(crate) struct Carry {
    rest: (f64, f64),
}

impl Carry {
    pub(crate) fn whole(&mut self, started: bool, x: f64, y: f64) -> (i32, i32) {
        if started {
            self.rest = (0., 0.);
        }
        let (x, rest_x) = split(self.rest.0 + x);
        let (y, rest_y) = split(self.rest.1 + y);
        self.rest = (rest_x, rest_y);
        (x, y)
    }
}

fn split(moved: f64) -> (i32, f64) {
    let whole = moved.round();
    (whole as i32, moved - whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_deltas_go_as_they_are() {
        let mut carry = Carry::default();
        assert_eq!(carry.whole(true, 3., -40.), (3, -40));
        assert_eq!(carry.whole(false, 0., 12.), (0, 12));
    }

    #[test]
    fn fractions_add_up_to_what_the_gesture_moved() {
        let mut carry = Carry::default();
        let sent: Vec<_> = (0..10).map(|at| carry.whole(at == 0, 0.3, -0.43)).collect();
        assert_eq!(sent.iter().map(|sent| sent.0).sum::<i32>(), 3);
        assert_eq!(sent.iter().map(|sent| sent.1).sum::<i32>(), -4);
        assert!(sent.iter().any(|sent| sent.0 == 0));
    }

    #[test]
    fn a_new_gesture_starts_from_nothing() {
        let mut carry = Carry::default();
        assert_eq!(carry.whole(true, 0.4, 0.4), (0, 0));
        assert_eq!(carry.whole(true, 0.4, 0.4), (0, 0));
        assert_eq!(carry.whole(false, 0.4, 0.4), (1, 1));
    }
}
