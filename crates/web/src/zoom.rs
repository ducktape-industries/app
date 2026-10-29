//! How far a page is zoomed: Chromium's preset steps for a key or a
//! button, a pinch's magnification in between, and CEF's level for a factor.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    In,
    Out,
    Reset,
    Pinch(f32),
}

const STEPS: [f64; 17] = [
    0.25,
    1. / 3.,
    0.5,
    2. / 3.,
    0.75,
    0.8,
    0.9,
    1.,
    1.1,
    1.25,
    1.5,
    1.75,
    2.,
    2.5,
    3.,
    4.,
    5.,
];
const NEAR: f64 = 1e-6;

pub(crate) fn zoomed(factor: f64, change: Zoom) -> f64 {
    let (least, most) = (STEPS[0], STEPS[STEPS.len() - 1]);
    let next = match change {
        Zoom::In => STEPS
            .iter()
            .copied()
            .find(|step| *step > factor + NEAR)
            .unwrap_or(most),
        Zoom::Out => STEPS
            .iter()
            .rev()
            .copied()
            .find(|step| *step < factor - NEAR)
            .unwrap_or(least),
        Zoom::Reset => 1.,
        Zoom::Pinch(magnification) => factor * (1. + f64::from(magnification)),
    };
    next.clamp(least, most)
}

pub(crate) fn level(factor: f64) -> f64 {
    factor.ln() / 1.2f64.ln()
}

pub(crate) fn factor(level: f64) -> f64 {
    1.2f64.powf(level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_goes_to_the_next_preset_and_stops_at_the_ends() {
        assert_eq!(zoomed(1., Zoom::In), 1.1);
        assert_eq!(zoomed(1., Zoom::Out), 0.9);
        assert_eq!(zoomed(5., Zoom::In), 5.);
        assert_eq!(zoomed(0.25, Zoom::Out), 0.25);
        assert_eq!(zoomed(3., Zoom::Reset), 1.);
    }

    #[test]
    fn a_pinch_scales_between_the_presets_and_a_step_then_lands_on_one() {
        let pinched = zoomed(1., Zoom::Pinch(0.05));
        assert!((pinched - 1.05).abs() < NEAR);
        assert_eq!(zoomed(pinched, Zoom::In), 1.1);
        assert_eq!(zoomed(pinched, Zoom::Out), 1.);
        assert_eq!(zoomed(4.9, Zoom::Pinch(1.)), 5.);
        assert_eq!(zoomed(0.3, Zoom::Pinch(-0.9)), 0.25);
    }

    #[test]
    fn chromiums_level_is_the_factors_power_of_one_point_two() {
        assert!(level(1.).abs() < NEAR);
        assert!((level(1.2) - 1.).abs() < NEAR);
        assert!((level(1. / 1.44) + 2.).abs() < NEAR);
        for step in STEPS {
            assert!((factor(level(step)) - step).abs() < NEAR);
        }
    }
}
