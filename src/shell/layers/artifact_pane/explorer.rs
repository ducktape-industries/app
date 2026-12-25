//! What the Artifact window's files show: the pages this window opened, and the folder of the
//! page it opened first as a tree, each folder listed a page at a time once it is opened.

use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::runtime::artifact::{Entry, Listed};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Listing {
    Asked,
    Shown {
        entries: Vec<Entry>,
        next: Option<Vec<u8>>,
        more: More,
    },
    Failed(Phrase),
}

/// Where the ask for a folder's next page stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum More {
    Unasked,
    Asked,
    Failed(Phrase),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ask {
    pub(super) folder: String,
    pub(super) after: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Head(Words),
    Opened {
        link: String,
        name: String,
        current: bool,
    },
    Folder {
        link: String,
        name: String,
        depth: usize,
        open: bool,
    },
    File {
        link: String,
        name: String,
        depth: usize,
        current: bool,
    },
    Asking {
        folder: String,
        depth: usize,
    },
    More {
        folder: String,
        depth: usize,
    },
    Failed {
        folder: String,
        words: Phrase,
        depth: usize,
    },
    Missed(Words),
}

#[derive(Default)]
pub(super) struct Explorer {
    root: Option<String>,
    opened: Vec<String>,
    open: BTreeSet<String>,
    listed: BTreeMap<String, Listing>,
    find: String,
}

fn parsed(link: &str) -> Option<ducklink::Link> {
    ducklink::Link::parse(link).ok()
}

fn name_of(link: &str) -> String {
    parsed(link)
        .and_then(|link| link.tail.last().cloned())
        .unwrap_or_else(|| link.to_owned())
}

pub(super) fn path_of(link: &str) -> String {
    parsed(link).map_or_else(
        || link.to_owned(),
        |link| format!("/{}", link.tail.join("/")),
    )
}

fn folders_between(root: &str, folder: &str) -> Option<Vec<String>> {
    let root = parsed(root)?;
    let page = parsed(folder)?;
    let same_files = root.chain == page.chain && root.program == page.program;
    let under = same_files && page.tail.starts_with(&root.tail);
    if !under {
        return None;
    }
    let between = (root.tail.len() + 1..=page.tail.len())
        .filter_map(|depth| {
            ducklink::Link::new(
                page.chain.clone(),
                &page.program,
                page.tail[..depth].to_vec(),
            )
            .ok()
            .map(|link| link.to_string())
        })
        .collect();
    Some(between)
}

pub(super) fn is_page(link: &str) -> bool {
    let name = name_of(link).to_ascii_lowercase();
    name.ends_with(".html") || name.ends_with(".htm")
}

fn in_order(entries: &mut [Entry]) {
    entries.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.cmp(&b.name)));
}

impl Explorer {
    pub(super) fn showed(&mut self, page: &str, folder: Option<String>) -> Vec<Ask> {
        if !self.opened.iter().any(|opened| opened == page) {
            self.opened.push(page.to_owned());
        }
        let Some(folder) = folder else {
            return Vec::new();
        };
        let inside = self
            .root
            .as_deref()
            .and_then(|root| folders_between(root, &folder));
        let (root, between) = match (self.root.clone(), inside) {
            (Some(root), Some(between)) => (root, between),
            _ => (folder, Vec::new()),
        };
        self.root = Some(root.clone());
        let mut asks: Vec<Ask> = self.asked(&root).into_iter().collect();
        for folder in between {
            self.open.insert(folder.clone());
            asks.extend(self.asked(&folder));
        }
        asks
    }

    fn asked(&mut self, folder: &str) -> Option<Ask> {
        let listed_or_asked = matches!(
            self.listed.get(folder),
            Some(Listing::Asked | Listing::Shown { .. })
        );
        if listed_or_asked {
            return None;
        }
        self.listed.insert(folder.to_owned(), Listing::Asked);
        Some(Ask {
            folder: folder.to_owned(),
            after: None,
        })
    }

    pub(super) fn retry(&mut self, folder: &str) -> Option<Ask> {
        self.more(folder).or_else(|| self.asked(folder))
    }

    pub(super) fn toggle(&mut self, folder: &str) -> Option<Ask> {
        if self.open.remove(folder) {
            return None;
        }
        self.open.insert(folder.to_owned());
        self.asked(folder)
    }

    pub(super) fn more(&mut self, folder: &str) -> Option<Ask> {
        let Some(Listing::Shown {
            next: Some(next),
            more,
            ..
        }) = self.listed.get_mut(folder)
        else {
            return None;
        };
        if *more == More::Asked {
            return None;
        }
        *more = More::Asked;
        Some(Ask {
            folder: folder.to_owned(),
            after: Some(next.clone()),
        })
    }

