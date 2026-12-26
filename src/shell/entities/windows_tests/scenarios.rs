//! The view-wire's scenarios that hold at this host's level, replayed on it: inputs open windows,
//! each seat's calls go in through its view's request path, the slot's host.methods covers what the
//! scenario recorded, and what the slot hears is read off the kernel's slot feeds, renumbered.
use super::{DESK, Entities, desk_of, floating_console, turn};
use crate::runtime::{WindowKey, slot};
use gpui_kit::{TestAppContext, VisualTestContext};
use serde_json::Value;
use std::collections::BTreeMap;
use view_wire::methods::{self, Capability, Method, former};
use view_wire::scenario::{self, Feed, Kind, Line, Scenario, Seat};

const SLOT: &str = "scenario-sidebar";
const SLOT_BODY: (f32, f32) = (240., 764.);

struct Host<'a> {
    scenario: &'a Scenario,
    app: Entities,
    native: VisualTestContext,
    console: WindowKey,
    chain: String,
    programs: Vec<&'static str>,
    windows: BTreeMap<u32, WindowKey>,
    panes: BTreeMap<(u32, u32), (&'static str, u64)>,
    slot: u64,
    opened: Option<slot::Heard>,
    asked: u64,
}

fn number(key: WindowKey) -> u32 {
    u32::try_from(key.0).unwrap_or(u32::MAX)
}

/// In a process of its own, since the kernel's slot feeds are one per process.
#[gpui_kit::test]
fn every_view_wire_scenario_holding_at_this_hosts_level_plays_on_the_host(cx: &mut TestAppContext) {
    let test = "every_view_wire_scenario_holding_at_this_hosts_level_plays_on_the_host";
    if !crate::alone(module_path!(), test) {
        return;
    }
    let scenarios = scenario::all().expect("the pinned scenarios read");
    let played: Vec<&Scenario> = (scenarios.iter())
        .filter(|scenario| scenario.holds_at(view_wire::WIRE_LEVEL))
        .collect();
    assert!(!played.is_empty(), "no scenario holds at this host's level");
    for scenario in played {
        replay(scenario, cx);
    }
}

fn replay(scenario: &Scenario, cx: &mut TestAppContext) {
    let mut lines = scenario.lines.iter();
    let Some(Line::Open {
        window: 1,
        pane: 0,
        program,
    }) = lines.next()
    else {
        panic!(
            "{}: a scenario this host replays opens window 1 pane 0 first",
            scenario.name
        );
    };
    let program = crate::runtime::intern(program);
    let (app, console, _, native, instance) = floating_console(program, cx);
    let chain = app.windows.read_with(&native, |windows, cx| {
        let own = windows.own(console).expect("the console");
        own.net.session.read(cx).get().chain.clone()
    });
    let mut host = Host {
        scenario,
        app,
        native,
        console,
        chain,
        programs: vec![program],
        windows: BTreeMap::from([(1, console)]),
        panes: BTreeMap::from([((1, 0), (program, instance))]),
        slot: 0,
        opened: None,
        asked: 0,
    };
    crate::runtime::declare_for_test(&host.app.net.network, program, &[Capability::Host]);
    host.list();
    host.seat_the_slot();
    host.methods();
    for line in lines {
        host.play(line);
    }
    let unread = host.opened.as_mut().and_then(|heard| heard.try_recv().ok());
    assert_eq!(
        unread, None,
        "{}: the slot heard an opening the scenario does not",
        scenario.name
    );
}

