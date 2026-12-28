//! What stands at a glance, as the widgets show it: each network's panels and the looks their programs give
//! them, what several have for one use as one, what is unread here, and one thing followed on its own.
use notifications_contract::{
    DEEPEST, MOST, PanelAbout, PanelDrawn, PanelFrame, PanelGroup, PanelInk, PanelMark, PanelPiece,
    PanelPress, PanelRoom, PanelRow, PanelStyle, PanelTongue, PanelWay,
};
use store::progress::StageMark;

use super::*;

fn in_korean(text: &str) -> Vec<PanelTongue> {
    vec![PanelTongue {
        tag: "ko".into(),
        text: text.into(),
    }]
}

fn a_row(text: &str, mark: PanelMark) -> PanelRow {
    PanelRow {
        who: None,
        text: text.into(),
        mark,
        link: None,
        line: Grown(String::new()),
        at: Grown(None),
        more: Grown(0),
        press: Grown(None),
        clears: Grown(None),
    }
}

fn a_panel(about: Option<PanelAbout>, rows: Vec<PanelRow>) -> Panel {
    Panel {
        name: "agents".into(),
        title: "Agents".into(),
        room: PanelRoom::Wide,
        count: Some(rows.len().to_string()),
        rows: rows.into_iter().map(Open::from).collect(),
        link: None,
        titles: Grown(Vec::new()),
        about: Grown(about),
        progress: Grown(None),
        drawn: Grown(Vec::new()),
    }
}

fn agent() -> identity::Control {
    identity::Control::Program {
        manager: 18,
        category: identity::Category::Agent,
        life: identity::Life::Active { keys: Vec::new() },
        script: None,
    }
}

impl Node {
    fn shows<const N: usize>(&self, panels: [(&str, Panel); N]) {
        let panels = panels.map(|(program, panel)| (ProgramId::from(program), Open::from(panel)));
        *self.panels.lock().unwrap() = panels.to_vec();
    }
}

async fn two_networks() -> (Arc<Node>, Arc<Node>, Kept) {
    let (home, away) = (Node::started().await, Node::started().await);
    let items = enrolled_at(&home.url).await;
    let elsewhere = Network {
        chain: "away#00000002".into(),
        network: "away".into(),
        ..row(&away.url)
    };
    kept(&items, &elsewhere).await;
    (home, away, items)
}

#[tokio::test]
async fn panels_are_read_from_the_network_asked_and_the_others_stand_as_last_read() {
    let panel = |text: &str| {
        let works = PanelRow {
            who: Some(5),
            link: Some("@org/work/7".into()),
            line: Grown("reading".into()),
            at: Grown(Some(9_500)),
            more: Grown(2),
            ..a_row(text, PanelMark::Works)
        };
        let later = a_row(text, PanelMark::Other(99));
        [(WORK, a_panel(None, vec![works, later]))]
    };
    let (home, away, items) = two_networks().await;
    for node in [&home, &away] {
        node.knows(5, "ada", agent());
        node.shows(panel("first"));
    }
    let folder = tempfile::tempdir().unwrap();
    let glance = async |asks| glance(&items, folder.path(), asks, 3, "en").await;
    let texts = |glance: &Glance| {
        let said = glance.panels.iter();
        let said = said.map(|panel| (panel.rows[0].text.clone(), panel.earlier));
        said.collect::<Vec<_>>()
    };
    let stands = |text: &str| (text.to_owned(), false);

    let none = glance(Asks::Nobody).await;
    assert_eq!(none.joined, Joined::Unread, "none was asked yet");
    assert_eq!(none.panels, []);

    let first = glance(Asks::Every).await;
    assert_eq!(first.joined, Joined::Yes);
    assert_eq!(texts(&first), [stands("first"), stands("first")]);
    let shown = &first.panels[0];
    assert_eq!(shown.id, "net#00000001/org/work/agents");
    let said = [&shown.network, &shown.title, &shown.room, &shown.count];
    assert_eq!(said, ["net", "Agents", "wide", "2"]);
    let [works, unread] = &shown.rows[..] else {
        panic!("a row of two was lost");
    };
    assert_eq!(
        (works.mark.as_str(), unread.mark.as_str()),
        ("works", "rests")
    );
    assert_eq!(works.link, "duck://net-00000001/@org/work/7");
    let beside = (works.aside.as_str(), works.line.as_str(), works.at);
    assert_eq!(beside, ("+2", "reading", Some(9.5)));
    let who = works.who.as_ref().unwrap();
    assert_eq!((who.name.as_str(), who.agent), ("ada", true));
    let face = std::fs::read(folder.path().join(&who.picture)).unwrap();
    assert_eq!(face, b"ada");
    assert_eq!(unread.who, None);

    for node in [&home, &away] {
        node.shows(panel("second"));
    }
    let one = glance(Asks::One("away#00000002")).await;
    assert_eq!(texts(&one), [stands("first"), stands("second")]);
    assert_eq!(glance(Asks::Nobody).await, one);

    home.goes_down();
    let every = glance(Asks::Every).await;
    assert_eq!(texts(&every), [("first".into(), true), stands("second")]);
    assert!(!glance(Asks::Nobody).await.panels[0].earlier);
}