    pub(super) fn answered(&mut self, ask: &Ask, answer: Result<Listed, Phrase>) {
        let listing = self.listed.get_mut(&ask.folder);
        let next_page = ask.after.is_some();
        match (listing, answer, next_page) {
            (None, _, _) => {}
            (
                Some(Listing::Shown {
                    entries,
                    next,
                    more,
                }),
                Ok(listed),
                true,
            ) => {
                entries.extend(listed.entries);
                in_order(entries);
                *next = listed.next;
                *more = More::Unasked;
            }
            (Some(Listing::Shown { more, .. }), Err(words), true) => *more = More::Failed(words),
            (Some(listing), Ok(mut listed), _) => {
                in_order(&mut listed.entries);
                *listing = Listing::Shown {
                    entries: listed.entries,
                    next: listed.next,
                    more: More::Unasked,
                };
            }
            (Some(listing), Err(words), _) => *listing = Listing::Failed(words),
        }
    }

    pub(super) fn find(&mut self, text: String) {
        self.find = text;
    }

    pub(super) fn rows(&self, current: Option<&str>, t: Tongue) -> Vec<Row> {
        let find = self.find.trim().to_lowercase();
        let found = |name: &str| find.is_empty() || name.to_lowercase().contains(&find);
        let mut rows = vec![Row::Head(t.says("Opened", "열어 본 항목"))];
        rows.extend(self.opened.iter().rev().filter_map(|link| {
            let name = name_of(link);
            found(&name).then(|| Row::Opened {
                link: link.clone(),
                current: Some(link.as_str()) == current,
                name,
            })
        }));
        if let Some(root) = &self.root {
            rows.push(Row::Head(Words::as_is(path_of(root))));
            match find.is_empty() {
                true => self.tree(root, 0, current, &mut rows),
                false => self.found(root, &found, current, &mut rows),
            }
        }
        let root = self.root.as_ref().and_then(|root| self.listed.get(root));
        let unread = matches!(root, Some(Listing::Asked | Listing::Failed(_)));
        let empty = rows.iter().all(|row| matches!(row, Row::Head(_)));
        let missed = empty && !unread && !find.is_empty();
        rows.extend(missed.then(|| {
            let sought = self.find.trim();
            Row::Missed(t.says(
                format!("Nothing matches \u{201c}{sought}\u{201d} in the folders opened here."),
                format!("여기서 연 폴더에는 \u{201c}{sought}\u{201d}와(과) 맞는 항목이 없습니다."),
            ))
        }));
        rows
    }

    fn tree(&self, folder: &str, depth: usize, current: Option<&str>, rows: &mut Vec<Row>) {
        let folder_of = || folder.to_owned();
        let asking = || Row::Asking {
            folder: folder_of(),
            depth,
        };
        let failed = |words: &Phrase| Row::Failed {
            folder: folder_of(),
            words: words.clone(),
            depth,
        };
        let (entries, next, more) = match self.listed.get(folder) {
            None | Some(Listing::Asked) => return rows.push(asking()),
            Some(Listing::Failed(words)) => return rows.push(failed(words)),
            Some(Listing::Shown {
                entries,
                next,
                more,
            }) => (entries, next, more),
        };
        for entry in entries {
            if !entry.folder {
                rows.push(Row::File {
                    link: entry.link.clone(),
                    name: entry.name.clone(),
                    depth,
                    current: Some(entry.link.as_str()) == current,
                });
                continue;
            }
            let open = self.open.contains(&entry.link);
            rows.push(Row::Folder {
                link: entry.link.clone(),
                name: entry.name.clone(),
                depth,
                open,
            });
            if open {
                self.tree(&entry.link, depth + 1, current, rows);
            }
        }
        if next.is_some() {
            rows.push(match more {
                More::Unasked => Row::More {
                    folder: folder_of(),
                    depth,
                },
                More::Asked => asking(),
                More::Failed(words) => failed(words),
            });
        }
    }

    fn found(
        &self,
        folder: &str,
        found: &impl Fn(&str) -> bool,
        current: Option<&str>,
        rows: &mut Vec<Row>,
    ) {
        let Some(Listing::Shown { entries, .. }) = self.listed.get(folder) else {
            return;
        };
        let root = self.root.as_deref().map(path_of).unwrap_or_default();
        for entry in entries {
            if entry.folder {
                self.found(&entry.link, found, current, rows);
                continue;
            }
            if found(&entry.name) {
                let path = path_of(&entry.link);
                let under_root = path.strip_prefix(&root).unwrap_or(&path);
                rows.push(Row::File {
                    link: entry.link.clone(),
                    name: under_root.trim_start_matches('/').to_owned(),
                    depth: 0,
                    current: Some(entry.link.as_str()) == current,
                });
            }
        }
    }
}
