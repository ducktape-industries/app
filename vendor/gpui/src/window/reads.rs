//! What a window's drawings read. A view that keeps its drawing holds what that read, for as long as it
//! keeps it, and so does each deferred draw; the window holds what the rest of it read. What is held is
//! counted here, so a frame costs what it drew and nothing for what it kept.

use super::Window;
use crate::EntityId;
use gpui_util::collections::{FxHashMap, FxHashSet};
use std::{cell::RefCell, mem, rc::Rc};

/// What the frame that a window shows was drawn from.
#[derive(Clone, Default)]
pub(crate) struct Shown(Rc<RefCell<Counted>>);

#[derive(Default)]
struct Counted {
    entities: FxHashMap<EntityId, Count>,
    /// Those that some drawing began to hold, or the last one let go, since the frame shown was drawn.
    turned: Vec<EntityId>,
}

#[derive(Default)]
struct Count {
    drawings: usize,
    is_shown: bool,
}

/// What one drawing read, for as long as the drawing is kept.
pub(crate) struct Reads {
    entities: FxHashSet<EntityId>,
    shown: Shown,
}

impl Shown {
    /// Whether what the window shows was drawn from `entity`.
    pub(crate) fn holds(&self, entity: EntityId) -> bool {
        let counted = self.0.borrow();
        (counted.entities.get(&entity)).is_some_and(|count| count.is_shown)
    }

    pub(crate) fn entities(&self) -> Vec<EntityId> {
        self.0.borrow().entities.keys().copied().collect()
    }

    /// `entity` was released: whoever holds it still hears of it no more.
    pub(crate) fn forget(&self, entity: EntityId) {
        self.0.borrow_mut().entities.remove(&entity);
    }

    /// The frame that was drawn last is the one shown.
    fn settle(&self) {
        let counted = &mut *self.0.borrow_mut();
        for entity in mem::take(&mut counted.turned) {
            let Some(count) = counted.entities.get_mut(&entity) else {
                continue;
            };
            count.is_shown = count.drawings > 0;
            if !count.is_shown {
                counted.entities.remove(&entity);
            }
        }
    }

    fn take_in(&self, entity: EntityId) {
        let counted = &mut *self.0.borrow_mut();
        let count = counted.entities.entry(entity).or_default();
        count.drawings += 1;
        if count.drawings == 1 {
            counted.turned.push(entity);
        }
    }

    fn let_go(&self, entity: EntityId) {
        let counted = &mut *self.0.borrow_mut();
        let Some(count) = counted.entities.get_mut(&entity) else {
            return;
        };
        count.drawings -= 1;
        if count.drawings == 0 {
            counted.turned.push(entity);
        }
    }
}

impl Reads {
    pub(crate) fn holds(&self, entity: EntityId) -> bool {
        self.entities.contains(&entity)
    }

    /// All it read that is not released.
    pub(crate) fn entities(&self) -> FxHashSet<EntityId> {
        let counted = self.shown.0.borrow();
        let is_counted = |entity: &&EntityId| counted.entities.contains_key(*entity);
        self.entities.iter().filter(is_counted).copied().collect()
    }

    pub(crate) fn take_in(&mut self, entities: FxHashSet<EntityId>) {
        for entity in entities {
            if self.entities.insert(entity) {
                self.shown.take_in(entity);
            }
        }
    }
}

impl Clone for Reads {
    fn clone(&self) -> Self {
        let mut reads = Self {
            entities: FxHashSet::default(),
            shown: self.shown.clone(),
        };
        reads.take_in(self.entities());
        reads
    }
}

impl Drop for Reads {
    fn drop(&mut self) {
        for entity in &self.entities {
            self.shown.let_go(*entity);
        }
    }
}

impl Window {
    /// What a drawing of this window that is kept read.
    pub(crate) fn reads(&self, entities: FxHashSet<EntityId>) -> Reads {
        let mut reads = Reads {
            entities: FxHashSet::default(),
            shown: self.reuse.shown.clone(),
        };
        reads.take_in(entities);
        reads
    }

    /// The frame just drawn is the one shown.
    pub(super) fn settle_reads(&self) {
        self.reuse.shown.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(shown: &Shown, entities: &[EntityId]) -> Reads {
        let mut reads = Reads {
            entities: FxHashSet::default(),
            shown: shown.clone(),
        };
        reads.take_in(entities.iter().copied().collect());
        reads
    }

    #[test]
    fn an_entity_is_shown_from_the_frame_that_first_reads_it_to_the_one_that_reads_it_no_more() {
        let shown = Shown::default();
        let [one, other] = [1, 2].map(EntityId::from);
        let row = reads(&shown, &[one, other]);
        assert!(
            !shown.holds(one),
            "the frame it is read for is not shown yet"
        );
        shown.settle();
        assert!(shown.holds(one) && shown.holds(other));

        let again = row.clone();
        drop(row);
        shown.settle();
        assert!(shown.holds(one), "another drawing holds it");

        let drawn_anew = reads(&shown, &[one]);
        drop(again);
        assert!(shown.holds(other), "the frame shown was drawn from it");
        shown.settle();
        assert!(shown.holds(one) && !shown.holds(other));
        drop(drawn_anew);
        shown.settle();
        assert!(shown.entities().is_empty());
    }

    #[test]
    fn a_released_entity_is_not_shown_whoever_holds_it() {
        let shown = Shown::default();
        let one = EntityId::from(1);
        let row = reads(&shown, &[one]);
        shown.settle();
        shown.forget(one);
        assert!(!shown.holds(one));
        let again = row.clone();
        drop(row);
        shown.settle();
        assert!(!shown.holds(one));
        drop(again);
        shown.settle();
        assert!(shown.entities().is_empty());
    }
}
