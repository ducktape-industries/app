//! A view that lays out Spotlight (`spotlight.found`, `spotlight.ask`) is told what its seat was
//! handed, each once, and `answered` is the last whose tick has landed: the tree now held lays that
//! one out. Such a view sees what every network the person is in found, so it places nothing that
//! carries a word of it out, nothing the app's rows would not stand over, and no row where nobody
//! sees it ([`beyond`]).
use super::*;
use wire::methods::{
    Method as _, SpotlightAsk, SpotlightFound, WatchSpotlightAsk, WatchSpotlightFound,
};

/// What the shell hands over to be laid out, numbered as it was handed.
#[derive(Clone, Debug)]
pub struct SpotlightFeed {
    pub number: u64,
    pub lists: SpotlightLists,
}

#[derive(Clone, Debug)]
pub enum SpotlightLists {
    /// What was found for what the person typed.
    Found(Arc<SpotlightFound>),
    /// Whom they can ask, while they ask.
    Ask(Arc<SpotlightAsk>),
}

impl SpotlightFeed {
    fn found(&self) -> Option<&SpotlightFound> {
        match &self.lists {
            SpotlightLists::Found(found) => Some(found),
            SpotlightLists::Ask(_) => None,
        }
    }

    fn ask(&self) -> Option<&SpotlightAsk> {
        match &self.lists {
            SpotlightLists::Found(_) => None,
            SpotlightLists::Ask(ask) => Some(ask),
        }
    }
}

#[derive(Default)]
pub struct Laying {
    given: Option<SpotlightFeed>,
    told: Option<u64>,
    in_a_tick: Option<u64>,
    answered: Option<u64>,
}

impl Laying {
    pub(super) fn tick_begins(&mut self) {
        self.in_a_tick = self.told;
    }

    pub(super) fn tick_landed(&mut self) {
        self.answered = self.in_a_tick;
    }

    pub fn answered(&self) -> Option<u64> {
        self.answered
    }
}

impl View {
    pub(crate) fn sync_spotlight(&mut self, feed: Option<&SpotlightFeed>) {
        let Some(feed) = feed else {
            return;
        };
        let was = self.laying.given.as_ref();
        if was.map(|given| given.number) == Some(feed.number) {
            return;
        }
        let asked = was.is_some_and(|given| given.ask().is_some());
        self.laying.given = Some(feed.clone());
        if asked && feed.ask().is_none() {
            self.publish(Topic::SpotlightAsk, WatchSpotlightAsk::encode_reply(&None));
        }
        let (topic, item) = match &feed.lists {
            SpotlightLists::Found(found) => {
                (Topic::Spotlight, WatchSpotlightFound::encode_reply(found))
            }
            SpotlightLists::Ask(ask) => {
                let ask = Some(SpotlightAsk::clone(ask));
                (Topic::SpotlightAsk, WatchSpotlightAsk::encode_reply(&ask))
            }
        };
        if !self.subscribers.of(topic).is_empty() {
            self.laying.told = Some(feed.number);
            self.publish(topic, item);
        }
    }

    pub(crate) fn follow_spotlight(&mut self, id: u64) {
        let given = self.laying.given.as_ref();
        let found = given.and_then(|given| Some((given.number, given.found()?)));
        let item = found.map(|(_, found)| WatchSpotlightFound::encode_reply(found));
        self.laying.told = found.map(|(number, _)| number).or(self.laying.told);
        self.subscribe(Topic::Spotlight, id, item);
    }

    pub(crate) fn follow_spotlight_ask(&mut self, id: u64) {
        let given = self.laying.given.as_ref();
        let ask = given.and_then(|given| Some((given.number, given.ask()?)));
        let item = WatchSpotlightAsk::encode_reply(&ask.map(|(_, ask)| ask.clone()));
        self.laying.told = ask.map(|(number, _)| number).or(self.laying.told);
        self.subscribe(Topic::SpotlightAsk, id, Some(item));
    }

    /// Whether it lays asking an agent out too, which it says by following `spotlight.ask`: as it
    /// opens, or a turn later, once it has heard that this host answers it (`host.methods`).
    pub(crate) fn lays_ask_out(&self) -> bool {
        !self.subscribers.of(Topic::SpotlightAsk).is_empty()
    }
}

/// What `listing` asks for beside laying Spotlight out, for which it is never run as what does;
/// none where it lays out no Spotlight.
pub(in crate::runtime) fn asks_beside(listing: &Listing) -> Option<Vec<Capability>> {
    let asked = listing.capabilities.iter();
    let beside = asked.filter(|asked| **asked != Capability::Spotlight);
    (listing.capabilities.contains(&Capability::Spotlight)).then(|| beside.copied().collect())
}