impl Host<'_> {
    fn list(&mut self) {
        let roster = crate::runtime::Roster::listing(&self.programs);
        self.app
            .rail
            .update(&mut self.native, |rail, cx| rail.read_off(roster, cx));
    }

    fn seat_the_slot(&mut self) {
        crate::runtime::seat_for_test(&self.app.net.network, SLOT, 200);
        crate::runtime::declare_for_test(
            &self.app.net.network,
            SLOT,
            &[Capability::Host, Capability::Slot],
        );
        let net = self.app.windows.read_with(&self.native, |windows, _| {
            windows.own(self.console).expect("the console").net.clone()
        });
        self.app.prefs.update(&mut self.native, |prefs, cx| {
            prefs.set_layout(crate::backend::Layout::Sidebar, cx)
        });
        net.chain.update(&mut self.native, |chain, cx| {
            let mut next = chain.clone();
            next.node = Some(crate::backend::NodeStatus {
                roles: abi::Roles::from_iter([(slot::ROLE, SLOT)]),
                ..super::super::tests::status(1)
            });
            chain.set(next, cx);
        });
        turn(&self.app, &mut self.native);
        let sidebar = self.app.windows.read_with(&self.native, |windows, _| {
            windows
                .own(self.console)
                .expect("the console")
                .sidebar
                .clone()
        });
        self.slot = self.native.update(|_, cx| {
            sidebar.update(cx, |slot, cx| slot.measured(SLOT_BODY, cx));
            let hosted = sidebar.read(cx).hosted();
            hosted
                .expect("the console's slot seats the sidebar")
                .instance
        });
        crate::runtime::declare_for_test(
            &self.app.net.network,
            SLOT,
            &[Capability::Host, Capability::Slot],
        );
        turn(&self.app, &mut self.native);
    }

    fn methods(&mut self) {
        let name = &self.scenario.name;
        for (seat, kinds) in &self.scenario.methods {
            assert_eq!(
                *seat,
                Seat::Slot,
                "{name}: this host answers the slot's host.methods, not {seat:?}'s"
            );
            self.asked += 1;
            let id = 9000 + self.asked;
            let request = view_wire::Request {
                id,
                kind: methods::HostMethods::KIND.to_owned(),
                payload: methods::HostMethods::encode_request(&()),
            };
            crate::runtime::answer_for_test(&self.app.net.network, SLOT, self.slot, request);
            turn(&self.app, &mut self.native);
            let ticks = crate::runtime::ticks_for_test(&self.app.net.network, SLOT);
            let answer = ticks.into_iter().flatten().find_map(|event| match event {
                view_wire::Event::Response {
                    id: answered,
                    result: Ok(reply),
                    ..
                } if answered == id => Some(reply),
                _ => None,
            });
            let hosted = methods::HostMethods::decode_reply(&answer.expect("host.methods answers"))
                .expect("host.methods decodes");
            let missing: Vec<&String> = (kinds.iter())
                .filter(|kind| !hosted.kinds.contains(kind))
                .collect();
            assert!(
                missing.is_empty(),
                "{name}: this host no longer answers the slot {missing:?}, which the scenario's host did; it answers {}",
                serde_json::to_string(&hosted.kinds).unwrap_or_default()
            );
        }
    }

    fn play(&mut self, line: &Line) {
        let name = &self.scenario.name;
        match line {
            Line::Open {
                window,
                pane: 0,
                program,
            } => self.open(*window, program),
            Line::Front { window } => self.front(*window),
            Line::Open { window, pane, .. } => {
                panic!(
                    "{name}: this host opens pane 0 of a window, not pane {pane} of window {window}"
                )
            }
            Line::Call {
                seat,
                kind,
                request,
            } => self.call(*seat, kind, request),
            Line::Item {
                seat: Seat::Slot,
                kind,
                item,
            } => self.heard(kind, item),
            Line::Item { seat, kind, .. } => {
                panic!(
                    "{name}: this host reads the slot's feeds, not {seat:?}'s `{}`",
                    kind.kind
                )
            }
        }
    }

    fn open(&mut self, window: u32, program: &str) {
        let program = crate::runtime::intern(program);
        if !self.programs.contains(&program) {
            self.programs.push(program);
            self.list();
        }
        let before: Vec<WindowKey> = self.windows.values().copied().collect();
        self.app.windows.update(&mut self.native, |windows, cx| {
            windows.open_link_window(
                &windows.home().clone(),
                &format!("duck://{program}"),
                None,
                cx,
            )
        });
        turn(&self.app, &mut self.native);
        let key = self.app.windows.read_with(&self.native, |windows, _| {
            let opened = windows.by_window().keys().find(|key| !before.contains(key));
            *opened.expect("a window of its own")
        });
        let desk = desk_of(&self.app, key, &self.native);
        desk.update(&mut self.native, |desk, cx| desk.resize(DESK, cx));
        crate::runtime::seat_for_test(&self.app.net.network, program, 560);
        crate::runtime::declare_for_test(&self.app.net.network, program, &[Capability::Host]);
        turn(&self.app, &mut self.native);
        let instance = desk.read_with(&self.native, |desk, _| {
            let pane = desk
                .get()
                .panes
                .iter()
                .find(|pane| pane.program() == Some(program));
            pane.expect("the window's pane").instance
        });
        self.windows.insert(window, key);
        self.panes.insert((window, 0), (program, instance));
    }

    fn front(&mut self, window: u32) {
        let key = self.windows[&window];
        let handle = self
            .app
            .windows
            .read_with(&self.native, |windows, _| windows.handles()[&key]);
        let _ = self
            .native
            .update(|_, cx| handle.update(cx, |_, window, _| window.activate_window()));
        turn(&self.app, &mut self.native);
    }

    fn call(&mut self, seat: Seat, kind: &Kind, request: &Value) {
        let (program, instance) = match seat {
            Seat::Slot => (SLOT, self.slot),
            Seat::Pane { window, pane } => self.panes[&(window, pane)],
        };
        if kind.feed != Feed::Asked {
            assert_eq!(
                seat,
                Seat::Slot,
                "{}: this host reads the slot's feeds",
                self.scenario.name
            );
            if kind.kind == former::WatchSlotShowing::KIND {
                self.opened = Some(slot::hear_opened(&self.chain));
            }
            return;
        }
        self.asked += 1;
        let request = view_wire::Request {
            id: 9000 + self.asked,
            kind: kind.kind.to_owned(),
            payload: kind.request(request).expect("a scenario's request encodes"),
        };
        crate::runtime::answer_for_test(&self.app.net.network, program, instance, request);
        turn(&self.app, &mut self.native);
    }

    fn heard(&mut self, kind: &Kind, item: &Value) {
        let name = &self.scenario.name;
        let told = match kind.feed {
            Feed::Each => {
                assert_eq!(
                    kind.kind,
                    former::WatchSlotShowing::KIND,
                    "{name}: no feed of `{}` here",
                    kind.kind
                );
                let opened = self
                    .opened
                    .as_mut()
                    .expect("the slot subscribed to its openings");
                let windows = &self.windows;
                let opened = std::iter::from_fn(|| opened.try_recv().ok())
                    .find(|opened| {
                        windows
                            .values()
                            .any(|key| number(*key) == opened.showing.window)
                    })
                    .unwrap_or_else(|| {
                        panic!("{name}: the slot heard no opening where the scenario says {item}")
                    });
                let asked = former::now(kind.kind, &view_wire::encode(&()));
                let asked = asked.expect("a former name").expect("it asks for nothing");
                let told = asked.answer(&view_wire::encode(&opened));
                told.unwrap().expect("a view of that day has a word for it")
            }
            Feed::State => {
                assert_eq!(
                    kind.kind,
                    methods::WatchSlotWindows::KIND,
                    "{name}: no feed of `{}` here",
                    kind.kind
                );
                view_wire::encode(&slot::windows_for_test(&self.chain, SLOT, self.slot))
            }
            Feed::Asked => unreachable!("a scenario holds no line of an ask's answer"),
        };
        let windows = &self.windows;
        let ours = |hosted: u32| {
            let found = windows.iter().find(|(_, key)| number(**key) == hosted);
            found.map_or(0, |(ours, _)| *ours)
        };
        let heard = kind
            .heard(&told, &ours)
            .expect("what the host told decodes");
        assert_eq!(
            &heard, item,
            "{name}: the slot heard {heard} where the scenario says {item}"
        );
    }
}
