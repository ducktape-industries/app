//! What each pane of one window draws, derived at the top: its place and ink (`PaneDrawn`), its title strip's
//! words and tabs (`StripDrawn`), where a title says more than the program's own name (`beside`), and the
//! link it shows.
//! One set per pane, made the first time a pane's views ask and let go once the pane leaves the desk.
use super::{Desk, Notifications, Overlay, Overlays, Popover, Prefs, Rail, Slice, Windows};
use crate::shell::layouts::DrawnLayout;
use crate::shell::{WindowKey, WindowKind, layers, panes};
use crate::ui::layout::{Content, Frame, Pane};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{Derived, Reads, TextSize, Trails};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, WeakEntity};
use std::collections::BTreeMap;

/// A pane's place on its desk, its words and the ink it is drawn in. `nth` is its place in what ⌘1–9 counts.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct PaneDrawn {
    pub(crate) here: bool,
    pub(crate) covered: bool,
    pub(crate) index: usize,
    pub(crate) nth: Option<usize>,
    pub(crate) content: Content,
    pub(crate) title: Option<String>,
    pub(crate) label: Words,
    pub(crate) frame: Option<Frame>,
    pub(crate) on_desk: bool,
    pub(crate) strip_grows: bool,
    pub(crate) dark: bool,
}

/// A window a pane can turn to, by its tab.
#[derive(Clone, PartialEq)]
pub(crate) struct TabDrawn {
    pub(crate) index: usize,
    pub(crate) instance: u64,
    pub(crate) content: Content,
    pub(crate) icon: Option<SharedString>,
    pub(crate) label: Words,
    pub(crate) title: Option<String>,
    pub(crate) name_is_out: bool,
}

impl TabDrawn {
    pub(crate) fn said(&self) -> Words {
        let title = self.title.clone().map(Words::as_is);
        title.unwrap_or_else(|| self.label.clone())
    }

    pub(crate) fn name(&self) -> Words {
        let title = self.title.clone().map(Words::as_is);
        Words::joined(std::iter::once(self.label.clone()).chain(title), ", ")
    }
}

/// What a pane's title strip shows: never its frame, so a line dragged leaves it still until another tab
/// fits. `within` is the folders its item sits in, none until the view has said the item's name, which would
/// push them aside, and `name_is_out` while that name is still to come. `covered` is a pane whose place another
/// has: only what stood there is drawn of its strip. `alone` is the pane shown alone on a
/// desk that is split, none where nothing else would show; `tabs` are the windows it can turn to, itself among
/// them, none where it is the only one, `fits` how many of them stand at once, and `open` which of its menus is.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct StripDrawn {
    pub(crate) here: bool,
    pub(crate) covered: bool,
    pub(crate) index: usize,
    pub(crate) instance: u64,
    pub(crate) focused: bool,
    pub(crate) leads_back: bool,
    pub(crate) on_desk: bool,
    /// Nothing of the window stands over it.
    pub(crate) tops_the_window: bool,
    pub(crate) alone: Option<bool>,
    pub(crate) tabs: Vec<TabDrawn>,
    pub(crate) fits: usize,
    pub(crate) open: Option<Popover>,
    pub(crate) title: Option<String>,
    pub(crate) name_is_out: bool,
    pub(crate) within: Vec<String>,
    pub(crate) content: Content,
    pub(crate) label: Words,
    pub(crate) is_view: bool,
    pub(crate) pops_in: bool,
    pub(crate) text_size: TextSize,
    pub(crate) has_a_text_size_of_its_own: bool,
    pub(crate) asking: bool,
    pub(crate) dark: bool,
    pub(crate) headless: bool,
}

impl StripDrawn {
    /// It has the button `menu` hangs from.
    pub(crate) fn opens(&self, menu: Popover) -> bool {
        match menu {
            Popover::Tabs(_) => self.tabs.len() > self.fits,
            Popover::Window(_) => self.on_desk | self.is_view,
            _ => false,
        }
    }
}

/// The entities a window's panes are derived from.
#[derive(Clone)]
pub(crate) struct PaneSources {
    pub(crate) windows: WeakEntity<Windows>,
    pub(crate) key: WindowKey,
    pub(crate) kind: WindowKind,
    pub(crate) desk: Entity<Desk>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) notifications: Entity<Notifications>,
    pub(crate) trails: Entity<Trails>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) overlays: Entity<Overlays>,
}

