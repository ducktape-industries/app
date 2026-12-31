//! The layers' fixture: a console window drawn from a `Seed` (the app's
//! stores and the entities' values), opened the way the app opens it
//! (`Windows::open`), as `panes_tests::console` and `screens_tests::open`
//! build theirs; and the calls the tests make on the entities, as the
//! controls make them.
use super::super::entities::{
    self, AccountState, Chain, Entities, KnownState, Overlay, Prefs, Screen, Secret, SessionState,
};
use super::super::layouts::DrawnLayout;
use super::super::{PaneMessage, WindowKey, WindowKind};
use super::{NETWORK_RAIL, SIDEBAR, WindowRoot};
use crate::runtime::Roster;
use crate::runtime::notify::CenterHandle;
use crate::ui::layout::Layout;
use ducktape_host::ax::held;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Styled as _, TestAppContext,
    VisualTestContext, WeakEntity, point, px, size,
};
use view_wire as wire;

pub(in crate::shell) struct Seed {
    pub(in crate::shell) roster: Roster,
    pub(in crate::shell) center: CenterHandle,
    pub(in crate::shell) known: KnownState,
    pub(in crate::shell) session: SessionState,
    pub(in crate::shell) chain: Chain,
    pub(in crate::shell) account: AccountState,
    pub(in crate::shell) screen: Screen,
    pub(in crate::shell) phrase: Option<Secret>,
    pub(in crate::shell) found: Option<noded_client::join::Request>,
    pub(in crate::shell) prefs: Prefs,
    pub(in crate::shell) active: Option<&'static str>,
    pub(in crate::shell) layout: Option<Layout>,
    pub(in crate::shell) toast: ducktape_host::locale::Phrase,
}

impl Seed {
    pub(in crate::shell) fn boot() -> Self {
        let known = KnownState::load();
        Self {
            roster: Default::default(),
            center: Default::default(),
            session: SessionState::booted(&known),
            known,
            chain: Chain::default(),
            account: AccountState::default(),
            screen: Screen::Connect,
            phrase: None,
            found: None,
            prefs: Prefs {
                intro_waits: false,
                ..Prefs::load()
            },
            active: None,
            layout: None,
            toast: ducktape_host::locale::Phrase::default(),
        }
    }

    pub(in crate::shell) fn drawn_as(mut self, layout: DrawnLayout) -> Self {
        let (chosen, node) = drawn_for(layout);
        self.prefs.layout = Some(chosen);
        self.chain.node = node;
        self
    }
}

/// What has a console drawn as `layout`: the layout chosen, and what its node told. The bar stands
/// where the node names no program in the `sidebar` role.
fn drawn_for(layout: DrawnLayout) -> (crate::backend::Layout, Option<crate::backend::NodeStatus>) {
    use crate::backend::Layout;
    match layout {
        DrawnLayout::Bar => (Layout::Sidebar, Some(entities::tests::status(1))),
        DrawnLayout::Sidebar => (Layout::Sidebar, None),
        DrawnLayout::Headless => (Layout::Headless, None),
    }
}

pub(in crate::shell) fn draw_as(app: &Entities, layout: DrawnLayout, cx: &mut TestAppContext) {
    let (chosen, node) = drawn_for(layout);
    app.chain.update(cx, |chain, cx| {
        let told = Chain {
            node,
            ..chain.clone()
        };
        chain.set(told, cx);
    });
    app.prefs
        .update(cx, |prefs, cx| prefs.set_layout(chosen, cx));
    cx.run_until_parked();
}

pub(in crate::shell) const WINDOW: (f32, f32) = (1280., 800.);

/// The view in the pane `console` opens with.
pub(in crate::shell) const CONSOLES_VIEW: &str = "pane-ax-test";

/// Where a console's desk starts: beside the networks and the column, at the window's top.
pub(in crate::shell) const DESK_AT: (f32, f32) = (NETWORK_RAIL + SIDEBAR, 0.);

