//! The app's zoom on a page: CEF's level for the app's scale, the scale told to the page as
//! `--ducktape-zoom` on its root element, and a trackpad pinch as the ctrl+wheel a page reads.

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
    fn a_pinch_goes_to_the_page_as_a_wheel_of_its_magnification() {
        assert_eq!(wheel(0.), 0);
        assert_eq!(wheel(0.1), 19);
        assert_eq!(wheel(-0.1), -21);
        let back = |delta: i32| (f64::from(delta) / WHEEL).exp() - 1.;
        assert!((back(wheel(0.1)) - 0.1).abs() < 0.005);
        assert!((back(wheel(-0.1)) + 0.1).abs() < 0.005);
    }
}
