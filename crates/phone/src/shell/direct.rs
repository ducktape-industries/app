//! How this phone reaches the node in use over a link of its own: two rows under that node on its
//! network's page (`network`), the phone's end and the node's router, so a person sees which of the
//! two keeps the link shut.

use super::account;
use super::look::{self, Palette};
use ducktape_host::backend::HeardDoor;
use ducktape_host::contract::Door;
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::session::Direct;
use gpui_kit::{Div, FontWeight, ParentElement as _, Stateful};
use noded_client::wire::OnRouter;

const STILL_REACHED: Both<&str> =
    Both::new("Most places still connect.", "대개는 그래도 이어집니다.");

pub(super) fn rows(
    direct: &Direct,
    heard: Option<&HeardDoor>,
    palette: Palette,
    t: Tongue,
) -> Vec<Stateful<Div>> {
    let door = heard.and_then(HeardDoor::read);
    let last = match direct {
        Direct::Open => None,
        _ => heard.map(|heard| heard.at),
    };
    let ink = match direct {
        Direct::Opening | Direct::Open => palette.muted(),
        Direct::Barred | Direct::Absent | Direct::Failed(_) => palette.danger(),
    };
    let caption = |said: Words, ink| look::text(look::CAPTION, FontWeight::NORMAL, ink).child(said);
    let (title, said) = this_end(direct, door.as_ref(), t);
    let said = said.map(|said| caption(said, ink));
    let mut rows = vec![account::row(
        "network/link",
        "icons/smartphone.svg",
        title,
        said,
        palette,
    )];
    let far = door.and_then(|door| far_end(&door, last, t));
    rows.extend(far.map(|(title, said)| {
        let said = Some(caption(said, palette.muted()));
        account::row("network/router", "icons/router.svg", title, said, palette)
    }));
    rows
}

fn this_end(direct: &Direct, door: Option<&Door>, t: Tongue) -> (Words, Option<Words>) {
    let why = match direct {
        Direct::Opening => return (t.says("Linking to the node…", "노드에 연결하는 중…"), None),
        Direct::Open => {
            let title = t.says("Linked straight to the node", "노드에 바로 연결돼 있습니다");
            let said = t.says(
                "What they send each other passes through nobody's server.",
                "주고받는 내용은 누구의 서버도 거치지 않습니다.",
            );
            return (title, Some(said));
        }
        Direct::Barred => barred(door, t),
        Direct::Absent => t.says(
            "The node is off, or its computer is not on the internet.",
            "노드가 꺼져 있거나, 그 컴퓨터가 인터넷에 연결돼 있지 않습니다.",
        ),
        Direct::Failed(why) => why.of(t).clone(),
    };
    let title = t.says("No link to the node", "노드에 연결하지 못했습니다");
    (title, Some(why))
}

