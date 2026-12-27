//! A frame's arrival: `replace` adopts the view's new tree and lets go of the native state of each
//! node it took away, asking of what the frame moved alone.

use super::copies::Scrollers;
use super::*;
use std::collections::HashSet;

/// What a frame moved, as each part of the tree that keeps something by its nodes tells it.
struct Told {
    turn: index::Turn,
    said: moving::Said,
    /// Where what it took stood.
    stood: HashSet<AuthoredPath>,
    /// Where the lists it brought stand.
    lists: Vec<wire::Place>,
}

impl ViewTree {
    /// Takes what the view built for tooltip routes, each with the table
    /// it came with: a content is its own tree, and names its styles in the
    /// table of the frame that brought it, whatever table the tree has by
    /// now. A response is kept by its route while the tree holds that
    /// route, the newest for a route winning, and a response for a route
    /// the tree does not hold is for nothing.
    pub fn tooltip_responses(
        &mut self,
        responses: Vec<(wire::TooltipResponse, wire::Styles)>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for (response, styles) in responses {
            if !self.index.holds_route(response.request) {
                continue;
            }
            let Some(content) = response.content else {
                changed |= self.tooltips.remove(&response.request).is_some();
                continue;
            };
            let same = self.tooltips.get(&response.request).is_some_and(|held| {
                held.character_index == response.character_index
                    && *held.content == *content
                    && styles.extends(held.styles.wire())
            });
            if same {
                continue;
            }
            self.tooltips.insert(
                response.request,
                TooltipContent {
                    character_index: response.character_index,
                    content: Arc::new(*content),
                    styles: super::DrawnStyles::new(styles),
                },
            );
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// The view's new tree and its style table, with the asks for an edit
    /// the host still holds for it (target and the revision each read): a
    /// field's edit log is kept from the oldest ask on it.
    pub fn replace(
        &mut self,
        tree: impl Into<Tree>,
        asked: &[(wire::WidgetTarget, u64)],
        cx: &mut Context<Self>,
    ) {
        let tree = tree.into();
        let moved = wire::Moved::between(&self.tree, &tree.held);
        self.replace_moved(tree, asked, &moved, cx)
    }

    /// [`Self::replace`], where `moved` says what the frames since the tree drawn now did to it:
    /// nothing else of the tree is asked for.
    pub fn replace_moved(
        &mut self,
        tree: Tree,
        asked: &[(wire::WidgetTarget, u64)],
        moved: &wire::Moved,
        cx: &mut Context<Self>,
    ) {
        let Tree {
            held: now,
            styles,
            given,
            is_boxed,
        } = tree;
        let is_another_table = !styles.extends(self.styles.wire());
        super::rerenders::arrived(self.supplies.perf_key, moved, &styles, self.styles.wire());
        let over_the_rest = self.index.over_the_rest();
        let was_boxed = std::mem::replace(&mut self.is_boxed, is_boxed);
        let mut drawn = self.styles.clone();
        drawn.follow(styles);
        let was_styled = std::mem::replace(&mut self.styles, drawn);
        let was = std::mem::replace(&mut self.tree, now.clone());

        let Told {
            turn,
            said,
            mut stood,
            lists,
        } = self.takes_what_moved(&was, moved, &given, cx);

        let typed = self.typed_in_what_left(&stood, cx);
        let page = super::page_motion::shown(&now, &self.index);
        let turned = self.turn_page(page, &was, &was_styled, &typed, cx);
        self.frames_go_with_the_page_beside(cx);
        let _asking = turned.is_some().then(|| gpui_kit::asking("open"));
        if self.loses_a_handle(&was, &stood, &turn) {
            self.names_heirs(&was, &was_styled, &turn.stood, cx);
        }
        self.sheets_leave(&was, &was_styled, &stood, &typed, cx);
        let copies = self.copies_over();
        stood.extend(self.kept_within(&copies));
        for path in &stood {
            self.lets_go(path);
        }
        for id in &turn.focus_ids {
            self.view_focus_targets.remove(id);
        }
        if !copies.is_empty() {
            let index = &self.index;
            (self.view_focus_targets).retain(|id, _| index.has_focus_id(*id));
        }
        for route in &turn.routes {
            self.tooltips.remove(route);
        }
        self.fields_stand(&stood, asked);
        let asks_every_scroller = is_another_table | turned.is_some();
        let scrollers = match asks_every_scroller {
            true => self.scrollers_let_go(&self.scrollers()),
            false => self.scrollers_let_go(&stood),
        };
        self.settles_no_scroller_let_go();
        let let_go = self.holding.take_if(|holding| !holding.lasts(&now));
        self.webs.retain(&self.placed);
        self.media.retain(&self.placed);
        self.videos.retain(&self.placed);
        self.sounds.retain(&self.placed);
        self.calls.retain(&self.placed);
        self.unfolds_arrive(&was, cx);
        self.lists_arrive(
            &was,
            moved,
            &lists,
            &given,
            turned.as_ref(),
            is_another_table,
        );

        let leaving = self.leaving.as_ref().map(|leaving| leaving.path.clone());
        let slid_off = turned.map(|turned| turned.slid_off);
        let frame = moving::Frame {
            was: &was,
            was_styled: &was_styled,
            typed: &typed,
            now: &now,
            moved,
            said,
        };
        let brought = self.motions.arrived(
            frame,
            slid_off.into_iter().chain(leaving).collect(),
            || boundary::holds(&self.root_owner, &self.owners),
            self.text_scale,
        );
        self.copies_take(scrollers);
        for path in &stood {
            if now.at(path).is_none() {
                self.motions.forgets(path);
            }
            let (is_owner, unnamed) = (self.is_owner(path), self.index.going_on_in(path).count());
            self.places.keep(path, is_owner, unnamed);
        }
        for copy in &copies {
            self.motions.forgets_within(copy, &now);
        }

        let mut touched = self.arrived(&was, &was_styled, moved);
        touched.extend(self.owners_below(&brought));
        touched.extend(self.motions.just_left());
        let stays = |path: &AuthoredPath| moving::holds(&was, path) && moving::holds(&now, path);
        touched.extend(turn.exits.into_iter().filter(stays));
        touched.extend(self.openers_of(&turn.walked));
        touched.extend(let_go.map(super::sensors::Holding::into_path));
        touched.extend(self.page_yet_to_move());
        touched.extend(self.stands_again.keys().cloned());
        touched.extend(self.find_title_row());
        touched.extend(self.run_placed(cx));
        self.took_a_frame = true;
        self.went_down = None;
        self.touch_all(&touched, cx);
        let lies_over_it =
            self.leaving.is_some() || self.tip.is_some() || self.motions.go_over_it();
        let is_drawn_otherwise =
            was_boxed != is_boxed || over_the_rest != self.index.over_the_rest();
        let is_whole = touched.is_empty() || lies_over_it || is_drawn_otherwise;
        if is_whole {
            cx.notify();
        }
    }

    /// Goes once through what the frame took from the tree before and once through what it brought.
    /// Whatever the tree keeps by its nodes hears of each of them here, so that one more thing kept
    /// is no more walks.
    fn takes_what_moved(
        &mut self,
        was: &wire::Held,
        moved: &wire::Moved,
        given: &Given,
        cx: &mut Context<Self>,
    ) -> Told {
        let now = self.tree.clone();
        let mut turning = index::Turning::default();
        let mut said = moving::Said::default();
        let mut stood: HashSet<AuthoredPath> = HashSet::new();
        moved.each_in(was, &mut |place, node| {
            self.index.leaves(place, node, &mut turning);
            self.placed.left(node, &place.path);
            self.motions.leaves(&now, place, node, &mut said);
            if !stood.contains(&place.path) {
                stood.insert(place.path.clone());
            }
        });
        let mut lists = Vec::new();
        moved.each_in(&now, &mut |place, node| {
            self.index.comes(&now, place, node, &mut turning);
            self.placed.found(node, &place.path);
            self.webs.heard(node, &place.path, given, cx);
            self.motions.comes(was, place, node, &mut said);
            let is_a_list = variable_list::is_a_list(node);
            lists.extend(is_a_list.then(|| place.clone()));
        });
        self.placed.turns(&now, given);
        Told {
            turn: self.index.turns(turning),
            said,
            stood,
            lists,
        }
    }

    /// Whether what took the keys in `was` at one of `paths`, or by a view's handle that is gone,
    /// has them no more.
    fn loses_a_handle(
        &self,
        was: &wire::Held,
        paths: &HashSet<AuthoredPath>,
        turn: &index::Turn,
    ) -> bool {
        let has_links = |tree: &wire::Held, path: &AuthoredPath| {
            let mut found = false;
            tree.each_own(path, &mut |_, node| found |= heirs::has_links(node));
            found
        };
        let loses_links = |path: &AuthoredPath| has_links(was, path) & !has_links(&self.tree, path);
        let loses = |path: &AuthoredPath| {
            let node = self.tree.find(path);
            let target = self.focus_targets.get(path);
            target.is_some_and(|(kind, _)| !takes_focus(node, *kind))
                || (self.fields.contains_key(path) && !is_a_field(node))
        };
        paths.iter().any(|path| loses(path) || loses_links(path))
            || (turn.focus_ids.iter()).any(|id| self.view_focus_targets.contains_key(id))
    }

    /// Lets go of what is kept at `path` for a node that is not there, or is another kind of node
    /// now.
    fn lets_go(&mut self, path: &AuthoredPath) {
        let node = self.tree.find(path);
        (self.focus_targets).take_if_at(path, |(kind, _)| !takes_focus(node, *kind));
        (self.fields).take_if_at(path, |_| !is_a_field(node));
        let is_a_handle = matches!(node, Some(wire::Node::ResizeHandle { .. }));
        (self.drags).take_if_at(path, |_| !is_a_handle);
        let is_a_sensor = matches!(node, Some(wire::Node::Sensor { .. }));
        (self.sensors).take_if_at(path, |_| !is_a_sensor);
        (self.hearers).take_if_at(path, |_| !node.is_some_and(keys::hears));
        (self.sheets).take_if_at(path, |_| !is_a_sheet(node));
        if !node.is_some_and(heirs::is_a_dialog) {
            self.dialogs_without_keys.remove(path);
            let closed = self.dialogs.remove(path);
            let opener = closed.and_then(|dialog| Some((dialog.entry, dialog.opener?)));
            self.opener = opener.or(self.opener.take());
        }
    }

    /// Tells the fields at `paths`, and those an edit is asked of, the revision each has now.
    fn fields_stand(&mut self, paths: &HashSet<AuthoredPath>, asked: &[(wire::WidgetTarget, u64)]) {
        let targets = asked.iter().map(|(target, _)| target);
        let paths: HashSet<&AuthoredPath> = paths.iter().chain(targets).collect();
        for path in paths {
            let Some(wire::Node::Field { revision, .. }) = self.tree.find(path) else {
                continue;
            };
            let Some(field) = self.fields.get_mut(path) else {
                continue;
            };
            let of_it = asked.iter().filter(|(target, _)| target == path);
            field.frame(*revision, of_it.map(|(_, revision)| *revision).min());
        }
    }

    /// Takes down each sheet at `paths` that the view dropped.
    fn sheets_leave(
        &mut self,
        was: &wire::Held,
        styles: &DrawnStyles,
        paths: &HashSet<AuthoredPath>,
        typed: &super::copies::Typed,
        cx: &App,
    ) {
        for path in paths {
            let node = self.tree.find(path);
            let Some(state) = self.sheets.take_if_at(path, |_| !is_a_sheet(node)) else {
                continue;
            };
            let sheet = was.find(path).filter(|_| state.moves());
            let leaving = sheet.and_then(|sheet| state.leave(sheet, styles, path, typed, cx));
            self.copies.extend(leaving.as_ref().map(|_| path.clone()));
            self.leaving = leaving.or(self.leaving.take());
        }
    }

    pub(super) fn scrollers(&self) -> HashSet<AuthoredPath> {
        let lists = (self.uniform_lists.keys()).chain(self.variable_lists.keys());
        self.scrolls.keys().chain(lists).cloned().collect()
    }

    /// Lets go of each scroller at `paths` that is none any more.
    fn scrollers_let_go(&mut self, paths: &HashSet<AuthoredPath>) -> Scrollers {
        let tree = self.tree.clone();
        let mut let_go = Scrollers::default();
        for path in paths {
            let node = tree.find(path);
            if !node.is_some_and(|node| self.scrolls_here(node)) {
                (let_go.scrolls).extend(self.scrolls.remove_entry(path));
            }
            if !matches!(node, Some(wire::Node::UniformList { .. })) {
                (let_go.uniform_lists).extend(self.uniform_lists.remove_entry(path));
            }
            if !matches!(node, Some(wire::Node::List { .. })) {
                (let_go.variable_lists).extend(self.variable_lists.remove_entry(path));
            }
        }
        let_go
    }

    fn scrolls_here(&self, node: &wire::Node) -> bool {
        match node {
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(_), style, ..
            }) => super::layout::bar_axis(&self.styles[*style]).is_some(),
            wire::Node::Embed { flows, .. } => !flows,
            wire::Node::Sheet { .. } => true,
            _ => false,
        }
    }
}

fn takes_focus(node: Option<&wire::Node>, kind: std::mem::Discriminant<wire::Node>) -> bool {
    node.is_some_and(|node| std::mem::discriminant(node) == kind)
}

pub(super) fn is_a_field(node: Option<&wire::Node>) -> bool {
    matches!(node, Some(wire::Node::Field { .. }))
}

fn is_a_sheet(node: Option<&wire::Node>) -> bool {
    matches!(node, Some(wire::Node::Sheet { .. }))
}

/// What a tree keeps by path.
trait Kept<V> {
    /// Takes out what is kept at `path`, if `is_let_go` says so of it.
    fn take_if_at(&mut self, path: &AuthoredPath, is_let_go: impl FnOnce(&V) -> bool) -> Option<V>;
}

impl<V> Kept<V> for HashMap<AuthoredPath, V> {
    fn take_if_at(&mut self, path: &AuthoredPath, is_let_go: impl FnOnce(&V) -> bool) -> Option<V> {
        let is_kept = !is_let_go(self.get(path)?);
        match is_kept {
            true => None,
            false => self.remove(path),
        }
    }
}