#[tokio::test]
async fn what_stands_at_a_glance_is_drawn_in_the_highlight_the_app_draws_in_now() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let folder = tempfile::tempdir().unwrap();
    let drawn_in = async |asks| {
        let glance = glance(&items, folder.path(), asks, 3, "en").await;
        glance.highlight
    };
    let every = drawn_in(Asks::Every).await;
    assert_eq!(every, None, "no app that has one was opened here");
    for light in [1, 3] {
        let highlight = Own { light, dark: 2 };
        draws_in(&items, highlight).await.unwrap();
        assert_eq!(drawn_in(Asks::Nobody).await, Some(highlight));
    }
}

#[tokio::test]
async fn networks_that_could_not_be_read_are_not_said_to_be_none_or_to_show_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let glance = async |items: &dyn Items| {
        let glance = glance(items, folder.path(), Asks::Every, 3, "en").await;
        assert_eq!(glance.panels, []);
        glance.joined
    };
    assert_eq!(glance(&OneByOne::new(Locked)).await, Joined::Unread);
    assert_eq!(glance(&Kept::default()).await, Joined::No);
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.goes_down();
    assert_eq!(glance(&items).await, Joined::Unread, "it never answered");
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    assert_eq!(glance(&items).await, Joined::Yes, "it makes no panel");
}

#[tokio::test]
async fn what_several_programs_and_networks_have_for_one_use_is_shown_as_one_the_newest_first() {
    let look = PanelDrawn::of(
        PanelFrame::Small,
        PanelPiece::words("mine", PanelStyle::sized(15)),
    );
    let asks = |count: &str, rows: &[(&str, u64)]| {
        let due = |(text, at): &(&str, u64)| PanelRow {
            at: Grown(Some(*at)),
            ..a_row(text, PanelMark::Due)
        };
        let over = a_row("over", PanelMark::Done);
        let rows = rows.iter().map(due).chain([over]).collect();
        Panel {
            count: Some(count.into()),
            drawn: Grown(vec![look.clone()]),
            ..a_panel(Some(PanelAbout::Asks), rows)
        }
    };
    let levels = a_panel(
        Some(PanelAbout::Levels),
        vec![a_row("claude", PanelMark::Works)],
    );
    let (home, away, items) = two_networks().await;
    let folder = tempfile::tempdir().unwrap();
    let shown = async || {
        let glance = glance(&items, folder.path(), Asks::Every, 3, "ko").await;
        let ids: Vec<&str> = glance.uses.iter().map(|shown| shown.id.as_str()).collect();
        assert_eq!(ids, ["asks", "unread"], "levels stay with their own panel");
        glance.uses[0].clone()
    };
    let rows = |shown: &Shown| {
        let rows = shown.rows.iter();
        let rows = rows.map(|row| (row.text.clone(), row.aside.clone()));
        rows.collect::<Vec<_>>()
    };
    let row = |text: &str, aside: &str| (text.to_owned(), aside.to_owned());

    home.shows([(WORK, asks("1", &[("first", 1)])), ("org/left", levels)]);
    let alone = shown().await;
    assert_eq!(rows(&alone), [row("first", "")]);
    let said = [&alone.title, &alone.count, &alone.network];
    assert_eq!(said, ["답할 일", "1", "net"]);
    assert!(alone.drawn.contains_key("small"));

    let signs = ("org/signs", asks("5+", &[("second", 2)]));
    home.shows([(WORK, asks("2", &[("first", 1), ("third", 3)])), signs]);
    let several = shown().await;
    let newest = [row("third", ""), row("second", ""), row("first", "")];
    assert_eq!(rows(&several), newest);
    assert_eq!((several.count.as_str(), several.drawn.len()), ("7+", 0));

    away.shows([(WORK, asks("1", &[("fourth", 4)]))]);
    let across = shown().await;
    let newest = [
        row("fourth", "away"),
        row("third", "net"),
        row("second", "net"),
    ];
    assert_eq!(rows(&across), newest);
    let said = [&across.count, &across.network];
    assert_eq!(said, ["8+", ""]);
}

