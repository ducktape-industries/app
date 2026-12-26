//! What each pane of one window draws, derived at the top: its place and ink (`PaneDrawn`), its title strip's
//! words (`StripDrawn`), where a title says more than the program's own name (`beside`), and the link it shows.
//! One set per pane, made the first time a pane's views ask and let go once the pane leaves the desk.
use super::{Desk, Notifications, Prefs, Rail, Slice};
use crate::shell::{WindowKind, panes};
use crate::ui::layout::{Content, Frame, Pane};
use ducktape_host::locale::Words;
use ducktape_host::session::{Derived, Reads, Trails};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};
use std::collections::BTreeMap;

/// A pane's place on its desk, its words and the ink it is drawn in.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct PaneDrawn {
    pub(crate) here: bool,
    pub(crate) index: usize,
    pub(crate) content: Content,
    pub(crate) title: Option<String>,
    pub(crate) label: Words,
    pub(crate) frame: Option<Frame>,
    pub(crate) on_desk: bool,
    pub(crate) strip_grows: bool,
    pub(crate) dark: bool,
}

/// A place of a split that shows one of them at a time, by the pane it shows.
#[derive(Clone, PartialEq)]
pub(crate) struct TabDrawn {
    pub(crate) index: usize,
    pub(crate) instance: u64,
    pub(crate) content: Content,
    pub(crate) label: Words,
    pub(crate) title: Option<String>,
}

/// What a pane's title strip shows: never its frame, so a line dragged leaves it still. `alone` is the pane
/// shown alone on a desk that is split, none where nothing else would show; `tabs` are the places of a split
/// that shows one of them at a time, its own among them, none where the desk shows them all.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct StripDrawn {
    pub(crate) here: bool,
    pub(crate) index: usize,
    pub(crate) instance: u64,
    pub(crate) focused: bool,
    pub(crate) leads_back: bool,
    pub(crate) on_desk: bool,
    pub(crate) alone: Option<bool>,
    pub(crate) tabs: Vec<TabDrawn>,
    pub(crate) title: Option<String>,
    pub(crate) within: Vec<String>,
    pub(crate) content: Content,
    pub(crate) label: Words,
    pub(crate) is_view: bool,
    pub(crate) pops_out: bool,
    pub(crate) links: bool,
    pub(crate) asking: bool,
    pub(crate) dark: bool,
    pub(crate) headless: bool,
}

/// The entities a window's panes are derived from.
#[derive(Clone)]
pub(crate) struct PaneSources {
    pub(crate) kind: WindowKind,
    pub(crate) desk: Entity<Desk>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) notifications: Entity<Notifications>,
    pub(crate) trails: Entity<Trails>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
}

/// The slices one pane's views draw.
#[derive(Clone)]
pub(crate) struct PaneSlices {
    pub(crate) pane: Entity<Derived<PaneDrawn>>,
    pub(crate) strip: Entity<Derived<StripDrawn>>,
    pub(crate) showing: Entity<Derived<Option<String>>>,
}

/// One window's panes' slices, by pane instance.
pub(crate) struct Panes {
    sources: PaneSources,
    slices: BTreeMap<u64, PaneSlices>,
    _desk: Subscription,
}

impl Panes {
    pub(crate) fn new(sources: PaneSources, cx: &mut Context<Self>) -> Self {
        let desk = sources.desk.clone();
        Self {
            sources,
            slices: BTreeMap::new(),
            _desk: cx.observe(&desk, |panes, _, cx| panes.let_go_of_panes_gone(cx)),
        }
    }

    pub(crate) fn of(&mut self, instance: u64, cx: &mut Context<Self>) -> PaneSlices {
        if let Some(slices) = self.slices.get(&instance) {
            return slices.clone();
        }
        let made = PaneSlices {
            pane: self.sources.pane(instance, cx),
            strip: self.sources.strip(instance, cx),
            showing: self.sources.showing(instance, cx),
        };
        self.slices.insert(instance, made.clone());
        made
    }

    fn let_go_of_panes_gone(&mut self, cx: &App) {
        let layout = self.sources.desk.read(cx).get();
        self.slices
            .retain(|instance, _| layout.panes.iter().any(|pane| pane.instance == *instance));
    }
}

