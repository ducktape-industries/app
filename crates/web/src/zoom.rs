//! The app's zoom on a page: CEF's level for the app's scale, and a trackpad
//! pinch as the ctrl+wheel a page reads, as a browser hands it on.

pub(crate) fn level(factor: f64) -> f64 {
    factor.ln() / 1.2f64.ln()
}

const WHEEL: f64 = 200.;

pub(crate) fn wheel(magnification: f32) -> i32 {
    (WHEEL * f64::from(magnification).ln_1p()).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEAR: f64 = 1e-6;

    #[test]
    fn chromiums_level_is_the_factors_power_of_one_point_two() {
        assert!(level(1.).abs() < NEAR);
        assert!((level(1.2) - 1.).abs() < NEAR);
        assert!((level(1. / 1.44) + 2.).abs() < NEAR);
    }

    #[test]
    fn a_pinch_goes_to_the_page_as_a_wheel_of_its_magnification() {
        assert_eq!(wheel(0.), 0);
        assert_eq!(wheel(0.1), 19);
        assert_eq!(wheel(-0.1), -21);
        let back = |delta: i32| (f64::from(delta) / WHEEL).exp() - 1.;
        assert!((back(wheel(0.1)) - 0.1).abs() < 0.005);
        assert!((back(wheel(-0.1)) + 0.1).abs() < 0.005);
    }
}
