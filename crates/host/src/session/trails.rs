//! What the items its panes show, or may turn to, sit within on one network, as its slot views hand it
//! (`slot.trails`): one set of rows per slot view, written by `Seats` from those views' intents and
//! let go with their seats, read by each pane's title strip.
use gpui_kit::Context;
use std::collections::BTreeMap;
use view_wire::methods::Trail;

/// One slot view's rows by the pair a pane strip asks with: program, then item.
type Named = BTreeMap<String, BTreeMap<String, Vec<String>>>;

#[derive(Default)]
pub struct Trails {
    by_seat: BTreeMap<u64, Named>,
}

impl Trails {
    /// The names an item sits within, outermost first; none when no slot view names it.
    pub fn within(&self, program: &str, item: &str) -> &[String] {
        (self.by_seat.values())
            .find_map(|named| named.get(program)?.get(item))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn set(&mut self, seat: u64, rows: Vec<Trail>, cx: &mut Context<Self>) {
        let mut named = Named::new();
        for Trail {
            program,
            item,
            within,
        } in rows
        {
            named.entry(program).or_default().insert(item, within);
        }
        if self.by_seat.get(&seat) == Some(&named) {
            return;
        }
        self.by_seat.insert(seat, named);
        cx.notify();
    }

    pub(super) fn forget(&mut self, seat: u64, cx: &mut Context<Self>) {
        if self.by_seat.remove(&seat).is_some() {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};

    fn trail(item: &str, within: &[&str]) -> Trail {
        Trail {
            program: "chat".into(),
            item: item.into(),
            within: within.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    #[gpui_kit::test]
    fn a_slot_views_rows_name_its_items_until_its_seat_goes(cx: &mut TestAppContext) {
        let trails = cx.new(|_| Trails::default());
        let (seen, _observing) = crate::session::tests::notifies(&trails, cx);
        let rows = vec![trail("general", &["Specs", "Rooms"])];
        trails.update(cx, |trails, cx| trails.set(7, rows.clone(), cx));
        assert_eq!(seen.get(), 1);
        trails.update(cx, |trails, cx| trails.set(7, rows, cx));
        assert_eq!(seen.get(), 1, "the same rows again move nothing");
        trails.read_with(cx, |trails, _| {
            assert_eq!(trails.within("chat", "general"), ["Specs", "Rooms"]);
            assert!(trails.within("chat", "notes").is_empty());
        });
        trails.update(cx, |trails, cx| trails.forget(7, cx));
        assert_eq!(seen.get(), 2);
        trails.read_with(cx, |trails, _| {
            assert!(
                trails.within("chat", "general").is_empty(),
                "a seat gone takes its rows"
            );
        });
    }
}
