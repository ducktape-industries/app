//! How this phone reaches the node in use over a link of its own: rows under that node on its network's
//! page (`network`), the phone's end, the node's router and a Mac that keeps the devices beside it out, so
//! a person sees which of them keeps the link shut. A node that answers at its web address is reached
//! without that link, so there the same is said in no alarm.

use super::account;
use super::look::Palette;
use super::row::{Line, Row};
use ducktape_host::backend::HeardDoor;
use ducktape_host::contract::{Door, LOCAL_NETWORK_ON_A_MAC};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{Direct, Silence};
use gpui_kit::{Div, Stateful};
use noded_client::wire::OnRouter;

const STILL_REACHED: Phrase = crate::sentences::most_places_still_connect;

pub(super) fn rows(
    direct: &Direct,
    heard: Option<&HeardDoor>,
    answers_at_address: bool,
    palette: Palette,
    t: Tongue,
) -> Vec<Stateful<Div>> {
    let door = heard.and_then(HeardDoor::read);
    let last = match direct {
        Direct::Open => None,
        _ => heard.map(|heard| heard.at),
    };
    let goes_by_address = answers_at_address & !matches!(direct, Direct::Open | Direct::Offline);
    let ink = match direct {
        Direct::Opening | Direct::Open | Direct::Offline => palette.muted(),
        _ if goes_by_address => palette.muted(),
        Direct::Absent | Direct::Barred | Direct::Unlisted | Direct::Failed(_) => palette.danger(),
    };
    let (title, said) = match goes_by_address {
        true => at_its_address(direct, door.as_ref(), t),
        false => this_end(direct, door.as_ref(), t),
    };
    let link = Row::new("network/link", "icons/smartphone.svg", title, palette)
        .lines(said.map(|said| Line::new(said, ink)))
        .status();
    let mut rows = vec![link];
    let far = door.as_ref().and_then(|door| far_end(door, last, t));
    rows.extend(far.map(|(title, said)| {
        Row::new("network/router", "icons/router.svg", title, palette)
            .under(said)
            .status()
    }));
    let beside = door.as_ref().and_then(|door| kept_from_beside(door, t));
    rows.extend(beside.map(|(title, said)| {
        Row::new("network/beside", "icons/laptop.svg", title, palette)
            .under(said)
            .status()
    }));
    rows
}

fn this_end(direct: &Direct, door: Option<&Door>, t: Tongue) -> (Words, Option<Words>) {
    let why = match direct {
        Direct::Opening => return (say!(t, linking_to_node), None),
        Direct::Open => {
            let title = say!(t, linked_straight_to_node);
            let said = say!(t, what_they_send_each_other);
            return (title, Some(said));
        }
        Direct::Barred => barred(door, t),
        Direct::Absent => say!(t, its_computer_is_asleep_off),
        Direct::Unlisted => say!(t, server_that_tells_where_node),
        Direct::Offline => {
            let said = Silence::Offline.caption("", t);
            return (say!(t, no_link_to_node), said);
        }
        Direct::Failed(why) => why.said(t),
    };
    let title = say!(t, no_link_to_node);
    (title, Some(why))
}

fn at_its_address(direct: &Direct, door: Option<&Door>, t: Tongue) -> (Words, Option<Words>) {
    let why = match direct {
        Direct::Opening => Some(say!(t, trying_to_link_straight_to)),
        Direct::Absent => Some(say!(t, node_isnt_linked_to_server)),
        _ => this_end(direct, door, t).1,
    };
    (say!(t, reached_at_its_web_address), why)
}

fn barred(door: Option<&Door>, t: Tongue) -> Words {
    if door.is_some_and(|door| door.kept_from_beside) {
        return say!(t, if_phone_is_on_nodes_wi_fi);
    }
    match door.map(|door| (&door.router, door.port)) {
        Some((OnRouter::Open { .. }, _)) => say!(t, node_had_way_in_open),
        Some((OnRouter::Refused { .. } | OnRouter::Behind, _)) => {
            say!(t, nodes_router_opened_no_way)
        }
        Some((OnRouter::Unneeded, port)) => say!(t, this_phones_network_or_firewall, port),
        Some((OnRouter::Unasked | OnRouter::Asking, _)) | None => {
            say!(t, this_phones_network_or_nodes)
        }
    }
}

fn far_end(door: &Door, last: Option<i64>, t: Tongue) -> Option<(Words, Words)> {
    let title = said_of(&door.router)?.said(t);
    let said = match last {
        Some(at) => heard(at, t),
        None => advice(door, t),
    };
    Some((title, said))
}

/// What to allow on the node's computer so that a phone beside it links to it. It says when the phone is away too, and
/// however long ago the node was heard: at home, where it matters, the phone may hear nothing.
fn kept_from_beside(door: &Door, t: Tongue) -> Option<(Words, Words)> {
    let title = say!(t, nodes_mac_is_blocking_devices);
    let said = say!(t, on_that_mac_turn_on, page = LOCAL_NETWORK_ON_A_MAC);
    door.kept_from_beside.then_some((title, said))
}

fn heard(at: i64, t: Tongue) -> Words {
    let at = account::minute(at, t);
    say!(t, last_heard_at, at)
}

