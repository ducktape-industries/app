use super::explorer::*;
use ducktape_host::locale::{Phrase, Words};
use ducktape_host::runtime::artifact::{Entry, Listed};

const DESIGN: &str = "duck://duckpond-725bcad1/files/shared/design";

fn link(path: &str) -> String {
    format!("{DESIGN}{path}")
}

fn folder_holding(page: &str) -> Option<String> {
    page.rsplit_once('/').map(|(folder, _)| folder.to_owned())
}

fn show(explorer: &mut Explorer, page: &str) -> Vec<Ask> {
    explorer.showed(page, folder_holding(page))
}

fn file(path: &str) -> Entry {
    Entry {
        link: link(path),
        name: path.rsplit('/').next().unwrap().to_owned(),
        folder: false,
    }
}

fn folder(path: &str) -> Entry {
    Entry {
        folder: true,
        ..file(path)
    }
}

fn listed(entries: Vec<Entry>, next: Option<Vec<u8>>) -> Result<Listed, Phrase> {
    Ok(Listed { entries, next })
}

fn ask(folder: &str) -> Ask {
    Ask {
        folder: folder.to_owned(),
        after: None,
    }
}

#[test]
fn the_first_page_roots_the_tree_at_its_folder_and_asks_it_once() {
    let mut explorer = Explorer::default();
    assert_eq!(
        show(&mut explorer, &link("/telegram.html")),
        vec![ask(DESIGN)]
    );
    assert_eq!(show(&mut explorer, &link("/system.html")), vec![]);
    assert_eq!(
        explorer.rows(
            Some(&link("/system.html")),
            ducktape_host::locale::Tongue::English
        ),
        vec![
            Row::Head(Words::as_is("Opened")),
            Row::Opened {
                link: link("/system.html"),
                name: "system.html".into(),
                current: true,
            },
            Row::Opened {
                link: link("/telegram.html"),
                name: "telegram.html".into(),
                current: false,
            },
            Row::Head(Words::as_is("/shared/design")),
            Row::Asking {
                folder: DESIGN.into(),
                depth: 0,
            },
        ]
    );
}

#[test]
fn two_folders_on_their_way_are_two_rows() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/index.html"));
    let folders = listed(vec![folder("/app"), folder("/web")], None);
    explorer.answered(&ask(DESIGN), folders);
    let reading = ["/app", "/web"].map(|path| {
        explorer.toggle(&link(path));
        Row::Asking {
            folder: link(path),
            depth: 1,
        }
    });
    let mut rows = explorer.rows(None, ducktape_host::locale::Tongue::English);
    rows.retain(|row| matches!(row, Row::Asking { .. }));
    assert_eq!(rows, reading);
}

#[test]
fn a_page_in_no_files_folder_is_opened_but_roots_no_tree() {
    let mut explorer = Explorer::default();
    let blob = "duck://duckpond-725bcad1/blobs/00ff";
    assert_eq!(explorer.showed(blob, None), vec![]);
    assert_eq!(
        explorer.rows(Some(blob), ducktape_host::locale::Tongue::English),
        vec![
            Row::Head(Words::as_is("Opened")),
            Row::Opened {
                link: blob.into(),
                name: "00ff".into(),
                current: true,
            },
        ]
    );
}

#[test]
fn folders_list_first_and_an_opened_folder_shows_its_entries_under_it() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/telegram.html"));
    explorer.answered(
        &ask(DESIGN),
        listed(vec![file("/telegram.html"), folder("/app")], None),
    );
    assert_eq!(explorer.toggle(&link("/app")), Some(ask(&link("/app"))));
    explorer.answered(
        &ask(&link("/app")),
        listed(vec![file("/app/desk.html")], None),
    );
    let tree: Vec<Row> = explorer
        .rows(None, ducktape_host::locale::Tongue::English)
        .into_iter()
        .skip(3)
        .collect();
    assert_eq!(
        tree,
        vec![
            Row::Folder {
                link: link("/app"),
                name: "app".into(),
                depth: 0,
                open: true,
            },
            Row::File {
                link: link("/app/desk.html"),
                name: "desk.html".into(),
                depth: 1,
                current: false,
            },
            Row::File {
                link: link("/telegram.html"),
                name: "telegram.html".into(),
                depth: 0,
                current: false,
            },
        ]
    );
    assert_eq!(explorer.toggle(&link("/app")), None);
    assert_eq!(
        explorer
            .rows(None, ducktape_host::locale::Tongue::English)
            .len(),
        5
    );
    assert_eq!(explorer.toggle(&link("/app")), None);
}

#[test]
fn a_page_deeper_in_the_tree_keeps_the_root_and_opens_the_folders_down_to_it() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/index.html"));
    assert_eq!(
        show(&mut explorer, &link("/app/phone/home.html")),
        vec![ask(&link("/app")), ask(&link("/app/phone"))]
    );
    assert!(
        matches!(&explorer.rows(None, ducktape_host::locale::Tongue::English)[3], Row::Head(root) if root == "/shared/design")
    );
}