/// How many pieces `piece` is, itself among them.
fn pieces(piece: &Piece) -> usize {
    match piece {
        Piece::Group { of, .. } => 1 + of.iter().map(pieces).sum::<usize>(),
        _ => 1,
    }
}

#[tokio::test]
async fn a_programs_own_look_says_its_words_in_the_readers_language_and_leaves_out_what_is_unknown()
{
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.knows(5, "ada", agent());
    let photo = node.holds(b"a duck");
    let yes = PanelStyle::sized(14).bold();
    let mut group = PanelGroup::along(
        PanelWay::Down,
        vec![
            PanelPiece::said(
                "Finished",
                in_korean("끝난 일"),
                PanelStyle::sized(13).quiet(),
            ),
            PanelPiece::Face {
                account: 5,
                side: 27,
            },
            PanelPiece::Face {
                account: 6,
                side: 27,
            },
            PanelPiece::Picture {
                blobs: vec![photo],
                side: 40,
                round: 8,
            },
            PanelPiece::Ring {
                part: 1_500_000,
                ink: PanelInk::PLAIN,
                thick: 4,
                of: Some(PanelPiece::Space.into()),
            },
            PanelPiece::Press {
                press: PanelPress {
                    says: "Yes".into(),
                    op: vec![1, 2],
                },
                of: PanelPiece::words("Yes", yes).into(),
            },
        ],
    );
    group.of.insert(1, Open::carried(vec![0xff; 4]));
    let mut deep = PanelPiece::Space;
    for _ in 0..DEEPEST {
        deep = PanelPiece::down(0, vec![deep]);
    }
    let many = PanelPiece::down(0, vec![PanelPiece::Space; MOST]);
    let drawn = vec![
        PanelDrawn::of(PanelFrame::Small, PanelPiece::Group(group)),
        PanelDrawn::of(PanelFrame::Medium, deep),
        PanelDrawn::of(PanelFrame::Large, many),
        PanelDrawn::of(PanelFrame::Other(9), PanelPiece::Space),
    ];
    let panel = Panel {
        titles: Grown(in_korean("에이전트들")),
        drawn: Grown(drawn),
        ..a_panel(None, Vec::new())
    };
    node.shows([(WORK, panel)]);
    let folder = tempfile::tempdir().unwrap();
    let glance = glance(&items, folder.path(), Asks::Every, 3, "ko-KR,en").await;
    let shown = &glance.panels[0];
    assert_eq!(shown.title, "에이전트들");
    assert_eq!(shown.drawn.len(), 3);
    assert_eq!(pieces(&shown.drawn["medium"].piece), DEEPEST);
    assert_eq!(pieces(&shown.drawn["large"].piece), MOST);

    let Piece::Group { of, .. } = &shown.drawn["small"].piece else {
        panic!("a group is drawn as another piece");
    };
    let ink = |tone: &str| Ink {
        tone: tone.into(),
        own: None,
    };
    let words = |text: &str, size, bold, tone: &str| Piece::Words {
        text: text.into(),
        style: Style {
            size,
            bold,
            ink: ink(tone),
            lines: 1,
        },
    };
    let [said, face, picture, ring, press] = &of[..] else {
        panic!("another piece than those this app cannot show is gone: {of:?}");
    };
    assert_eq!(*said, words("끝난 일", 13, false, "quiet"));
    let file = |name: &str| std::fs::read(folder.path().join(name)).unwrap();
    let Piece::Face { who, side: 27 } = face else {
        panic!("{face:?}");
    };
    assert_eq!(
        (who.name.as_str(), file(&who.picture)),
        ("ada", b"ada".to_vec())
    );
    let Piece::Picture { picture, .. } = picture else {
        panic!("{picture:?}");
    };
    assert_eq!(file(picture), b"a duck");
    let full = Piece::Ring {
        part: 1.,
        ink: ink("plain"),
        thick: 4,
        of: Some(Box::new(Piece::Space)),
    };
    assert_eq!(*ring, full);
    let pressed = Piece::Press {
        press: Press {
            says: "Yes".into(),
            chain: CHAIN.into(),
            program: WORK.into(),
            op: "0102".into(),
        },
        of: Box::new(words("Yes", 14, true, "plain")),
    };
    assert_eq!(*press, pressed);
}

