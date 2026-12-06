//! Two networks at once, each on its own Net: the console switching to B leaves a pop-out on A
//! with A's network, and a notice of A's opens A's own console beside B's, whose window stays on B
//! (D2).
use super::tests::{desk_of, entities, source, status};
use super::{Entities, Net, Screen, Windows};
use crate::runtime::WindowKey;
use crate::shell::WindowKind;
use gpui_kit::{Bounds, TestAppContext, point, px, size};

const A: &str = "http://127.0.0.1:1";
const B: &str = "http://127.0.0.1:2";

struct Two {
    app: Entities,
    console: WindowKey,
    popped: WindowKey,
    instance: u64,
    a: Net,
    b: Net,
}

fn node(network: &str, height: u64) -> crate::backend::NodeStatus {
    crate::backend::NodeStatus {
        network: network.into(),
        ..status(height)
    }
}

fn net_of(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Net {
    app.windows.read_with(cx, |windows, _| {
        windows.own(key).expect("its window").net.clone()
    })
}

fn chain_of(net: &Net, cx: &TestAppContext) -> String {
    net.session
        .read_with(cx, |session, _| session.get().chain.clone())
}

fn holder(app: &Entities, instance: u64, cx: &TestAppContext) -> WindowKey {
    app.windows.read_with(cx, |windows, cx| {
        let held = windows.by_window().iter().find(|(_, own)| {
            let layout = own.desk.read(cx).get();
            layout.panes.iter().any(|pane| pane.instance == instance)
        });
        *held.expect("the pane is on a desk").0
    })
}

/// A console on A with `program` popped out of it, then switched to B.
fn two(program: &'static str, cx: &mut TestAppContext) -> Two {
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let console = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(A.into(), on_a, cx)
    });
    cx.run_until_parked();
    let a = net_of(&app, console, cx);
    assert_eq!(
        chain_of(&a, cx),
        crate::runtime::chain_of(&node("nets-a", 1)),
        "the console did not reach A"
    );
    a.screen
        .update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    desk_of(&app, console, cx).update(cx, |desk, cx| {
        desk.resize((1280., 764.), cx);
        desk.seed(program, cx);
    });
    let popped = app
        .windows
        .update(cx, |windows, cx| {
            windows.pop_out(console, 0, None, None, cx)
        })
        .expect("popped out");
    cx.run_until_parked();
    let instance = desk_of(&app, popped, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    app.windows
        .update(cx, |windows, cx| windows.switch_through(B.into(), on_b, cx));
    cx.run_until_parked();
    let b = net_of(&app, console, cx);
    Two {
        app,
        console,
        popped,
        instance,
        a,
        b,
    }
}

#[gpui_kit::test]
fn a_popout_keeps_its_network_while_the_console_switches(cx: &mut TestAppContext) {
    let two = two("nets-popout-view", cx);
    let (chain_a, chain_b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    assert_ne!(chain_a, chain_b, "the console did not reach B");
    assert!(
        net_of(&two.app, two.popped, cx) == two.a,
        "the pop-out left A"
    );
    assert_eq!(holder(&two.app, two.instance, cx), two.popped);
    assert!(
        !std::sync::Arc::ptr_eq(&two.a.network, &two.b.network),
        "two chains on one network"
    );
    assert_eq!(two.a.network.chain(), Some(chain_a.as_str()));
    assert_eq!(two.b.network.chain(), Some(chain_b.as_str()));
}

#[gpui_kit::test]
fn another_networks_notice_opens_its_own_console_and_the_front_one_stays(cx: &mut TestAppContext) {
    let two = two("nets-notice-view", cx);
    let opened = crate::runtime::notify::Opened::Link {
        chain: Some(chain_of(&two.a, cx)),
        link: "duck://nets-a/room/1".into(),
    };
    let posted = super::windows::Posted::Banner(opened, None);
    two.app
        .windows
        .update(cx, |windows, cx| windows.posted(posted, cx));
    cx.run_until_parked();
    let front = (two.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("a console in front");
    assert_ne!(front, two.console, "B's window was taken for A");
    assert!(
        net_of(&two.app, front, cx) == two.a,
        "A's console shows another network"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's window left B"
    );
}
