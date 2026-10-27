//! View data arrivals in the existing performance registry, without diagnostic painting.

use super::wire;
use crate::perf;

pub(super) fn arrived(
    key: Option<perf::Key>,
    root: &wire::Node,
    styles: &wire::Styles,
    previous: &wire::Node,
    previous_styles: &wire::Styles,
) {
    let Some(key) = key.filter(|_| perf::on()) else {
        return;
    };
    let same_definitions = previous_styles.len() <= styles.len()
        && (0..previous_styles.len()).all(|index| {
            let id = wire::StyleId(index as u32);
            styles.get(id) == previous_styles.get(id)
        });
    let unchanged = root == previous && same_definitions;
    perf::count(key, "tree.arrivals", 1);
    if !unchanged {
        perf::count(key, "tree.changes", 1);
    }
}

#[cfg(test)]
mod tests;