fn message_in(room: &str, text: &str) -> Open<Answered> {
    let filed = Filed {
        conversation: Some(format!("chat/{room}")),
        ..words().filed.unwrap()
    };
    let said = Drawn {
        by: Some(5),
        room: Some(format!("#{room}")),
        text: text.into(),
        picture: None,
        answer: None,
        sealed: Grown(None),
    };
    let words = Words {
        filed: Some(filed),
        ..words()
    };
    message(true, Some(words), Some(said))
}

#[tokio::test]
async fn what_is_unread_is_what_the_app_was_told_of_and_the_pushes_since() {
    let node = Node::started().await;
    let here = row(&node.url);
    let items = enrolled_at(&node.url).await;
    let folder = tempfile::tempdir().unwrap();
    let unread = async || {
        let glance = glance(&items, folder.path(), Asks::Every, 3, "en").await;
        let mut uses = glance.uses.into_iter();
        let shown = uses.find(|shown| shown.id == "unread").unwrap();
        let said = shown.rows.into_iter().map(|row| (row.aside, row.text));
        (shown.count, said.collect::<Vec<_>>(), shown.earlier)
    };
    let stands = |count: &str, said: &[(&str, &str)], earlier: bool| {
        let said = said
            .iter()
            .map(|(room, text)| (room.to_string(), text.to_string()));
        (count.to_owned(), said.collect::<Vec<_>>(), earlier)
    };
    let pushed = async |change, what| {
        stood(&items, &carried(change, what), folder.path()).await;
    };
    assert_eq!(unread().await, stands("0", &[], false));

    node.says(40, message_in("design", "is this ready?"));
    node.says(41, message_in("lunch", "soup?"));
    let talk = |room: &str, change, at| Talk {
        place: format!("org/talk/chat/{room}"),
        change,
        at,
    };
    let told = vec![talk("design", 40, 1), talk("lunch", 41, 2)];
    stand(&items, &here, 41, told).await.unwrap();
    let both = [("#lunch", "soup?"), ("#design", "is this ready?")];
    assert_eq!(unread().await, stands("2", &both, false));

    node.says(43, message_in("design", "it is now"));
    pushed(43, What::Notice).await;
    let both = [("#design", "it is now"), ("#lunch", "soup?")];
    assert_eq!(unread().await, stands("2", &both, false));
    let ends = async |change, added| over(&items, &carried(change, What::Over { added })).await;
    assert_eq!(ends(44, 41).await.unwrap().id, "net#00000001/41");
    assert_eq!(unread().await, stands("1", &both[..1], false));
    let told = vec![talk("design", 40, 1), talk("lunch", 41, 2)];
    stand(&items, &here, 41, told).await.unwrap();
    assert_eq!(
        unread().await,
        stands("1", &both[..1], false),
        "the app was told of no end yet"
    );
    ends(45, 43).await.unwrap();
    let before = [("#design", "is this ready?")];
    assert_eq!(unread().await, stands("1", &before, false));
    node.says(46, message_in("music", "a song"));
    ends(47, 46).await.unwrap();
    pushed(46, What::Notice).await;
    assert_eq!(
        unread().await,
        stands("1", &before, false),
        "it was over before its handler had read it"
    );

    stand(&items, &here, 47, Vec::new()).await.unwrap();
    assert_eq!(unread().await, stands("0", &[], false));

    for (change, room, text) in [(48, "lunch", "or bread"), (49, "design", "or later")] {
        node.says(change, message_in(room, text));
        pushed(change, What::Notice).await;
    }
    node.says(49, told_no_more());
    let bread = [("#lunch", "or bread")];
    assert_eq!(unread().await, stands("1", &bread, false));

    let another = Network {
        letters: [20; 32],
        account: 19,
        ..here.clone()
    };
    kept(&items, &another).await;
    assert_eq!(unread().await, stands("0", &[], false));
    kept(&items, &here).await;
    assert_eq!(unread().await, stands("1", &bread, false));

    node.goes_down();
    let (_, said, earlier) = unread().await;
    assert_eq!((said, earlier), (stands("", &bread, true).1, true));
    without(&items, CHAIN).await.unwrap();
    glance(&items, folder.path(), Asks::Every, 3, "en").await;
    let left = items.store.get("talks-told").unwrap();
    assert_eq!(left.as_deref(), Some(&b"{}"[..]), "a network left is kept");
}