fn beside(label: &Words, within: &[String], title: Option<&String>) -> Option<String> {
    let says_more = |title: &&String| !within.is_empty() || *label != title.as_str();
    title.filter(says_more).cloned()
}

impl PaneSources {
    /// Its view asks to be let notify the person.
    fn asks(&self, pane: &Pane, reads: &Reads) -> bool {
        let notifications = reads.read(&self.notifications);
        pane.program()
            .is_some_and(|program| notifications.asking(program))
    }

    fn pane_drawn(&self, instance: u64, reads: &Reads) -> PaneDrawn {
        let layout = reads.read(&self.desk).get();
        let Some(index) = layout
            .panes
            .iter()
            .position(|pane| pane.instance == instance)
        else {
            return PaneDrawn::default();
        };
        let pane = &layout.panes[index];
        let rows = reads.read(&self.rail).rows();
        let t = ducktape_host::locale::read(reads);
        let label = panes::label(rows, pane.content, t);
        PaneDrawn {
            here: true,
            index,
            content: pane.content,
            title: beside(&label, &[], pane.title.as_ref()),
            label,
            frame: layout.frame(index),
            on_desk: self.kind == WindowKind::Console,
            strip_grows: self.asks(pane, reads),
            dark: reads.read(&self.prefs).get().dark(),
        }
    }

    fn strip_drawn(&self, instance: u64, reads: &Reads) -> StripDrawn {
        let layout = reads.read(&self.desk).get();
        let Some(index) = layout
            .panes
            .iter()
            .position(|pane| pane.instance == instance)
        else {
            return StripDrawn::default();
        };
        let pane = &layout.panes[index];
        let prefs = reads.read(&self.prefs).get();
        let on_desk = self.kind == WindowKind::Console;
        let within = (reads.read(&self.trails))
            .within(
                pane.content.word(),
                pane.item.as_deref().unwrap_or_default(),
            )
            .to_vec();
        let label = |content| {
            let rows = reads.read(&self.rail).rows();
            panes::label(rows, content, ducktape_host::locale::read(reads))
        };
        let tab = |index: usize| {
            let pane = &layout.panes[index];
            let label = label(pane.content);
            TabDrawn {
                index,
                instance: pane.instance,
                content: pane.content,
                title: beside(&label, &[], pane.title.as_ref()),
                label,
            }
        };
        let tabs = layout.one_at_a_time().into_iter().map(tab).collect();
        let label = label(pane.content);
        StripDrawn {
            here: true,
            index,
            instance,
            focused: layout.front() == Some(index),
            leads_back: reads.read(&self.desk).leads_back_from(instance),
            on_desk,
            alone: layout.stands_alone().filter(|_| on_desk),
            tabs,
            title: beside(&label, &within, pane.title.as_ref()),
            within,
            content: pane.content,
            label,
            is_view: pane.is_view(),
            pops_out: pane.pops_out(),
            links: pane.links(),
            asking: self.asks(pane, reads),
            dark: prefs.dark(),
            headless: prefs.layout_or_default() == crate::backend::Layout::Headless,
        }
    }

    fn pane(&self, instance: u64, cx: &mut App) -> Entity<Derived<PaneDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.pane_drawn(instance, reads), cx)
        })
    }

    fn showing(&self, instance: u64, cx: &mut App) -> Entity<Derived<Option<String>>> {
        let desk = self.desk.clone();
        cx.new(|cx| {
            Derived::new(
                move |reads| {
                    let layout = reads.read(&desk).get();
                    (layout.panes.iter())
                        .find(|pane| pane.instance == instance)
                        .and_then(|pane| pane.showing.clone())
                },
                cx,
            )
        })
    }

    fn strip(&self, instance: u64, cx: &mut App) -> Entity<Derived<StripDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.strip_drawn(instance, reads), cx)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_that_is_the_programs_name_again_is_drawn_only_past_its_folders() {
        let label = Words::as_is("Now");
        let drawn = |within: &[String], title: &str| beside(&label, within, Some(&title.into()));
        assert_eq!(drawn(&[], "Now"), None);
        assert_eq!(drawn(&[], "Now and then"), Some("Now and then".into()));
        assert_eq!(drawn(&["Design".into()], "Now"), Some("Now".into()));
        assert_eq!(beside(&label, &[], None), None);
    }
}
