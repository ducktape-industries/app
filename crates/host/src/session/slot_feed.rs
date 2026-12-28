//! What a shell tells the view in its network's `sidebar` slot, the same from the desktop's windows and the phone's
//! stack: the program in the role, read off the kept program list until a node answers, the rail and which of its
//! programs have no door of their own, the notification centre's unread items, and a pane coming to show an item.
use super::{Chain, Notifications, Rail};
use crate::locale::{Phrase, Tongue};
use crate::runtime::{Door, RailRow, Ships, intern, slot};
use view_wire::methods::{
    SlotDoorless, SlotFace, SlotPlace, SlotRail, SlotRow, SlotShowing, SlotUnread, SlotUnreadItem,
};

pub fn sidebar_of(chain: &Chain, rail: &Rail) -> Option<&'static str> {
    let Some(node) = &chain.node else {
        return rail.slotted();
    };
    let program = node.roles.bound(slot::ROLE).ok()?;
    Some(intern(program))
}

/// Whether the network is known to name no program in the role: its node's roles say so, or the kept
/// ones until it answers, whatever the program list holds by then. Before either is read this is false.
pub fn has_no_sidebar(chain: &Chain, rail: &Rail) -> bool {
    let names_none = |roles: &abi::Roles| roles.bound(slot::ROLE).is_err();
    match &chain.node {
        Some(node) => names_none(&node.roles),
        None => rail.kept_roles().is_some_and(|roles| names_none(&roles)),
    }
}

pub fn publish_rail(chain: &str, rail: &Rail, reader: Tongue) {
    let views = || (rail.rows().iter()).filter(|row| row.ships == Ships::View);
    slot::publish_doorless(chain, doorless_of(views()));
    let rows = views()
        .map(|row| told(row, rail.badge(row.program), reader))
        .collect();
    slot::publish_rail(chain, SlotRail { rows }, reader);
}

/// The English of `phrase` where its reader is told another, for who looks for it by that.
fn also(phrase: &Phrase, reader: Tongue) -> String {
    let translated = phrase.translated(reader);
    translated.map_or_else(String::new, |_| phrase.english().into())
}

fn told(row: &RailRow, badge: i64, reader: Tongue) -> SlotRow {
    let places = row.places.iter().map(|place| SlotPlace {
        route: place.route.clone(),
        icon: place.icon.clone(),
        name: place.name.said(reader).into(),
        also: also(&place.name, reader),
    });
    SlotRow {
        program: row.program.to_owned(),
        label: row.label.said(reader).into(),
        group: row.group_name().map(String::from),
        badge,
        face: Some(SlotFace {
            icon: row.icon.clone(),
            tint: row.tint,
        }),
        places: places.collect(),
        group_said: (row.group.as_ref())
            .and_then(|group| group.translated(reader))
            .map(String::from),
        also: also(&row.label, reader),
    }
}

fn doorless_of<'a>(views: impl Iterator<Item = &'a RailRow>) -> SlotDoorless {
    let programs = views
        .filter(|row| row.door == Door::LinksOnly)
        .map(|row| row.program.to_owned())
        .collect();
    SlotDoorless { programs }
}

pub fn publish_unread(notifications: &Notifications) {
    let items = (notifications.unread_items().into_iter())
        .map(|item| SlotUnreadItem {
            program: item.program,
            item: item.item,
            title: item.title,
            unread: item.unread,
            posted: u64::try_from(item.posted).unwrap_or(0),
        })
        .collect();
    slot::publish_unread(notifications.chain(), SlotUnread { items });
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub item: Option<String>,
    pub title: Option<String>,
}

