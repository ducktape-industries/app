//! Where the view's scrollers stand at the person's last act on the page, and their standing there again
//! as Back returns to it (`crate::history`), or as the view steps back to it and draws them anew: each
//! until it stands there, the person moves it or the view says where it goes.
use super::*;
use crate::history::{At, Stood};

#[derive(Clone, Copy, Debug)]
pub(super) struct Again {
    at: At,
    put: bool,
}

impl ViewTree {
    pub(crate) fn acted(&mut self) -> bool {
        std::mem::take(&mut self.acted)
    }

    pub(crate) fn stood(&self) -> Stood {
        let mut stood = self.standing_now();
        let waiting = (self.stands_again.iter()).filter(|(path, again)| self.waits(path, **again));
        stood.extend(waiting.map(|(path, again)| (path.clone(), again.at)));
        Stood(stood)
    }

    pub(crate) fn leaves(&mut self) {
        let scrollers = (self.scrolls.keys())
            .chain(self.uniform_lists.keys())
            .chain(self.variable_lists.keys());
        self.settled = scrollers.cloned().collect();
    }

    pub(crate) fn stands_again(&mut self, stood: Stood, cx: &mut Context<Self>) {
        self.stands_again.clear();
        self.stands_as_drawn(stood, cx);
    }

    pub(crate) fn uncovers(&mut self, Stood(mut stood): Stood, cx: &mut Context<Self>) {
        stood.retain(|path, _| !self.settled.contains(path) && self.is_as_it_began(path));
        self.stands_as_drawn(Stood(stood), cx);
    }

    pub(super) fn told_where(&mut self, path: &[wire::ElementIdWire]) {
        self.stands_again.remove(path);
        self.settled.insert(path.to_vec());
        self.lets_go_of(path);
    }

    pub(super) fn settles_no_scroller_let_go(&mut self) {
        let mut settled = std::mem::take(&mut self.settled);
        settled.retain(|path| {
            self.scrolls.contains_key(path)
                || self.uniform_lists.contains_key(path)
                || self.variable_lists.contains_key(path)
        });
        self.settled = settled;
    }

    fn stands_as_drawn(&mut self, Stood(stood): Stood, cx: &mut Context<Self>) {
        let again = |(path, at)| (path, Again { at, put: false });
        let paths: Vec<AuthoredPath> = stood.keys().cloned().collect();
        self.stands_again.extend(stood.into_iter().map(again));
        self.touch_all(&paths, cx);
    }

    fn standing_now(&self) -> HashMap<AuthoredPath, At> {
        let scrollers = self.scrolls.iter().map(|(path, scroller)| {
            let at = match self.is_at_its_end(path) {
                true => At::End,
                false => at_offset(&scroller.handle),
            };
            (path.clone(), at)
        });
        let uniform = self.uniform_lists.iter().map(|(path, list)| {
            let at = at_offset(&list.scroll.0.borrow().base_handle);
            (path.clone(), at)
        });
        let variable = self.variable_lists.iter().map(|(path, list)| {
            let top = list.state.logical_scroll_top();
            let at = match list.state.is_following_tail() {
                true => At::End,
                false => At::Row {
                    index: top.item_ix,
                    within: f32::from(top.offset_in_item),
                },
            };
            (path.clone(), at)
        });
        scrollers.chain(uniform).chain(variable).collect()
    }

    fn is_at_its_end(&self, path: &AuthoredPath) -> bool {
        self.follows.get(path).is_some_and(|it| it.following)
    }

    fn is_as_it_began(&self, path: &AuthoredPath) -> bool {
        let is_at_the_top = |handle: ScrollHandle| handle.offset() == Point::default();
        let list = self.variable_lists.get(path);
        let scroller = self.handle_at(path).is_none_or(is_at_the_top);
        (scroller || self.is_at_its_end(path)) && list.is_none_or(VariableList::is_as_it_began)
    }

    fn handle_at(&self, path: &AuthoredPath) -> Option<ScrollHandle> {
        let scroller = (self.scrolls.get(path)).map(|scroller| scroller.handle.clone());
        scroller.or_else(|| {
            let list = self.uniform_lists.get(path)?;
            Some(list.scroll.0.borrow().base_handle.clone())
        })
    }

    fn waits(&self, path: &AuthoredPath, again: Again) -> bool {
        let is_moved = match (again.at, self.handle_at(path)) {
            (At::Offset { x, y }, Some(handle)) => {
                handle.offset() != nearest(&handle, point(px(x), px(y)))
            }
            _ => (self.variable_lists.get(path)).is_some_and(VariableList::is_moved),
        };
        !(again.put && is_moved)
    }

    pub(super) fn stand_scroller_again(&mut self, path: &AuthoredPath) {
        let Some(again) = self.stands_again.get(path).copied() else {
            return;
        };
        let Some(handle) = self.handle_at(path) else {
            return;
        };
        let At::Offset { x, y } = again.at else {
            self.stands_again.remove(path);
            if again.at == At::End {
                self.follow_end(path);
            }
            return;
        };
        let to = point(px(x), px(y));
        let is_there = again.put && handle.offset() == to;
        if is_there || !self.waits(path, again) {
            self.stands_again.remove(path);
            return;
        }
        self.follows.remove(path);
        handle.set_offset(to);
        self.is_put(path, again.at);
    }

    pub(super) fn stand_list_again(&mut self, path: &AuthoredPath) {
        let Some(again) = self.stands_again.get(path).copied() else {
            return;
        };
        let Some(list) = self.variable_lists.get(path) else {
            return;
        };
        let At::Row { index, within } = again.at else {
            if again.at == At::End {
                list.state.scroll_to_end();
            }
            self.stands_again.remove(path);
            return;
        };
        if !self.waits(path, again) {
            self.stands_again.remove(path);
            return;
        }
        list.moved.set(false);
        let sent = self.tree.find(path);
        let is_here = sent.is_some_and(|list| variable_list::row(list, index).is_some());
        match index < list.state.item_count() {
            true => list.state.scroll_to(gpui_kit::ListOffset {
                item_ix: index,
                offset_in_item: px(within),
            }),
            false => list.rest(),
        }
        match is_here {
            true => _ = self.stands_again.remove(path),
            false => self.is_put(path, again.at),
        }
    }

    fn is_put(&mut self, path: &AuthoredPath, at: At) {
        self.stands_again
            .insert(path.clone(), Again { at, put: true });
    }
}

fn at_offset(handle: &ScrollHandle) -> At {
    let offset = handle.offset();
    At::Offset {
        x: offset.x.into(),
        y: offset.y.into(),
    }
}

fn nearest(handle: &ScrollHandle, to: Point<Pixels>) -> Point<Pixels> {
    let furthest = handle.max_offset();
    point(
        to.x.clamp(-furthest.x, px(0.)),
        to.y.clamp(-furthest.y, px(0.)),
    )
}