fn said_of(router: &OnRouter) -> Option<Phrase> {
    match router {
        OnRouter::Open { .. } => Some(crate::sentences::nodes_router_opened_way_in),
        OnRouter::Refused { .. } => Some(crate::sentences::nodes_router_opened_no_way_in),
        OnRouter::Behind => Some(crate::sentences::another_router_stands_before_nodes),
        OnRouter::Unneeded => Some(crate::sentences::node_is_open_to_outside),
        OnRouter::Unasked => Some(crate::sentences::node_asks_its_router_for),
        OnRouter::Asking => None,
    }
}

fn advice(door: &Door, t: Tongue) -> Words {
    let port = door.port;
    let still = STILL_REACHED.said(t);
    let by_hand = say!(t, still_where_one_doesnt_forward, still, port);
    match door.router {
        OnRouter::Open { .. } | OnRouter::Asking => say!(t, your_devices_come_straight_in),
        OnRouter::Refused { .. } => by_hand,
        OnRouter::Behind => say!(t, it_belongs_to_building_or, still),
        OnRouter::Unneeded => say!(t, its_computer_has_internet_address, port),
        OnRouter::Unasked => say!(t, node_toml_there_says_router_port, by_hand),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door(router: OnRouter) -> Door {
        Door {
            port: 50_060,
            router,
            kept_from_beside: false,
        }
    }

    fn refused() -> OnRouter {
        OnRouter::Refused {
            why: "nothing answered".into(),
        }
    }

    #[test]
    fn a_shut_link_names_the_end_to_change_by_the_door_the_node_last_had() {
        let why = |router: Option<OnRouter>| {
            let door = router.map(door);
            let (_, why) = this_end(&Direct::Barred, door.as_ref(), Tongue::brought("ko"));
            why.unwrap().to_string()
        };
        let open = why(Some(OnRouter::Open { port: 40_001 }));
        assert!(
            open.starts_with("컴퓨터 쪽 공유기에서 외부 접속을 허용했지만"),
            "{open}"
        );
        for shut in [refused(), OnRouter::Behind] {
            let shut = why(Some(shut));
            assert!(
                shut.starts_with("컴퓨터 쪽 공유기에서 외부 접속을 허용하지 않았고"),
                "{shut}"
            );
        }
        let unneeded = why(Some(OnRouter::Unneeded));
        assert!(unneeded.contains("방화벽에서 UDP 50060번"), "{unneeded}");
        for unknown in [unneeded, why(Some(OnRouter::Unasked)), why(None)] {
            assert!(
                unknown.starts_with("휴대폰이 사용하는 네트워크나 컴퓨터"),
                "{unknown}"
            );
        }
        let (_, absent) = this_end(&Direct::Absent, None, Tongue::brought("ko"));
        assert!(
            absent
                .unwrap()
                .to_string()
                .starts_with("컴퓨터가 절전 모드이거나")
        );
    }

    #[test]
    fn a_node_that_answers_at_its_address_is_not_called_out_of_reach() {
        for direct in [
            Direct::Opening,
            Direct::Barred,
            Direct::Absent,
            Direct::Unlisted,
        ] {
            let (title, why) = at_its_address(&direct, None, Tongue::ENGLISH);
            assert_eq!(
                title.to_string(),
                "Reached at its web address",
                "{direct:?}"
            );
            let why = why.unwrap().to_string();
            assert!(!why.contains("asleep"), "{direct:?}: {why}");
        }
        let (_, barred) = at_its_address(&Direct::Barred, None, Tongue::ENGLISH);
        assert!(barred.unwrap().to_string().contains("VPN"));
    }

    #[test]
    fn a_link_looked_for_with_no_way_out_is_the_phones_to_mend() {
        let (_, said) = this_end(&Direct::Offline, None, Tongue::ENGLISH);
        let said = said.unwrap().to_string();
        assert!(said.ends_with(" is offline"), "{said}");
    }

    #[test]
    fn a_port_is_forwarded_by_hand_only_where_that_opens_a_way_in() {
        let said = |router| {
            let (_, said) = far_end(&door(router), None, Tongue::ENGLISH).unwrap();
            said.to_string()
        };
        for by_hand in [refused(), OnRouter::Unasked] {
            let said = said(by_hand);
            assert!(said.contains("forward UDP 50060"), "{said}");
        }
        for not in [OnRouter::Open { port: 40_001 }, OnRouter::Behind] {
            let said = said(not);
            assert!(!said.contains("UDP"), "{said}");
        }
    }

    #[test]
    fn a_node_whose_mac_keeps_the_devices_at_home_out_says_where_that_is_allowed() {
        let mut door = door(OnRouter::Open { port: 40_001 });
        assert_eq!(kept_from_beside(&door, Tongue::ENGLISH), None);
        let elsewhere = barred(Some(&door), Tongue::ENGLISH);
        door.kept_from_beside = true;
        let (_, said) = kept_from_beside(&door, Tongue::ENGLISH).unwrap();
        assert!(said.to_string().contains("turn on Ducktape node"), "{said}");
        let at_home = barred(Some(&door), Tongue::ENGLISH);
        assert_ne!(at_home, elsewhere);
        assert!(at_home.to_string().contains("below"), "{at_home}");
    }

    #[test]
    fn a_door_of_a_node_out_of_reach_says_when_it_was_heard() {
        let open = door(OnRouter::Open { port: 40_001 });
        let (title, said) = far_end(&open, Some(0), Tongue::ENGLISH).unwrap();
        assert_eq!(title.to_string(), "The computer's router opened a way in");
        assert!(said.to_string().starts_with("Last heard "), "{said}");
        assert!(far_end(&door(OnRouter::Asking), None, Tongue::ENGLISH).is_none());
    }
}
