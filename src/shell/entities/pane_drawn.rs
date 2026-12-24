//! What each pane of one window draws, derived at the top: its place and ink (`PaneDrawn`), its title strip's
//! words (`StripDrawn`), where a title says more than the program's own name (`beside`), and the link it shows.
//! One set per pane, made the first time a pane's views ask and let go once the pane leaves the desk.
use super::{Desk, Notifications, Prefs, Rail, Slice};
use crate::shell::{WindowKind, pane_hold, panes};
use crate::ui::layout::Frame;
use ducktape_host::locale::Words;
use ducktape_host::session::{Derived, Reads, Trails};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};
use std::collections::BTreeMap;

/// A pane's place on its desk, its frame's words and the ink its frame is drawn in.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct PaneDrawn {
    pub(crate) here: bool,
    pub(crate) index: usize,
    pub(crate) program: &'static str,
    pub(crate) title: Option<String>,
    pub(crate) label: Words,
    pub(crate) hold_words: ducktape_host::locale::Words,
    pub(crate) frame: Option<Frame>,
    pub(crate) focused: bool,
    pub(crate) multi: bool,
    pub(crate) on_desk: bool,
    pub(crate) filled: bool,
    pub(crate) held: bool,
    pub(crate) strip_grows: bool,
    pub(crate) dark: bool,
}

/// What a pane's title strip shows: never its frame, so a drag leaves it still.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct StripDrawn {
    pub(crate) here: bool,
    pub(crate) index: usize,
    pub(crate) focused: bool,
    pub(crate) leads_back: bool,
    pub(crate) on_desk: bool,
    pub(crate) filled: bool,
    pub(crate) title: Option<String>,
    pub(crate) within: Vec<String>,
    pub(crate) program: &'static str,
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
        let label = panes::label(rows, pane.program, t);
        let on_desk = self.kind == WindowKind::Console && pane.frame.is_some();
        PaneDrawn {
            here: true,
            index,
            program: pane.program,
            title: beside(&label, &[], pane.title.as_ref()),
            label,
            hold_words: pane_hold::hold_words(rows, pane.program, t),
            frame: pane.frame,
            focused: layout.front() == Some(index),
            multi: layout.panes.len() > 1,
            on_desk,
            filled: on_desk && layout.fills(index),
            held: layout.held.is_some_and(|held| held.instance == instance),
            strip_grows: pane.is_view() && reads.read(&self.notifications).asking(pane.program),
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
        let on_desk = self.kind == WindowKind::Console && pane.frame.is_some();
        let within = (reads.read(&self.trails))
            .within(pane.program, pane.item.as_deref().unwrap_or_default())
            .to_vec();
        let label = panes::label(
            reads.read(&self.rail).rows(),
            pane.program,
            ducktape_host::locale::read(reads),
        );
        StripDrawn {
            here: true,
            index,
            focused: layout.front() == Some(index),
            leads_back: layout.front() == Some(index) && reads.read(&self.desk).leads_back(),
            on_desk,
            filled: on_desk && layout.fills(index),
            title: beside(&label, &within, pane.title.as_ref()),
            within,
            program: pane.program,
            label,
            is_view: pane.is_view(),
            pops_out: pane.pops_out(),
            links: pane.links(),
            asking: pane.is_view() && reads.read(&self.notifications).asking(pane.program),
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