impl Listing {
    /// Whether the view lays Spotlight out and does nothing beside that: a page of its own has nothing on it.
    pub fn only_lays_spotlight_out(&self) -> bool {
        asks_beside(self).is_some_and(|more| more.is_empty())
    }
}

/// Whether the view `code` lays Spotlight out and asks for nothing beside that. What a network's
/// list says of a program may be of the code before this one.
pub fn may_lay_out(code: &[u8]) -> bool {
    crate::runtime::manifest_of("", code).only_lays_spotlight_out()
}

pub fn carried_spotlight_says_of_itself() -> Phrase {
    static SAYS: OnceLock<Phrase> = OnceLock::new();
    let read =
        || crate::runtime::manifest_of("", &crate::backend::spotlight_view::carried()).description;
    SAYS.get_or_init(read).clone()
}

/// What `frame` brings that a view laying out Spotlight may not place, `None` where all of it may
/// stand or the view lays out no Spotlight.
pub(super) fn beyond(frame: &wire::Frame, declared: &[Capability]) -> Option<&'static str> {
    if !declared.contains(&Capability::Spotlight) {
        return None;
    }
    if let Some(why) = frame.styles.iter().find_map(may_not_be_worn) {
        return Some(why);
    }
    if !frame.tooltip_responses.is_empty() {
        return Some("a tooltip");
    }
    frame.arriving().find_map(may_not_stand)
}

const A_LINK: &str = "a link to carry away";
const A_SCROLLER: &str = "a box that scrolls by itself";

/// Why no box of a view laying out Spotlight may wear `style`: a row in it would be away from where
/// the app takes it to stand, or not drawn.
fn may_not_be_worn(style: &wire::Style) -> Option<&'static str> {
    use wire::gpui::{Display, Overflow, Visibility};
    let style = style.read().unwrap_or_default();
    let scroll = Some(Overflow::Scroll);
    if (style.overflow.x == scroll) | (style.overflow.y == scroll) {
        return Some(A_SCROLLER);
    }
    let is_hidden = style.visibility == Some(Visibility::Hidden);
    (is_hidden | (style.display == Some(Display::None))).then_some("a box that hides what it holds")
}

fn may_not_stand(node: &wire::Node) -> Option<&'static str> {
    use wire::Node;
    let why = match node {
        Node::Container(_)
        | Node::Text(_)
        | Node::Image { .. }
        | Node::Canvas { .. }
        | Node::Sensor { .. }
        | Node::ResizeHandle { .. }
        | Node::Space
        | Node::SpotlightRow { .. }
        | Node::Unknown { .. } => None,
        Node::RichText { marks, .. } => marks.iter().find_map(|mark| carries_out(&mark.mark)),
        Node::Svg { source, .. } => {
            let from_elsewhere = matches!(source, wire::SvgSource::External(_));
            from_elsewhere.then_some("a picture from elsewhere")
        }
        Node::Anchored { .. }
        | Node::Deferred { .. }
        | Node::Overlay { .. }
        | Node::Sheet { .. } => Some("a layer over the rows"),
        Node::UniformList { .. } | Node::List { .. } => Some(A_SCROLLER),
        Node::Field { .. } => Some("a field"),
        Node::Web { .. } | Node::Artifact { .. } | Node::Embed { .. } => Some("a page"),
        Node::Camera { .. }
        | Node::Microphone { .. }
        | Node::Remote { .. }
        | Node::Voices { .. }
        | Node::Screen { .. }
        | Node::Video { .. }
        | Node::Sound { .. } => Some("a film or a sound"),
    };
    let carries_a_link =
        (node.interactivity()).is_some_and(|interactivity| interactivity.resource.is_some());
    why.or(carries_a_link.then_some(A_LINK))
        .or_else(|| node.children().iter().find_map(may_not_stand))
}

