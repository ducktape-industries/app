//! The artifact sheets open on the phone, by ticket: each keeps the zip hold and the follower of the
//! document it shows, and moves both when the sheet commits another address.
use std::collections::BTreeMap;

pub(crate) struct Sheets<Held, Follower> {
    open: BTreeMap<u64, Sheet<Held, Follower>>,
}

pub(crate) struct Sheet<Held, Follower> {
    address: String,
    _held: Option<Held>,
    _follower: Option<Follower>,
}

impl<Held, Follower> Sheets<Held, Follower> {
    pub(crate) const fn new() -> Self {
        Self {
            open: BTreeMap::new(),
        }
    }

    pub(crate) fn opened(
        &mut self,
        ticket: u64,
        address: &str,
        held: Option<Held>,
        follower: Option<Follower>,
    ) {
        let sheet = Sheet {
            address: address.to_owned(),
            _held: held,
            _follower: follower,
        };
        self.open.insert(ticket, sheet);
    }

    pub(crate) fn committed(
        &mut self,
        ticket: u64,
        address: &str,
        moved: impl FnOnce(&str) -> (Option<Held>, Option<Follower>),
    ) {
        let Some(sheet) = self.open.get_mut(&ticket) else {
            return;
        };
        if sheet.address == address {
            return;
        }
        let (held, follower) = moved(address);
        *sheet = Sheet {
            address: address.to_owned(),
            _held: held,
            _follower: follower,
        };
    }

    pub(crate) fn closed(&mut self, ticket: u64) -> Option<Sheet<Held, Follower>> {
        self.open.remove(&ticket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    const PLAN: &str = "duck://duckpond-live/files/live/plan.html";
    const SITE: &str = "duck://duckpond-live/files/live/site.zip/index.html";

    type Heard = Rc<RefCell<Vec<String>>>;

    struct Probe(String, Heard);

    impl Drop for Probe {
        fn drop(&mut self) {
            self.1.borrow_mut().push(format!("un{}", self.0));
        }
    }

    fn probe(heard: &Heard, what: &str, address: &str) -> Option<Probe> {
        let said = format!("{what}:{address}");
        heard.borrow_mut().push(said.clone());
        Some(Probe(said, heard.clone()))
    }

    fn opened(heard: &Heard) -> Sheets<Probe, Probe> {
        let mut sheets = Sheets::new();
        let (held, follower) = (probe(heard, "hold", PLAN), probe(heard, "follow", PLAN));
        sheets.opened(7, PLAN, held, follower);
        heard.borrow_mut().clear();
        sheets
    }

    fn moved(heard: &Heard) -> impl FnOnce(&str) -> (Option<Probe>, Option<Probe>) + '_ {
        |address| {
            let held = probe(heard, "hold", address);
            (held, probe(heard, "follow", address))
        }
    }

    #[test]
    fn a_sheet_that_commits_another_file_follows_that_file_and_lets_go_of_the_first() {
        let heard = Heard::default();
        let mut sheets = opened(&heard);
        sheets.committed(7, SITE, moved(&heard));
        assert_eq!(
            *heard.borrow(),
            [
                format!("hold:{SITE}"),
                format!("follow:{SITE}"),
                format!("unhold:{PLAN}"),
                format!("unfollow:{PLAN}"),
            ]
        );
        heard.borrow_mut().clear();
        drop(sheets.closed(7));
        assert_eq!(
            *heard.borrow(),
            [format!("unhold:{SITE}"), format!("unfollow:{SITE}")]
        );
    }

    #[test]
    fn a_sheet_that_commits_the_address_it_shows_again_keeps_its_hold_and_follower() {
        let heard = Heard::default();
        let mut sheets = opened(&heard);
        sheets.committed(7, PLAN, moved(&heard));
        assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
        drop(sheets.closed(7));
        assert_eq!(
            *heard.borrow(),
            [format!("unhold:{PLAN}"), format!("unfollow:{PLAN}")]
        );
    }

    #[test]
    fn a_closed_sheet_follows_nothing_it_commits_after() {
        let heard = Heard::default();
        let mut sheets = opened(&heard);
        drop(sheets.closed(7));
        heard.borrow_mut().clear();
        sheets.committed(7, SITE, moved(&heard));
        assert!(heard.borrow().is_empty(), "{:?}", heard.borrow());
    }
}
