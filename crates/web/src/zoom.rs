//! The app's zoom on a page: CEF's level for the app's scale, the scale told to the page as
//! `--ducktape-zoom` on its root element, and a trackpad pinch as the ctrl+wheel Chromium makes of one.

pub(crate) fn level(factor: f64) -> f64 {
    factor.ln() / 1.2f64.ln()
}

pub(crate) fn told(factor: f64) -> String {
    format!(
        "(()=>{{const put=()=>document.documentElement.style.setProperty('--ducktape-zoom','{factor}');\
if(document.documentElement){{put();return}}\
new MutationObserver((_,seen)=>{{if(document.documentElement){{put();seen.disconnect()}}}})\
.observe(document,{{childList:true}})}})()"
    )
}

pub(crate) fn tell(frame: &cef::Frame, factor: f64) {
    use cef::ImplFrame as _;
    frame.execute_java_script(Some(&told(factor).as_str().into()), None, 0);
}

const WHEEL: f64 = 100.;

pub(crate) fn wheel(magnification: f32) -> f64 {
    WHEEL * f64::from(magnification).ln_1p()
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
    fn the_page_is_told_the_apps_scale_as_a_root_property() {
        let script = told(1.25);
        assert!(script.contains("style.setProperty('--ducktape-zoom','1.25')"));
        assert!(told(1.).contains("'--ducktape-zoom','1')"));
    }

    #[test]
    fn a_page_told_before_its_root_exists_is_told_once_the_root_appears() {
        let script = told(2.);
        assert!(script.starts_with("(()=>{"));
        assert!(script.contains("if(document.documentElement){put();return}"));
        assert!(script.contains(".observe(document,{childList:true})"));
        assert!(script.ends_with("})()"));
    }

    #[test]
    fn a_pinch_goes_to_the_page_as_chromiums_wheel_of_its_magnification() {
        assert!(wheel(0.).abs() < NEAR);
        assert!((wheel(0.1) - 100. * 1.1f64.ln()).abs() < NEAR);
        assert!((wheel(-0.1) - 100. * 0.9f64.ln()).abs() < NEAR);
    }

    #[test]
    fn a_whole_pinch_scales_the_page_as_the_fingers_scaled() {
        let steps = [
            -0.013f32, -0.021, -0.008, -0.034, -0.002, -0.017, -0.026, -0.011,
        ];
        for repeat in [1, 10, 40] {
            let mut carry = crate::wheel::Carry::default();
            let mut fingers = 1f64;
            let mut sent = 0;
            for (at, &step) in steps.iter().cycle().take(steps.len() * repeat).enumerate() {
                fingers *= 1. + f64::from(step);
                sent += carry.whole(at == 0, 0., wheel(step)).1;
            }
            let page = (f64::from(sent) / WHEEL).exp();
            assert!((page / fingers - 1.).abs() < 0.006);
        }
    }
}