/// A notice its network took back.
fn told_no_more() -> Open<Answered> {
    told(false, None)
}

#[tokio::test]
async fn one_thing_is_read_on_by_its_row_once_no_panel_shows_it() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.knows(5, "ada", agent());
    let folder = tempfile::tempdir().unwrap();
    let thing = PanelRow {
        link: Some("@org/work/7".into()),
        ..a_row("write the release notes", PanelMark::Works)
    };
    let panel = Panel {
        progress: Grown(Some(MOVES)),
        ..a_panel(None, vec![thing])
    };
    node.shows([(WORK, panel)]);
    let glance = glance(&items, folder.path(), Asks::Every, 3, "en").await;
    let named = glance.panels[0].rows[0].follows.clone();
    node.shows([]);

    let read = async |named: &str| followed(&items, folder.path(), named, "en").await;
    assert_eq!(read(&named).await, None, "its program has nothing of it");
    let stage = |name: &str| StageMark {
        name: name.into(),
        icon: None,
        color: None,
    };
    *node.moved.lock().unwrap() = Some(Progress {
        title: "Write the release notes".into(),
        who: Some(5),
        line: "reading".into(),
        stages: vec![stage("read"), stage("draft")],
        at: 1,
        running: None,
        over: None,
        drawn: Grown(None),
    });
    let now = read(&named).await.unwrap();
    let link = "duck://net-00000001/@org/work/7";
    assert_eq!(
        (now.title.as_str(), now.link.as_str()),
        ("Write the release notes", link)
    );
    let small = format!("{:?}", now.drawn["small"].piece);
    for shows in ["Write the release notes", "\"ada\"", "2/2", "draft"] {
        assert!(small.contains(shows), "{shows}: {small}");
    }
    assert!(!now.earlier);

    let own = PanelDrawn::of(
        PanelFrame::Small,
        PanelPiece::Press {
            press: PanelPress {
                says: "Stop".into(),
                op: vec![7],
            },
            of: Open::from(PanelPiece::Space),
        },
    );
    let moved = node.moved.lock().unwrap().take();
    *node.moved.lock().unwrap() = moved.map(|moved| Progress {
        drawn: Grown(Some(vec![own])),
        ..moved
    });
    let now = read(&named).await.unwrap();
    let pressed = Piece::Press {
        press: Press {
            says: "Stop".into(),
            chain: CHAIN.into(),
            program: "org/work".into(),
            op: "07".into(),
        },
        of: Box::new(Piece::Space),
    };
    assert_eq!(now.drawn["small"].piece, pressed);
    assert!(
        now.drawn.contains_key("medium"),
        "one it drew nothing for is as usual"
    );

    let elsewhere = named.replace(CHAIN, "gone#00000002");
    assert_eq!(read(&elsewhere).await, None);
    assert_eq!(now.highlight, None);
    node.goes_down();
    let highlight = Own { light: 1, dark: 2 };
    draws_in(&items, highlight).await.unwrap();
    let last = read(&named).await.unwrap();
    assert!(last.earlier);
    assert_eq!(
        last.highlight,
        Some(highlight),
        "it is drawn as the app is now"
    );
    assert_eq!(last.drawn, now.drawn);
    let another = Network {
        account: 19,
        ..row(&node.url)
    };
    kept(&items, &another).await;
    assert_eq!(read(&named).await, None, "it was read as another account");
}