/// The slices one pane's views draw.
#[derive(Clone)]
pub(crate) struct PaneSlices {
    pub(crate) pane: Entity<Derived<PaneDrawn>>,
    pub(crate) strip: Entity<Derived<StripDrawn>>,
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

fn beside(label: &Phrase, title: Option<&str>, t: Tongue) -> Option<String> {
    let names = [label.said(t), label.english()];
    title
        .filter(|title| names.iter().all(|name| *name != *title))
        .map(str::to_owned)
}

impl PaneSources {
    /// Its view asks to be let notify the person.
    fn asks(&self, pane: &Pane, reads: &Reads) -> bool {
        let notifications = reads.read(&self.notifications);
        let is_asking = pane
            .program()
            .is_some_and(|program| notifications.asking(program));
        is_asking && !self.is_a_float(reads)
    }

    fn is_a_float(&self, reads: &Reads) -> bool {
        let Some(windows) = self.windows.upgrade() else {
            return false;
        };
        reads.read(&windows).float_min(self.key).is_some()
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
        let label = panes::label(rows, pane.content);
        PaneDrawn {
            here: true,
            covered: layout.desk.is_some() && layout.covered(index),
            index,
            nth: layout.nth(index),
            content: pane.content,
            title: beside(&label, pane.title(), t),
            label: label.said(t),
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
        let within = reads.read(&self.trails).within(
            pane.content.word(),
            pane.item.as_deref().unwrap_or_default(),
        );
        let t = ducktape_host::locale::read(reads);
        let label = |content| panes::label(reads.read(&self.rail).rows(), content);
        let tab = |index: usize| {
            let pane = &layout.panes[index];
            let label = label(pane.content);
            TabDrawn {
                index,
                instance: pane.instance,
                content: pane.content,
                icon: panes::icon(reads.read(&self.rail).rows(), pane.content),
                title: beside(&label, pane.title(), t),
                name_is_out: pane.name_is_out(),
                label: label.said(t),
            }
        };
        let row = Some(layout.tabs(index)).filter(|row| on_desk & (row.len() > 1));
        let tabs = row.into_iter().flatten().map(tab).collect();
        let open = match *reads.read(&self.overlays).get() {
            Some(Overlay::Menu(menu)) if menu.pane() == Some(instance) => Some(menu),
            _ => None,
        };
        let label = label(pane.content);
        let headless = prefs.layout_or_default() == crate::backend::Layout::Headless;
        let under_a_bar = on_desk && *reads.read(&self.layout).get() == DrawnLayout::Bar;
        let tops_the_desk = match on_desk {
            true => layout.frame(index).is_some_and(|frame| frame.y == 0.),
            false => true,
        };
        let drawn = StripDrawn {
            here: true,
            covered: layout.desk.is_some() && layout.covered(index),
            index,
            instance,
            focused: layout.front() == Some(index),
            leads_back: reads.read(&self.desk).leads_back_from(instance),
            on_desk,
            tops_the_window: tops_the_desk && !under_a_bar && layout.over == 0.,
            alone: layout.stands_alone().filter(|_| on_desk),
            tabs,
            fits: 0,
            open,
            title: beside(&label, pane.title(), t),
            name_is_out: pane.name_is_out(),
            within: match pane.title() {
                Some(_) => within.to_vec(),
                None => Vec::new(),
            },
            content: pane.content,
            label: label.said(t),
            is_view: pane.is_view(),
            pops_in: pane.pops_in() && !headless,
            text_size: pane.text_size.unwrap_or_else(|| prefs.drawn_text_size()),
            has_a_text_size_of_its_own: pane.text_size.is_some(),
            asking: self.asks(pane, reads),
            dark: prefs.dark(),
            headless,
        };
        let width = layout.room(index).map_or(f32::INFINITY, |room| room.w);
        StripDrawn {
            fits: layers::tabs_fitting(&drawn, width),
            ..drawn
        }
    }

    fn pane(&self, instance: u64, cx: &mut App) -> Entity<Derived<PaneDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.pane_drawn(instance, reads), cx)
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
    use crate::runtime::shown_for_test;
    use ducktape_locale::{Put, Says, Written, put};

    #[test]
    fn a_title_that_is_the_programs_name_again_is_not_drawn() {
        let label = shown_for_test("Now", "활동 현황");
        let korean = || Tongue::among(["ko"]);
        let drawn = |title: &str| beside(&label, Some(title), korean());
        assert_eq!(drawn("Now"), None);
        assert_eq!(drawn("활동 현황"), None);
        assert_eq!(drawn("Now and then"), Some("Now and then".into()));
        assert_eq!(beside(&label, None, korean()), None);
        let written = Written {
            plurals: "",
            between: ",",
            zero: '0',
            last: 3,
            others: 3,
            least: 1,
        };
        let line = Put {
            of: "tests-view/manifest".into(),
            name: "now".into(),
            english: "Now".into(),
            line: "지금".into(),
        };
        let network = Says {
            chain: String::new(),
            written,
            lines: [line],
        };
        assert!(put("ko", "", [network]).is_empty());
        assert_eq!(drawn("지금"), None, "as its network calls it");
    }
}