pub(in crate::shell) fn open_console(
    seed: impl Into<Seed>,
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    let at = Bounds::new(point(px(0.), px(0.)), size(px(WINDOW.0), px(WINDOW.1)));
    open_with(seed, cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    })
}

/// A console that shows another network by the time its window stands.
pub(in crate::shell) fn open_moved_on(
    seed: impl Into<Seed>,
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    open_with(seed, cx, |windows, cx| {
        let key = windows.open(WindowKind::Console, None, None, cx);
        windows.leave(cx);
        key
    })
}

pub(in crate::shell) fn open_app(
    seed: impl Into<Seed>,
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    open_with(seed, cx, |windows, cx| windows.open_with_the_mark(cx))
}

pub(in crate::shell) fn open_live(
    seed: impl Into<Seed>,
    program: &'static str,
    cx: &mut TestAppContext,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    open_with(seed, cx, |windows, cx| {
        windows.open_live(program, cx);
        windows.console().expect("the live window is the console")
    })
}

/// The apps a test opened: each holds windows of its own.
#[derive(Default)]
struct Opened(Vec<WeakEntity<entities::Windows>>);

impl gpui_kit::Global for Opened {}

fn open_with(
    seed: impl Into<Seed>,
    cx: &mut TestAppContext,
    open: impl FnOnce(&mut entities::Windows, &mut gpui_kit::Context<entities::Windows>) -> WindowKey,
) -> (Entities, WindowKey, Entity<WindowRoot>, VisualTestContext) {
    cx.update(begun);
    let (app, layout) = cx.update(|cx| seeded(seed.into(), cx));
    let windows = app.windows.downgrade();
    cx.update(|cx| cx.default_global::<Opened>().0.push(windows));
    held::at_the_end(cx, |window, cx| {
        let mut opened = cx
            .global::<Opened>()
            .0
            .iter()
            .filter_map(WeakEntity::upgrade);
        opened.find_map(|windows| told(windows.read(cx), window, cx))
    });
    let key = app.windows.update(cx, open);
    cx.run_until_parked();
    if let Some(layout) = layout {
        let desk = entities::tests::desk_of(&app, key, cx);
        desk.update(cx, |desk, cx| {
            desk.set(layout, cx);
        });
    }
    let (handle, view) = (app.windows).read_with(cx, |windows, cx| {
        (windows.handles()[&key], windows.root(key, cx))
    });
    cx.update_window(handle, |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .unwrap();
    (app, key, view, VisualTestContext::from_window(handle, cx))
}

fn told(
    windows: &entities::Windows,
    window: AnyWindowHandle,
    cx: &gpui_kit::App,
) -> Option<held::Told> {
    let (name, key, _) = windows
        .served()
        .into_iter()
        .find(|(_, _, handle)| *handle == window)?;
    let own = windows.own(key)?;
    let on_the_desk = *own.net.screen.read(cx).get() == Screen::Desk;
    let chords = super::super::chords(ducktape_host::locale::Tongue::of(cx), cx).into_iter();
    Some(held::Told {
        name,
        launcher: own.kind == WindowKind::Console && !on_the_desk,
        fingers: false,
        chords: chords
            .map(|(name, chord)| (String::from(name), chord))
            .collect(),
    })
}

fn begun(cx: &mut gpui_kit::App) {
    gpui_kit::init(cx);
    ducktape_host::ax::natives::serve(cx);
}

fn seeded(seed: Seed, cx: &mut gpui_kit::App) -> (Entities, Option<Layout>) {
    let Seed {
        roster,
        center,
        known,
        session,
        chain,
        account,
        screen,
        phrase,
        found,
        prefs,
        active,
        layout,
        toast,
    } = seed;
    let app = entities::Entities::for_test(roster, center, cx);
    entities::Windows::forget_closed(&app.windows, cx);
    app.known.update(cx, |it, cx| it.seed(known, cx));
    app.session.update(cx, |it, cx| it.seed(session, cx));
    app.chain.update(cx, |it, cx| {
        it.set(chain, cx);
    });
    app.account
        .update(cx, |it, cx| it.seed(account, phrase, found, cx));
    app.screen.update(cx, |it, cx| {
        it.set(screen, cx);
    });
    app.prefs.update(cx, |it, cx| {
        let Prefs {
            system_text_size,
            system_contrast,
            ..
        } = *it.get();
        let prefs = Prefs {
            system_text_size,
            system_contrast,
            ..prefs
        };
        it.set(prefs, cx);
    });
    if !toast.is_empty() {
        app.toast.update(cx, |it, cx| it.failed(toast, cx));
    }
    app.windows.update(cx, |it, _| it.set_active(active));
    (app, layout)
}

pub(in crate::shell) fn natives(
    name: &str,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> serde_json::Value {
    let here = window.window_handle();
    let nodes = ducktape_host::ax::natives::drawn(cx)
        .into_iter()
        .filter_map(|drawn| {
            let drawn = drawn.borrow();
            if drawn.shown.window != here {
                return None;
            }
            let bounds = drawn.shown.bounds(window);
            let at = |pixels: gpui_kit::Pixels| f32::from(pixels).round() as i32;
            let mut node = serde_json::json!({
                "keys": drawn.holds_keys(window, cx),
                "id": format!("{name}:{}", drawn.id),
                "at": drawn.at,
                "role": drawn.native.role.map(|role| format!("{role:?}")).unwrap_or_default(),
                "name": drawn.native.label.as_ref().map(ToString::to_string).unwrap_or_default(),
                "bounds": [at(bounds.left()), at(bounds.top()), at(bounds.right()), at(bounds.bottom())],
            });
            if let Some(value) = &drawn.native.value {
                node["value"] = value.clone().into();
            }
            Some(node)
        })
        .collect();
    serde_json::Value::Array(nodes)
}

pub(in crate::shell) fn edges(
    native: &mut gpui_kit::VisualTestContext,
    selector: &'static str,
) -> [i32; 4] {
    let bounds = native
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    let at = |pixels: gpui_kit::Pixels| f32::from(pixels).round() as i32;
    [
        at(bounds.left()),
        at(bounds.top()),
        at(bounds.right()),
        at(bounds.bottom()),
    ]
}

pub(in crate::shell) fn holding(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> Option<std::rc::Rc<std::cell::RefCell<ducktape_host::ax::natives::Drawn>>> {
    let here = window.window_handle();
    let holding: Vec<_> = ducktape_host::ax::natives::drawn(cx)
        .into_iter()
        .filter(|drawn| {
            let seen = drawn.borrow();
            seen.shown.window == here && seen.holds_keys(window, cx)
        })
        .collect();
    let inside = |inner: &str, outer: &str| inner.starts_with(&format!("{outer}."));
    let mut outer = holding.iter().filter(|drawn| {
        let at = drawn.borrow().at.clone();
        !holding.iter().any(|other| inside(&at, &other.borrow().at))
    });
    match (outer.next(), outer.next()) {
        (Some(held), None) => Some(held.clone()),
        _ => None,
    }
}

pub(in crate::shell) fn native(
    within: Option<&str>,
    id: &str,
    window: &gpui_kit::Window,
    cx: &gpui_kit::App,
) -> std::rc::Rc<std::cell::RefCell<ducktape_host::ax::natives::Drawn>> {
    let here = window.window_handle();
    ducktape_host::ax::natives::drawn(cx)
        .into_iter()
        .find(|drawn| {
            let drawn = drawn.borrow();
            drawn.shown.window == here
                && drawn.id == id
                && within.is_none_or(|within| drawn.at.split('.').any(|at| at == within))
        })
        .unwrap_or_else(|| panic!("no control {id} in {within:?}"))
}

pub(in crate::shell) fn is_in_sight(id: &str, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let drawn = native(None, id, window, cx);
        let drawn = drawn.borrow();
        let (whole, seen) = (drawn.shown.bounds(window), drawn.shown.visible(window));
        let slack = gpui_kit::px(1.);
        seen.size.width + slack >= whole.size.width && seen.size.height + slack >= whole.size.height
    })
}

pub(in crate::shell) fn polled(
    app: &Entities,
    status: crate::backend::NodeStatus,
    native: &mut VisualTestContext,
) {
    app.session.update(native, |session, cx| {
        session.status_answered(Ok(status), cx)
    });
    native.run_until_parked();
}

pub(in crate::shell) fn reconnecting(app: &Entities, native: &mut VisualTestContext) {
    use ducktape_host::session::{Link, Silence};
    app.session.update(native, |session, cx| {
        let mut state = session.get().clone();
        state.link = Link::Away(Silence::Unexplained);
        session.seed(state, cx);
    });
    native.run_until_parked();
}

pub(in crate::shell) fn entities(
    view: &Entity<WindowRoot>,
    native: &mut VisualTestContext,
) -> entities::Entities {
    native.update(|_, cx| view.read(cx).app.clone())
}

pub(in crate::shell) fn set_screen(
    view: &Entity<WindowRoot>,
    screen: Screen,
    native: &mut VisualTestContext,
) {
    let entities = entities(view, native);
    native.update(|_, cx| {
        entities.screen.update(cx, |it, cx| {
            it.set(screen, cx);
        })
    });
}

pub(in crate::shell) fn show(
    view: &Entity<WindowRoot>,
    overlay: Option<Overlay>,
    native: &mut VisualTestContext,
) {
    native.update(|_, cx| {
        let overlays = view.read(cx).overlays();
        overlays.update(cx, |it, cx| match (overlay, *it.get()) {
            (Some(overlay), _) => it.open(overlay, cx),
            (None, Some(open)) => it.close(open, cx),
            (None, None) => {}
        });
    });
}

pub(in crate::shell) fn open_now(
    view: &Entity<WindowRoot>,
    native: &mut VisualTestContext,
) -> Option<Overlay> {
    native.update(|_, cx| *view.read(cx).overlays().read(cx).get())
}

pub(in crate::shell) fn run_picked(
    view: &Entity<WindowRoot>,
    picked: entities::Picked,
    native: &mut VisualTestContext,
) {
    native.update(|_, cx| {
        let (overlays, app) = (view.read(cx).overlays(), view.read(cx).app.clone());
        entities::actions::picked(&overlays, &app, view.read(cx).key, Some(picked), cx);
    });
}

pub(in crate::shell) fn run_spot(
    view: &Entity<WindowRoot>,
    spot: entities::Spot,
    native: &mut VisualTestContext,
) {
    native.update(|_, cx| {
        let (overlays, app) = (view.read(cx).overlays(), view.read(cx).app.clone());
        let chain = app.session.read(cx).get().chain.clone();
        let picked = entities::Picked {
            chain: Some(chain),
            spot,
        };
        entities::actions::picked(&overlays, &app, view.read(cx).key, Some(picked), cx);
    });
}

pub(in crate::shell) fn pane(
    view: &Entity<WindowRoot>,
    message: PaneMessage,
    native: &mut VisualTestContext,
) {
    native.update(|_, cx| {
        let desk = view.read(cx).desk.clone();
        desk.update(cx, |desk, cx| desk.moved_by(message, cx));
    });
    native.run_until_parked();
}

pub(in crate::shell) fn select_view(
    app: &Entities,
    program: &'static str,
    native: &mut VisualTestContext,
) {
    app.windows.update(native, |windows, cx| {
        windows.select_view(program, &windows.home().clone(), cx)
    });
    native.run_until_parked();
}

pub(in crate::shell) fn open_help(app: &Entities, native: &mut VisualTestContext) {
    app.windows
        .update(native, |windows, cx| windows.help_asked(cx));
    native.run_until_parked();
}

pub(in crate::shell) fn toast(app: &Entities, said: &str, native: &mut VisualTestContext) {
    app.toast.update(native, |toast, cx| {
        toast.failed(ducktape_host::locale::Phrase::as_is(said.to_owned()), cx)
    });
    native.run_until_parked();
}

pub(in crate::shell) fn set_motion(app: &Entities, on: bool, native: &mut VisualTestContext) {
    app.prefs
        .update(native, |prefs, cx| prefs.set_motion(on, cx));
    native.run_until_parked();
}

pub(in crate::shell) fn pop_out(
    app: &Entities,
    console: WindowKey,
    view: &Entity<WindowRoot>,
    native: &mut VisualTestContext,
) -> (WindowKey, AnyWindowHandle, Entity<WindowRoot>) {
    let index = native.update(|_, cx| view.read(cx).layout(cx).focused());
    let key = app
        .windows
        .update(native, |windows, cx| {
            windows.pop_out(console, index, None, None, cx)
        })
        .expect("the pane pops out");
    native.run_until_parked();
    app.windows.read_with(native, |windows, cx| {
        let view = windows.root(key, cx);
        (key, windows.handles()[&key], view)
    })
}

pub(in crate::shell) fn popped(
    app: &Entities,
    console: WindowKey,
    native: &mut VisualTestContext,
) -> (WindowKey, AnyWindowHandle, Entity<WindowRoot>) {
    app.windows.read_with(native, |windows, cx| {
        let (&key, handle) = windows
            .handles()
            .iter()
            .find(|(candidate, _)| {
                **candidate != console
                    && windows
                        .own(**candidate)
                        .is_some_and(|own| matches!(own.kind, WindowKind::View(_)))
            })
            .expect("a window of its own opened");
        let view = windows.root(key, cx);
        (key, *handle, view)
    })
}

pub(in crate::shell) fn frame(native: &mut VisualTestContext) {
    native.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    native.run_until_parked();
}

/// Has the view of `console`'s pane come and draw a line that holds still: one still on its way moves for as
/// long as it is.
pub(in crate::shell) fn its_view_comes(app: &Entities, native: &mut VisualTestContext) {
    crate::runtime::seat_drawing_for_test(&app.net.network, CONSOLES_VIEW, 400, line("a line"));
    ducktape_host::frames::deliver(native, std::time::Duration::from_secs(1));
}

pub(in crate::shell) fn line(text: &str) -> wire::Node {
    wire::Node::RichText {
        id: Some(wire::ElementIdWire::Name("line".into())),
        style: crate::render::test_style(gpui_kit::div().h(px(20.)).style().clone()),
        text: text.into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    }
}

pub(in crate::shell) fn tree_renders(program: &str) -> u64 {
    crate::perf::snapshot(false)["views"][program]["renders"]
        .as_u64()
        .unwrap_or_else(|| panic!("{program} counts its renders"))
}

pub(in crate::shell) fn drawn(native: &mut VisualTestContext) -> Vec<(String, String, [f32; 4])> {
    frame(native);
    native.update(|window, cx| {
        let nodes = natives("shell", window, cx);
        let at =
            |node: &serde_json::Value, n: usize| node["bounds"][n].as_f64().unwrap_or(0.) as f32;
        (nodes.as_array().into_iter().flatten())
            .map(|node| {
                let role = node["role"].as_str().unwrap_or_default().to_owned();
                let name = node["name"].as_str().unwrap_or_default().to_owned();
                (
                    role,
                    name,
                    [at(node, 0), at(node, 1), at(node, 2), at(node, 3)],
                )
            })
            .collect()
    })
}

pub(in crate::shell) fn named(drawn: &[(String, String, [f32; 4])], name: &str) -> bool {
    drawn.iter().any(|(_, shown, _)| shown == name)
}

pub(in crate::shell) fn press(name: &str, native: &mut VisualTestContext) {
    let shown = drawn(native);
    let button = shown
        .iter()
        .find(|(role, shown, _)| ["Button", "CheckBox"].contains(&role.as_str()) && shown == name);
    let Some((_, _, [left, top, right, bottom])) = button else {
        panic!("no {name} button in {shown:?}");
    };
    let middle = point(px((left + right) / 2.), px((top + bottom) / 2.));
    native.simulate_click(middle, gpui_kit::Modifiers::none());
    frame(native);
}