#[test]
fn a_zip_page_roots_at_the_folder_holding_the_zip() {
    let mut explorer = Explorer::default();
    let page = link("/site.zip/docs/index.html");
    assert_eq!(
        explorer.showed(&page, Some(DESIGN.into())),
        vec![ask(DESIGN)]
    );
}

#[test]
fn a_page_outside_the_tree_roots_it_at_its_own_folder() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/index.html"));
    let elsewhere = "duck://duckpond-725bcad1/files/shared/jobs/J-1/board.html";
    assert_eq!(
        show(&mut explorer, elsewhere),
        vec![ask("duck://duckpond-725bcad1/files/shared/jobs/J-1")]
    );
}

#[test]
fn more_asks_the_next_page_once_and_adds_it_in_order() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/b.html"));
    explorer.answered(&ask(DESIGN), listed(vec![file("/b.html")], Some(vec![7])));
    assert_eq!(
        explorer
            .rows(None, ducktape_host::locale::Tongue::English)
            .last(),
        Some(&Row::More {
            folder: DESIGN.into(),
            depth: 0,
        })
    );
    let more = explorer.more(DESIGN).unwrap();
    assert_eq!(more.after, Some(vec![7]));
    assert_eq!(explorer.more(DESIGN), None);
    let last = |explorer: &Explorer| {
        let rows = explorer.rows(None, ducktape_host::locale::Tongue::English);
        rows.last().cloned().unwrap()
    };
    let (folder, depth) = (DESIGN.to_owned(), 0);
    let asking = Row::Asking {
        folder: folder.clone(),
        depth,
    };
    assert_eq!(last(&explorer), asking, "the press shows that it is read");
    let words = Phrase::as_is("the node went away");
    explorer.answered(&more, Err(words.clone()));
    let failed = Row::Failed {
        folder,
        words,
        depth,
    };
    assert_eq!(last(&explorer), failed);
    assert_eq!(explorer.retry(DESIGN), Some(more.clone()));
    assert_eq!(last(&explorer), asking);
    explorer.answered(&more, listed(vec![file("/a.html")], None));
    let names: Vec<Row> = explorer
        .rows(None, ducktape_host::locale::Tongue::English)
        .into_iter()
        .skip(3)
        .collect();
    assert!(
        matches!(&names[..], [Row::File { name: a, .. }, Row::File { name: b, .. }] if a == "a.html" && b == "b.html")
    );
}

#[test]
fn a_failed_listing_says_why_and_is_asked_again() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/b.html"));
    explorer.answered(&ask(DESIGN), Err(Phrase::as_is("the app is on no network")));
    assert_eq!(
        explorer
            .rows(None, ducktape_host::locale::Tongue::English)
            .last(),
        Some(&Row::Failed {
            folder: DESIGN.into(),
            words: Phrase::as_is("the app is on no network"),
            depth: 0,
        })
    );
    assert_eq!(explorer.retry(DESIGN), Some(ask(DESIGN)));
    assert_eq!(explorer.retry(DESIGN), None);
    explorer.answered(&ask(DESIGN), Err(Phrase::as_is("502")));
    assert_eq!(show(&mut explorer, &link("/c.html")), vec![ask(DESIGN)]);
}

#[test]
fn find_lists_the_listed_files_whose_name_holds_it_by_their_path_under_the_root() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/telegram.html"));
    explorer.answered(
        &ask(DESIGN),
        listed(
            vec![
                file("/telegram.html"),
                file("/chat.html"),
                folder("/telegram"),
            ],
            None,
        ),
    );
    explorer.toggle(&link("/telegram"));
    explorer.answered(
        &ask(&link("/telegram")),
        listed(vec![file("/telegram/room.html")], None),
    );
    explorer.toggle(&link("/telegram"));
    explorer.find("Room".into());
    assert_eq!(
        explorer.rows(None, ducktape_host::locale::Tongue::English),
        vec![
            Row::Head(Words::as_is("Opened")),
            Row::Head(Words::as_is("/shared/design")),
            Row::File {
                link: link("/telegram/room.html"),
                name: "telegram/room.html".into(),
                depth: 0,
                current: false,
            },
        ]
    );
}

#[test]
fn a_find_that_finds_nothing_says_so_and_where_it_looked() {
    let mut explorer = Explorer::default();
    show(&mut explorer, &link("/telegram.html"));
    explorer.answered(&ask(DESIGN), listed(vec![file("/telegram.html")], None));
    let missed = |explorer: &Explorer| {
        let rows = explorer.rows(None, ducktape_host::locale::Tongue::English);
        rows.into_iter().find_map(|row| match row {
            Row::Missed(said) => Some(said),
            _ => None,
        })
    };
    assert_eq!(missed(&explorer), None);
    explorer.find("tele".into());
    assert_eq!(missed(&explorer), None);
    explorer.find(" room ".into());
    assert_eq!(
        missed(&explorer),
        Some(Words::as_is(
            "Nothing matches \u{201c}room\u{201d} in the folders opened here."
        ))
    );
}

#[test]
fn only_html_opens_as_a_page() {
    assert!(is_page(&link("/a.HTML")));
    assert!(is_page(&link("/a.htm")));
    assert!(!is_page(&link("/a.md")));
}