/// Why a view laying out Spotlight may not mark words so: an address it writes is one a person can
/// carry off, with what was typed in it.
fn carries_out(mark: &wire::Mark) -> Option<&'static str> {
    use wire::Mark;
    match mark {
        Mark::Link(_) => Some(A_LINK),
        Mark::Strong
        | Mark::Emphasis
        | Mark::Code
        | Mark::Strikethrough
        | Mark::Comment { .. }
        | Mark::Found { .. }
        | Mark::CodeBlock { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(interactivity: wire::Interactivity, children: Vec<wire::Node>) -> wire::Node {
        wire::Node::Container(wire::ContainerNode {
            id: None,
            style: wire::StyleId(0),
            interactivity: Some(Box::new(interactivity)),
            children,
        })
    }

    fn picture(source: wire::SvgSource) -> wire::Node {
        wire::Node::Svg {
            id: None,
            source,
            transformation: wire::SvgTransformation {
                scale: [1.; 2],
                translate: [0.; 2],
                rotate: 0.,
            },
            label: None,
            style: wire::StyleId(0),
            interactivity: None,
        }
    }

    fn placing(node: wire::Node) -> wire::Frame {
        wire::Frame {
            root: Some(container(Default::default(), vec![node])),
            ..Default::default()
        }
    }

    fn row(row: u64) -> wire::Node {
        wire::Node::SpotlightRow {
            id: wire::ElementIdWire::Integer(row),
            row,
        }
    }

    fn marked(mark: wire::Mark) -> wire::Node {
        wire::Node::RichText {
            id: None,
            style: wire::StyleId(0),
            text: "typed".into(),
            runs: wire::RichTextRuns::Highlights(Vec::new()),
            font_family_overrides: Vec::new(),
            clickable_ranges: Vec::new(),
            on_click: None,
            on_hover: None,
            tooltip: None,
            marks: Box::new([wire::TextMark {
                range: wire::TextRange { start: 0, end: 5 },
                mark,
            }]),
            language: None,
            code_line: None,
            drawn_ranges: Default::default(),
            children: Vec::new(),
            aux_ranges: Default::default(),
        }
    }

    const LAYS_OUT: &[Capability] = &[Capability::Spotlight];

    #[test]
    fn the_apps_own_may_lay_it_out_and_code_that_says_nothing_of_it_may_not() {
        assert!(may_lay_out(&crate::backend::spotlight_view::carried()));
        assert!(!may_lay_out(b"no view"));
        let asking = |capabilities: &[Capability]| {
            asks_beside(&Listing {
                capabilities: capabilities.to_vec(),
                ..Default::default()
            })
        };
        assert_eq!(asking(&[Capability::Op]), None);
        assert_eq!(asking(LAYS_OUT), Some(Vec::new()));
        let writes = [Capability::Op, Capability::Spotlight];
        assert_eq!(asking(&writes), Some(vec![Capability::Op]));
    }

    #[test]
    fn rows_words_and_pictures_it_brings_itself_stand() {
        let icon = picture(wire::SvgSource::Asset("icons/search.svg".into()));
        let words = marked(wire::Mark::Strong);
        let frame = placing(container(
            Default::default(),
            vec![row(1), icon, words, row(2)],
        ));
        assert_eq!(beyond(&frame, LAYS_OUT), None);
    }

    #[test]
    fn nothing_that_carries_a_word_out_or_covers_the_rows_stands() {
        let elsewhere = picture(wire::SvgSource::External(
            "https://example.com/typed".into(),
        ));
        let carried = container(
            wire::Interactivity {
                resource: Some("duck://test/typed".into()),
                ..Default::default()
            },
            Vec::new(),
        );
        let over = wire::Node::Deferred {
            content: Box::new(row(1)),
            priority: 1,
        };
        let linked = marked(wire::Mark::Link("duck://test/typed".into()));
        for node in [elsewhere, carried, linked, over] {
            let frame = placing(container(Default::default(), vec![row(1), node]));
            assert!(beyond(&frame, LAYS_OUT).is_some(), "{frame:?}");
            assert_eq!(beyond(&frame, &[]), None, "any other view may");
        }
    }

    #[test]
    fn a_box_that_scrolls_by_itself_or_hides_its_rows_is_told_by_its_style() {
        use wire::gpui::{Display, Overflow, StyleRefinement, Visibility};
        let mut scrolls = StyleRefinement::default();
        scrolls.overflow.y = Some(Overflow::Scroll);
        let unseen = StyleRefinement {
            visibility: Some(Visibility::Hidden),
            ..Default::default()
        };
        let left_out = StyleRefinement {
            display: Some(Display::None),
            ..Default::default()
        };
        let wearing = |style: &StyleRefinement| wire::Frame {
            styles: vec![wire::Style::new(style)],
            ..placing(row(1))
        };
        for style in [scrolls, unseen, left_out] {
            assert!(beyond(&wearing(&style), LAYS_OUT).is_some(), "{style:?}");
        }
        assert_eq!(beyond(&wearing(&Default::default()), LAYS_OUT), None);
    }

    fn feed(number: u64, text: &str) -> SpotlightFeed {
        let found = SpotlightFound {
            text: text.into(),
            sources: Vec::new(),
        };
        SpotlightFeed {
            number,
            lists: SpotlightLists::Found(Arc::new(found)),
        }
    }

    fn ask(number: u64, choosing: bool) -> SpotlightFeed {
        let ask = SpotlightAsk {
            choosing,
            ..Default::default()
        };
        SpotlightFeed {
            number,
            lists: SpotlightLists::Ask(Arc::new(ask)),
        }
    }

    fn told<M: wire::methods::Method>(view: &View, stream: u64) -> Vec<M::Reply> {
        (view.pending.iter())
            .filter_map(|event| match event {
                wire::Event::Response {
                    id,
                    result: Ok(item),
                    ..
                } if *id == stream => M::decode_reply(item).ok(),
                _ => None,
            })
            .collect()
    }

    fn heard(view: &View, stream: u64) -> Vec<String> {
        let found = told::<WatchSpotlightFound>(view, stream);
        found.into_iter().map(|found| found.text).collect()
    }

    /// Of each item told of asking, whether the person is picking an agent; none where they search.
    fn heard_of_ask(view: &View, stream: u64) -> Vec<Option<bool>> {
        let asks = told::<WatchSpotlightAsk>(view, stream);
        (asks.into_iter())
            .map(|ask| ask.map(|ask| ask.choosing))
            .collect()
    }

    #[test]
    fn a_view_hears_each_thing_found_once_and_one_handed_nothing_hears_nothing() {
        let mut view = crate::runtime::kernel::tests::view();
        view.follow_spotlight(7);
        view.sync_spotlight(None);
        assert_eq!(heard(&view, 7), [""; 0]);
        view.sync_spotlight(Some(&feed(1, "ro")));
        view.sync_spotlight(Some(&feed(1, "ro")));
        view.sync_spotlight(Some(&feed(2, "roo")));
        assert_eq!(heard(&view, 7), ["ro", "roo"]);
    }

    #[test]
    fn a_view_hears_of_asking_while_the_person_asks_and_that_they_search_again_once() {
        let mut view = crate::runtime::kernel::tests::view();
        view.follow_spotlight(7);
        assert!(!view.lays_ask_out());
        view.follow_spotlight_ask(8);
        assert!(view.lays_ask_out());
        view.sync_spotlight(Some(&feed(1, "ro")));
        view.sync_spotlight(Some(&ask(2, false)));
        view.sync_spotlight(Some(&ask(3, true)));
        view.sync_spotlight(Some(&feed(4, "ro")));
        view.sync_spotlight(Some(&feed(5, "roo")));
        assert_eq!(heard(&view, 7), ["ro", "ro", "roo"]);
        let of_ask = heard_of_ask(&view, 8);
        assert_eq!(of_ask, [None, Some(false), Some(true), None]);
        view.follow_spotlight_ask(9);
        assert_eq!(heard_of_ask(&view, 9), [None]);
        view.sync_spotlight(Some(&ask(6, true)));
        view.follow_spotlight_ask(10);
        assert_eq!(heard_of_ask(&view, 10), [Some(true)]);
    }

    #[test]
    fn a_view_that_follows_no_asking_never_answers_for_it() {
        let mut view = crate::runtime::kernel::tests::view();
        view.follow_spotlight(7);
        view.sync_spotlight(Some(&feed(1, "ro")));
        view.sync_spotlight(Some(&ask(2, false)));
        view.laying.tick_begins();
        view.laying.tick_landed();
        assert_eq!(view.laying.answered(), Some(1));
    }

    #[test]
    fn what_was_found_is_answered_once_the_tick_that_told_it_lands() {
        let mut view = crate::runtime::kernel::tests::view();
        view.sync_spotlight(Some(&feed(1, "ro")));
        view.laying.tick_begins();
        view.follow_spotlight(7);
        view.laying.tick_landed();
        assert_eq!(view.laying.answered(), None, "it asked in that very tick");
        view.laying.tick_begins();
        view.sync_spotlight(Some(&feed(2, "roo")));
        view.laying.tick_landed();
        assert_eq!(view.laying.answered(), Some(1));
        view.laying.tick_begins();
        view.laying.tick_landed();
        assert_eq!(view.laying.answered(), Some(2));
    }
}