fn barred(door: Option<&Door>, t: Tongue) -> Words {
    match door.map(|door| (&door.router, door.port)) {
        Some((OnRouter::Open { .. }, _)) => t.says(
            "The node had a way in open, so the network this phone is on now most likely blocks it. \
             Try another Wi-Fi or mobile data.",
            "노드 쪽 문은 열려 있었습니다. 이 휴대폰이 지금 쓰는 네트워크가 막는 것 같으니 다른 와이파이나 \
             모바일 데이터로 바꿔 보세요.",
        ),
        Some((OnRouter::Refused { .. } | OnRouter::Behind, _)) => t.says(
            "The node's router opened no way in, and no link got through from the network this phone \
             is on now. Try another Wi-Fi or mobile data.",
            "노드의 공유기가 문을 열어 주지 않았고, 이 휴대폰이 지금 쓰는 네트워크에서는 연결이 되지 \
             않았습니다. 다른 와이파이나 모바일 데이터로 바꿔 보세요.",
        ),
        Some((OnRouter::Unneeded, port)) => t.says(
            format!(
                "This phone's network or a firewall at the node may block it. Try another Wi-Fi or \
                 mobile data, or let UDP {port} in through that firewall."
            ),
            format!(
                "이 휴대폰의 네트워크나 노드 쪽 방화벽이 막고 있을 수 있습니다. 다른 와이파이나 모바일 \
                 데이터로 바꿔 보시거나, 그 방화벽에서 UDP {port}번을 열어 주세요."
            ),
        ),
        Some((OnRouter::Unasked | OnRouter::Asking, _)) | None => t.says(
            "This phone's network or the node's may block it. Try another Wi-Fi or mobile data.",
            "이 휴대폰의 네트워크나 노드의 네트워크가 막고 있을 수 있습니다. 다른 와이파이나 모바일 데이터로 \
             바꿔 보세요.",
        ),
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

fn heard(at: i64, t: Tongue) -> Words {
    let at = account::minute(at, t);
    t.says(
        format!("Last heard {at}"),
        format!("{at}에 마지막으로 들었습니다"),
    )
}

fn said_of(router: &OnRouter) -> Option<Both<&'static str>> {
    match router {
        OnRouter::Open { .. } => Some(Both::new(
            "The node's router opened a way in",
            "노드의 공유기가 문을 열었습니다",
        )),
        OnRouter::Refused { .. } => Some(Both::new(
            "The node's router opened no way in",
            "노드의 공유기가 문을 열어 주지 않았습니다",
        )),
        OnRouter::Behind => Some(Both::new(
            "Another router stands before the node's",
            "노드의 공유기 앞에 공유기가 하나 더 있습니다",
        )),
        OnRouter::Unneeded => Some(Both::new(
            "The node is open to the outside by itself",
            "밖에서 노드로 바로 들어갈 수 있습니다",
        )),
        OnRouter::Unasked => Some(Both::new(
            "The node asks its router for nothing",
            "노드가 공유기에 묻지 않습니다",
        )),
        OnRouter::Asking => None,
    }
}

fn advice(door: &Door, t: Tongue) -> Words {
    let port = door.port;
    let still = STILL_REACHED.said(t);
    let by_hand = t.says(
        format!(
            "{still} Where one doesn't, forward UDP {port} to the node's computer in that router's \
             settings."
        ),
        format!(
            "{still} 이어지지 않는 곳이 있으면 그 공유기 설정에서 UDP {port}번을 노드가 있는 컴퓨터로 보내 \
             주세요."
        ),
    );
    match door.router {
        OnRouter::Open { .. } | OnRouter::Asking => t.says(
            "Your devices come straight in there from outside.",
            "밖에 있는 내 기기가 그리로 바로 들어옵니다.",
        ),
        OnRouter::Refused { .. } => by_hand,
        OnRouter::Behind => t.says(
            format!("It belongs to the building or carrier, so no way in can be opened. {still}"),
            format!("건물이나 통신사의 것이라 밖에서 들어오는 문을 열 수 없습니다. {still}"),
        ),
        OnRouter::Unneeded => t.says(
            format!(
                "Its computer has an internet address of its own. A firewall there has to let UDP \
                 {port} in."
            ),
            format!(
                "그 컴퓨터는 자기 인터넷 주소가 있습니다. 방화벽을 쓰면 UDP {port}번을 열어 주세요."
            ),
        ),
        OnRouter::Unasked => t.says(
            format!("node.toml there says router_port = false. {by_hand}"),
            format!("그 컴퓨터의 node.toml에 router_port = false로 적혀 있습니다. {by_hand}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door(router: OnRouter) -> Door {
        Door {
            port: 50_060,
            router,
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
            let (_, why) = this_end(&Direct::Barred, door.as_ref(), Tongue::Korean);
            why.unwrap().to_string()
        };
        let open = why(Some(OnRouter::Open { port: 40_001 }));
        assert!(open.starts_with("노드 쪽 문은 열려 있었습니다."), "{open}");
        for shut in [refused(), OnRouter::Behind] {
            let shut = why(Some(shut));
            assert!(
                shut.starts_with("노드의 공유기가 문을 열어 주지 않았고"),
                "{shut}"
            );
        }
        let unneeded = why(Some(OnRouter::Unneeded));
        assert!(unneeded.contains("방화벽에서 UDP 50060번"), "{unneeded}");
        for unknown in [unneeded, why(Some(OnRouter::Unasked)), why(None)] {
            assert!(
                unknown.starts_with("이 휴대폰의 네트워크나 노드"),
                "{unknown}"
            );
        }
        let (_, absent) = this_end(&Direct::Absent, None, Tongue::Korean);
        assert!(absent.unwrap().to_string().starts_with("노드가 꺼져"));
    }

    #[test]
    fn a_port_is_forwarded_by_hand_only_where_that_opens_a_way_in() {
        let said = |router| {
            let (_, said) = far_end(&door(router), None, Tongue::English).unwrap();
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
    fn a_door_of_a_node_out_of_reach_says_when_it_was_heard() {
        let open = door(OnRouter::Open { port: 40_001 });
        let (title, said) = far_end(&open, Some(0), Tongue::English).unwrap();
        assert_eq!(title.to_string(), "The node's router opened a way in");
        assert!(said.to_string().starts_with("Last heard "), "{said}");
        assert!(far_end(&door(OnRouter::Asking), None, Tongue::English).is_none());
    }
}
