//! The title row a view marks (`wire::Interactivity::title_row`). The right padding it keeps for a
//! host that floated its controls there is the row's own again, and in the first marked row of the
//! screen a shell that has controls puts them, inside the row (view-wire's README, wire level 94).
use super::*;
use std::{cell::Cell, rc::Rc};

/// An end of a title row, and what a shell puts there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowEnd {
    /// The way back, first in a row that draws none of its own.
    Back,
    /// The program's menu, last in the row.
    More,
}

/// A shell's controls for the row's ends.
pub type RowEnds = Rc<dyn Fn(RowEnd, &App) -> AnyElement>;

/// How far the row has risen, and whether there is one: what a shell draws around it by.
type RowStands = (Option<stays::Risen>, bool);

#[derive(Default)]
pub(super) struct TitleRow {
    pub(super) ends: Option<RowEnds>,
    at: Option<AuthoredPath>,
    pub(super) bar: Option<stays::Bar>,
    pub(super) rising: Option<stays::Rising>,
    told: Cell<Option<(gpui_kit::EntityId, RowStands)>>,
    pub(super) last_drawn: stays::LastDrawn,
}

impl ViewTree {
    pub fn set_row_ends(&mut self, ends: Option<RowEnds>, cx: &mut Context<Self>) {
        self.title_row.ends = ends;
        let mut rows = self.find_title_row();
        rows.extend(self.title_row.at.clone());
        self.touch_all(&rows, cx);
        cx.notify();
    }

    pub fn holds_row_ends(&self) -> bool {
        self.title_row.at.is_some()
    }

    /// `view` draws by where the title row stands, and is drawn again as that changes.
    pub fn tell_of_title_row(&self, view: gpui_kit::EntityId, cx: &App) {
        let stands = (self.risen(cx), self.holds_row_ends());
        self.title_row.told.set(Some((view, stands)));
    }

    pub(super) fn tell_title_row(&self, cx: &mut Context<Self>) {
        let stands = (self.risen(cx), self.holds_row_ends());
        let told = self.title_row.told.get();
        if let Some((view, _)) = told.filter(|(_, told)| *told != stands) {
            App::notify(cx, view);
        }
    }

    pub(super) fn find_title_row(&mut self) -> Vec<AuthoredPath> {
        let at = match self.title_row.ends {
            Some(_) => {
                let rows = self.index.in_the_pane(&self.tree, index::Kind::TitleRow);
                rows.into_iter().next().map(|row| row.path)
            }
            None => None,
        };
        let was = std::mem::replace(&mut self.title_row.at, at.clone());
        let moved = was != at;
        let rows = [was, at].into_iter().flatten();
        let mut rows: Vec<_> = rows.filter(|_| moved).collect();

        let rising = self.title_row.bar.and_then(|_| self.find_rising());
        if self.title_row.rising != rising {
            let was = std::mem::replace(&mut self.title_row.rising, rising.clone());
            let found = [was, rising].into_iter().flatten();
            rows.extend(found.flat_map(stays::Rising::paths));
        }
        rows
    }

    pub(super) fn row_ends(
        &self,
        row: Option<wire::TitleRow>,
        cx: &App,
    ) -> [Option<AnyElement>; 2] {
        let holds_them = self.title_row.at.as_ref() == Some(&self.authored_path);
        match (row, &self.title_row.ends) {
            (Some(row), Some(ends)) if holds_them => [
                (!row.back).then(|| ends(RowEnd::Back, cx)),
                Some(ends(RowEnd::More, cx)),
            ],
            _ => [None, None],
        }
    }
}