pub fn opening(
    (window, program): (u32, &str),
    before: Named,
    after: Named,
    origin_of: impl FnOnce(&str) -> Option<u64>,
) -> Option<(SlotShowing, Option<u64>)> {
    let retitled = before.item == after.item;
    if retitled && before.title == after.title {
        return None;
    }
    let item = after.item?;
    let (origin, before) = match retitled {
        true => (None, String::new()),
        false => (origin_of(&item), before.item.unwrap_or_default()),
    };
    let showing = SlotShowing {
        window,
        program: program.to_owned(),
        item,
        title: after.title.unwrap_or_default(),
        retitled,
        before,
    };
    Some((showing, origin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{Place, shown_for_test};

    fn named(item: Option<&str>, title: Option<&str>) -> Named {
        Named {
            item: item.map(str::to_owned),
            title: title.map(str::to_owned),
        }
    }

    #[test]
    fn a_pane_tells_an_opening_as_its_item_comes_and_a_retitle_as_its_items_title_moves() {
        let told = |before: Named, after: Named| {
            opening((3, "chat"), before, after, |item| {
                assert_eq!(item, "general");
                Some(7)
            })
            .map(|(showing, origin)| (showing.retitled, showing.before, origin))
        };
        let general = || named(Some("general"), Some("#general"));
        assert_eq!(told(named(None, None), named(None, Some("Chat"))), None);
        assert_eq!(told(general(), general()), None);
        assert_eq!(
            told(named(None, None), general()),
            Some((false, String::new(), Some(7)))
        );
        assert_eq!(
            told(general(), named(None, Some("#lobby"))),
            None,
            "a pane between places tells nothing: its title waits for its item"
        );
        assert_eq!(
            told(named(Some("random"), None), general()),
            Some((false, "random".to_owned(), Some(7)))
        );
        assert_eq!(
            told(named(Some("general"), Some("Chat")), general()),
            Some((true, String::new(), None))
        );
    }

    #[test]
    fn a_program_still_loading_is_told_by_its_names_in_the_readers_language_and_its_face() {
        let row = RailRow {
            program: "tasks",
            label: shown_for_test("Tasks", "할 일"),
            icon: "icons/hammer.svg".into(),
            tint: view_wire::manifest::Tint::Blue,
            group: Some(shown_for_test("Monitor", "모니터링")),
            description: Phrase::default(),
            places: vec![Place {
                route: "mine".into(),
                icon: "icons/user.svg".into(),
                name: shown_for_test("Mine", "내 일"),
            }],
            note: Some(crate::runtime::Note::Loading),
            ships: Ships::View,
            prep: crate::runtime::Prep::Reading,
            door: Door::Rail,
        };
        let face = SlotFace {
            icon: row.icon.clone(),
            tint: row.tint,
        };
        let place = |name: &str, also: &str| SlotPlace {
            route: "mine".into(),
            icon: "icons/user.svg".into(),
            name: name.into(),
            also: also.into(),
        };
        let english = SlotRow {
            program: "tasks".into(),
            label: "Tasks".into(),
            group: Some("Monitor".into()),
            badge: 3,
            face: Some(face),
            places: vec![place("Mine", "")],
            group_said: None,
            also: String::new(),
        };
        assert_eq!(told(&row, 3, Tongue::ENGLISH), english);
        let korean = SlotRow {
            label: "할 일".into(),
            places: vec![place("내 일", "Mine")],
            group_said: Some("모니터링".into()),
            also: "Tasks".into(),
            ..english
        };
        assert_eq!(told(&row, 3, Tongue::brought("ko")), korean);
    }

    #[test]
    fn the_slot_hears_which_views_on_the_rail_have_no_door_of_their_own() {
        let row = |program: &'static str, ships, door| crate::runtime::RailRow {
            program,
            label: Phrase::as_is(program),
            icon: String::new(),
            tint: view_wire::manifest::Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: None,
            ships,
            prep: crate::runtime::Prep::Settled,
            door,
        };
        let rows = [
            row("chat", Ships::View, Door::Rail),
            row("conversations", Ships::View, Door::LinksOnly),
            row("profile", Ships::View, Door::LinksOnly),
            row("identity", Ships::View, Door::Settings),
        ];
        assert_eq!(
            doorless_of(rows.iter()).programs,
            ["conversations", "profile"]
        );
        assert!(doorless_of(rows[..1].iter()).programs.is_empty());
    }
}
