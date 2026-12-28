//! The icons Settings offers: a press wears one, one the phone refuses leaves the last, and they are the ones the app ships.
use super::*;
use crate::os::{HOME_SCREEN, INSTALLED_ICON};
use crate::shell::app_icon::{AppIcon, ICONS};
use std::collections::BTreeSet;

const IOS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../phone/ios");

fn worn() -> String {
    HOME_SCREEN.with(|screen| screen.borrow().icon.clone())
}

fn button(icon: &AppIcon) -> &'static str {
    format!("app-icon/{}", icon.set).leak()
}

#[gpui_kit::test]
fn a_press_wears_an_icon_and_one_refused_leaves_the_last(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    cx.simulate_resize(gpui_kit::size(px(390.), px(3000.)));
    click("tab/account", cx);
    let [first, .., last] = ICONS else {
        panic!("there is nothing to choose among");
    };
    click(button(last), cx);
    assert_eq!(worn(), last.set);
    HOME_SCREEN.with(|screen| screen.borrow_mut().refuses = Some("not now"));
    click(button(first), cx);
    assert_eq!(worn(), last.set);
    let toast = root.read_with(cx, |root, _| root.shared.toast.clone());
    let said = english(toast.read_with(cx, |toast, _| toast.standing().clone()));
    assert_eq!(said, "The app's icon was not changed: not now");
}

#[test]
fn what_settings_offers_is_what_the_app_ships() {
    let offered: BTreeSet<String> = ICONS.iter().map(|icon| icon.set.to_owned()).collect();
    assert_eq!(ICONS[0].set, INSTALLED_ICON);
    let project = std::fs::read_to_string(format!("{IOS}/project.yml")).expect("project.yml");
    let named = |setting: &str| -> Vec<String> {
        let lines = project.lines().map(str::trim);
        let sets = lines.filter_map(|line| line.strip_prefix(setting));
        let sets = sets.flat_map(str::split_whitespace);
        sets.map(str::to_owned).collect()
    };
    let mut built = named("ASSETCATALOG_COMPILER_APPICON_NAME:");
    built.extend(named("ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES:"));
    assert_eq!(built.into_iter().collect::<BTreeSet<_>>(), offered);
    let sets = std::fs::read_dir(format!("{IOS}/Assets.xcassets")).expect("the icon sets");
    let names = sets.map(|set| {
        set.expect("a set")
            .file_name()
            .into_string()
            .expect("a name")
    });
    let drawn = names.filter_map(|name| name.strip_suffix(".appiconset").map(str::to_owned));
    assert_eq!(drawn.collect::<BTreeSet<_>>(), offered);
}
