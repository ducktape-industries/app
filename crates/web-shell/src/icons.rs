//! The page's icons: gpui-kit's whole catalog embedded, as the desktop embeds it, so an icon draws on the first
//! frame it is asked for and one the catalog lacks is none.

use gpui_kit::{AssetSource, SharedString};
use std::borrow::Cow;

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

pub struct PageIcons;

impl AssetSource for PageIcons {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        let found = ICONS.binary_search_by(|(name, _)| (*name).cmp(path)).ok();
        Ok(found.map(|at| Cow::Borrowed(ICONS[at].1)))
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::PageIcons;
    use gpui_kit::AssetSource as _;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn an_icon_the_catalog_holds_is_there_at_once_and_one_it_lacks_is_none() {
        let house = PageIcons.load("icons/house.svg").unwrap().unwrap();
        assert!(
            house.starts_with(b"<svg"),
            "{:?}",
            String::from_utf8_lossy(&house[..16])
        );
        assert!(PageIcons.load("icons/waves.svg").unwrap().is_none());
        assert!(
            PageIcons
                .list("icons/")
                .unwrap()
                .contains(&"icons/compass.svg".into())
        );
    }
}
