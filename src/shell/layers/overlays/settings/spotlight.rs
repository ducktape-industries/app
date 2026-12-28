//! Settings › Spotlight: the view that lays ⌘K's list out, the app's own or one a network the
//! person is in offers. Picking a network's asks first, since it is then shown what is typed and
//! what every network found; going back to the app's own asks nothing.
use super::super::super::super::ink::{self, Ink, note, sans};
use super::{OverlayLayer, heading, kept, labelled, parted};
use crate::a11y::Control as _;
use crate::shell::entities::{DialogShown, Hindered, SpotlightChoice};
use crate::shell::keys;
use crate::shell::shortcuts::{self, Does};
use ducktape_host::backend::SpotlightFrom;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::consent::{self, Card, Fact};
use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::*;
use view_wire::methods::Capability;

/// What the line says under a view's name: where it is from, or why it is not what runs here.
fn about(choice: &SpotlightChoice, alone: bool, t: Tongue) -> Words {
    let Some(from) = &choice.from else {
        return match alone {
            true => t.says(
                "It comes with the app. When a network you are in offers one, it is listed here too.",
                "앱에 들어 있습니다. 들어가 있는 네트워크가 Spotlight를 제공하면 여기에 함께 나옵니다.",
            ),
            false => t.says(
                "It comes with the app and changes when the app is updated.",
                "앱에 들어 있습니다. 앱을 업데이트할 때 함께 바뀝니다.",
            ),
        };
    };
    let network = &from.network;
    let goes_on = match choice.runs {
        true => t.says("The one before it goes on.", "이전 버전을 그대로 씁니다."),
        false => t.says("The default is used for now.", "지금은 기본을 씁니다."),
    };
    match (choice.hindered, choice.runs) {
        (None, _) => t.says(
            format!("{network} offers it. When {network} changes it, yours changes too."),
            format!("{network} 네트워크가 제공합니다. {network}에서 고치면 자동으로 바뀝니다."),
        ),
        (Some(Hindered::Elsewhere), false) => t.says(
            format!("This computer is not in {network}, so it uses the default for now. Once it is, it changes to this one."),
            format!("이 컴퓨터가 {network}에 들어가 있지 않아 지금은 기본을 씁니다. 들어가면 이것으로 바뀝니다."),
        ),
        (Some(Hindered::ListedNoMore), false) => t.says(
            format!("{network} no longer offers it, so the default is used for now."),
            format!("{network} 네트워크가 더는 제공하지 않아 지금은 기본을 씁니다."),
        ),
        (Some(Hindered::Elsewhere | Hindered::ListedNoMore), true) => t.says(
            format!("It can no longer be had from {network}, so no new version comes. This one goes on working."),
            format!("{network}에서 더는 받을 수 없어 새 버전이 오지 않습니다. 지금 버전은 계속 쓸 수 있습니다."),
        ),
        (Some(Hindered::Coming), _) => t.says(
            format!("It has not come from {network} yet, so the default is used for now. Once it has, it changes to this one."),
            format!("{network}에서 아직 받지 못해 지금은 기본을 씁니다. 받으면 이것으로 바뀝니다."),
        ),
        (Some(Hindered::AsksFor(Capability::Op)), _) => t.says(
            format!("The new version was not taken: it wants to write to the network. {goes_on}"),
            format!("새 버전은 네트워크에 글을 쓰려고 해서 받지 않았습니다. {goes_on}"),
        ),
        (Some(Hindered::AsksFor(more)), _) => {
            let allows = more.allows();
            t.says(
                format!("The new version was not taken: it asks for more than Spotlight needs ({}). {goes_on}", allows.english),
                format!("새 버전은 Spotlight에 필요 없는 권한도 달라고 해서 받지 않았습니다({}). {goes_on}", allows.korean),
            )
        }
        (Some(Hindered::DidNotOpen), _) => t.says(
            format!("The new version did not open. {goes_on}"),
            format!("새 버전이 열리지 않았습니다. {goes_on}"),
        ),
    }
}

fn name_of(choice: &SpotlightChoice, t: Tongue) -> Words {
    match &choice.from {
        None => t.says("Default Spotlight", "기본 Spotlight"),
        Some(from) => Words::as_is(format!("{} ({})", choice.name, from.network)),
    }
}

fn tag(choice: &SpotlightChoice, t: Tongue) -> Option<Words> {
    match (choice.picked, choice.runs) {
        (true, true) => Some(t.says("In use", "사용 중")),
        (false, true) => Some(t.says("In use on this computer", "이 컴퓨터에서 사용 중")),
        (true, false) => Some(t.says("Picked", "선택함")),
        (false, false) => None,
    }
}

impl OverlayLayer {
    pub(super) fn spotlight_page(&self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let shown = self.states(cx).map(|states| states.shown);
        let Some(DialogShown::SpotlightViews(choices)) = shown else {
            return Vec::new();
        };
        let t = Tongue::of(cx);
        let opens = match shortcuts::label(Does::Search, cx) {
            Some(chord) => t.says(
                format!("The window {chord} opens."),
                format!("{chord}로 여는 창입니다."),
            ),
            None => t.says("The window Search opens.", "검색을 누르면 열리는 창입니다."),
        };
        let what = t.says(
            format!("{opens} What you pick here is used on every computer of yours."),
            format!("{opens} 여기서 고른 것은 내가 쓰는 모든 컴퓨터에 적용됩니다."),
        );
        let head = [
            heading(t.says("Spotlight", "Spotlight"), ink),
            note("settings/spotlight/about", what, ink.muted)
                .pb(px(12.))
                .border_b_1()
                .border_color(ink.line),
        ];
        let alone = choices.len() == 1;
        let lines = (choices.iter().enumerate())
            .map(|(nth, choice)| self.spotlight_line(nth, choice, alone, ink, t, cx));
        head.into_iter().chain(lines).collect()
    }

    fn spotlight_line(
        &self,
        nth: usize,
        choice: &SpotlightChoice,
        alone: bool,
        ink: &Ink,
        t: Tongue,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = |part: &str| SharedString::from(format!("settings/spotlight/{nth}{part}"));
        let name = name_of(choice, t);
        let tag = tag(choice, t);
        let uses = (!choice.picked).then(|| {
            let (layer, from) = (cx.entity().downgrade(), choice.from.clone());
            let picks = move |cx: &mut App| {
                let _ = layer.update(cx, |layer, cx| layer.use_spotlight(from.clone(), cx));
            };
            let named = t.says(format!("Use {name}"), format!("{name} 사용"));
            let label = t.says("Use", "사용");
            ink::button_named(id("/use"), label, named, ink::Kind::Small, picks, ink)
        });
        let title = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(12.))
            .child(sans(500, 14.).child(ink::words(id(""), name)))
            .children(tag.map(|tag| {
                sans(400, 12.)
                    .text_color(ink.muted)
                    .child(ink::words(id("/tag"), tag))
            }));
        parted()
            .py(px(16.))
            .border_b_1()
            .border_color(ink.line)
            .child(labelled(
                div().flex().flex_col().gap(px(4.)).child(title).child(note(
                    id("/about"),
                    about(choice, alone, t),
                    ink.muted,
                )),
            ))
            .children(uses.map(kept))
    }

    fn use_spotlight(&mut self, from: Option<SpotlightFrom>, cx: &mut Context<Self>) {
        match from {
            Some(from) => {
                self.asks_to_use = Some(from);
                self.entering = Some(self.card.clone());
                cx.notify();
            }
            None => (self.prefs).update(cx, |prefs, cx| prefs.set_spotlight(None, cx)),
        }
    }

    fn answer_to_use(&mut self, yes: bool, cx: &mut Context<Self>) {
        let asked = self.asks_to_use.take();
        self.entering = Some(self.modal.clone());
        cx.notify();
        if yes && asked.is_some() {
            (self.prefs).update(cx, |prefs, cx| prefs.set_spotlight(asked, cx));
        }
    }

    /// The card over Settings that says what a network's Spotlight sees and may not do, before it
    /// is picked.
    pub(super) fn asks_to_use(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let from = self.asks_to_use.as_ref()?;
        let t = Tongue::of(cx);
        let network = &from.network;
        let chord = shortcuts::label(Does::Search, cx);
        let chord = chord.map_or_else(|| t.says("Search", "검색"), Words::as_is);
        let head = t.says(
            format!("{chord} opens {network}\u{2019}s Spotlight"),
            format!("{chord} 창을 {network}의 Spotlight로 바꿉니다"),
        );
        let fact = |label, value| Fact {
            label,
            value,
            mono: false,
        };
        let words = Card {
            head: head.clone(),
            body: t.says(
                "This Spotlight sees what you search for, what was found, and the agents you can ask, on every network you are in. It never sees what you ask them, and cannot keep any of the rest or send it anywhere.",
                "이 Spotlight는 내가 찾으려고 입력한 글자와, 들어가 있는 모든 네트워크에서 찾은 결과와 물어볼 수 있는 에이전트를 봅니다. 에이전트에게 묻는 말은 보지 못하고, 본 것을 저장하거나 밖으로 보낼 수도 없습니다.",
            ),
            source: None,
            facts: vec![
                fact(t.says("From", "제공"), Words::as_is(network.clone())),
                fact(
                    t.says("Used on", "적용"),
                    t.says("Every computer of yours", "내가 쓰는 모든 컴퓨터"),
                ),
                fact(
                    t.says("New versions", "새 버전"),
                    t.says("Come by themselves", "자동으로 바뀜"),
                ),
            ],
            refuse: None,
            verb: t.says("Switch", "바꾸기"),
            danger: false,
        };
        let layer = cx.entity().downgrade();
        let answer = move |yes: bool, cx: &mut App| {
            let _ = layer.update(cx, |layer, cx| layer.answer_to_use(yes, cx));
        };
        let (approved, left, shut) = (answer.clone(), answer.clone(), answer.clone());
        let palette = ducktape_host::theme::chosen(cx).palette(self.dark(cx));
        let approved = move |cx: &mut App| approved(true, cx);
        let card = consent::card(words, consent::Hand::Pointer, palette, t, approved, answer);
        let card = div()
            .id("settings/spotlight/asks")
            .control(Role::Dialog, head)
            .occlude()
            .flex()
            .flex_col()
            .w(px(super::super::consent::SIZE.0))
            .max_w_full()
            .max_h_full()
            .bg(ink.bg)
            .border_1()
            .border_color(ink.line)
            .shadow_lg()
            .on_action(move |_: &keys::CloseOverlay, _, cx| left(false, cx))
            .child(card);
        let card = crate::a11y::modal(card).focus_trap("settings/spotlight/asks", &self.card);
        let over = div()
            .id("settings/spotlight/asks-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .p(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .bg(ink.bg.opacity(0.6))
            .on_click(move |_, _, cx| shut(false, cx))
            .child(card);
        Some(over.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{Capability, Hindered, SpotlightChoice, SpotlightFrom, Tongue, about};
    use crate::shell::entities::{Entities, Overlay, SessionState, SettingsPage};
    use crate::shell::layers::WindowRoot;
    use crate::shell::layers::tests::{native, show};
    use crate::shell::panes_tests::{console, draw, settle};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};

    const PROGRAM: &str = "settings-spotlight";
    const PAGE: Option<Overlay> = Some(Overlay::Settings(SettingsPage::Spotlight));

    fn says(choice: &SpotlightChoice) -> [String; 2] {
        [Tongue::English, Tongue::Korean].map(|t| about(choice, false, t).to_string())
    }

    fn of_acme(runs: bool, hindered: Option<Hindered>) -> SpotlightChoice {
        SpotlightChoice {
            from: Some(SpotlightFrom {
                chain: "acme-chain".into(),
                network: "acme".into(),
                program: PROGRAM.into(),
            }),
            name: "Compact".into(),
            picked: true,
            runs,
            hindered,
        }
    }

    #[test]
    fn a_line_says_where_it_is_from_or_why_it_does_not_run_and_what_does_meanwhile() {
        assert_eq!(
            says(&of_acme(true, None)),
            [
                "acme offers it. When acme changes it, yours changes too.",
                "acme 네트워크가 제공합니다. acme에서 고치면 자동으로 바뀝니다."
            ]
        );
        assert_eq!(
            says(&of_acme(false, Some(Hindered::Elsewhere))),
            [
                "This computer is not in acme, so it uses the default for now. Once it is, it changes to this one.",
                "이 컴퓨터가 acme에 들어가 있지 않아 지금은 기본을 씁니다. 들어가면 이것으로 바뀝니다."
            ]
        );
        assert_eq!(
            says(&of_acme(true, Some(Hindered::AsksFor(Capability::Op)))),
            [
                "The new version was not taken: it wants to write to the network. The one before it goes on.",
                "새 버전은 네트워크에 글을 쓰려고 해서 받지 않았습니다. 이전 버전을 그대로 씁니다."
            ]
        );
        let [_, korean] = says(&of_acme(false, Some(Hindered::AsksFor(Capability::Op))));
        assert!(korean.ends_with("지금은 기본을 씁니다."), "{korean}");
    }

    /// Settings open on its Spotlight page, on a network that offers one.
    fn offered_one(cx: &mut TestAppContext) -> (Entities, Entity<WindowRoot>, VisualTestContext) {
        cx.executor().allow_parking();
        let (app, _, root, mut native) = console(cx);
        let state = SessionState {
            connected: true,
            chain: "acme-chain".into(),
            network: "acme".into(),
            ..SessionState::default()
        };
        (app.session).update(&mut native, |session, cx| session.seed(state, cx));
        crate::runtime::seat_spotlight_for_test(&app.net.network, PROGRAM, "Compact", &[]);
        let roster = crate::runtime::Roster::listing(&[PROGRAM]);
        (app.rail).update(&mut native, |rail, cx| rail.read_off(roster, cx));
        show(&root, PAGE, &mut native);
        settle(&mut native);
        (app, root, native)
    }

    fn picked(app: &Entities, native: &VisualTestContext) -> Option<SpotlightFrom> {
        app.prefs
            .read_with(native, |prefs, _| prefs.get().spotlight.clone())
    }

    fn uses(nth: usize, at: &mut VisualTestContext) {
        at.update(|window, cx| {
            let on = native(None, &format!("settings/spotlight/{nth}/use"), window, cx);
            ducktape_host::ax::natives::press(&on, "click", window, cx)
                .unwrap_or_else(|(_, why)| panic!("{why}"));
        });
        settle(at);
    }

    #[gpui_kit::test]
    fn a_networks_spotlight_is_used_only_once_a_person_read_what_it_sees_and_agreed(
        cx: &mut TestAppContext,
    ) {
        let (app, _, mut native) = offered_one(cx);
        let asks = |native: &mut VisualTestContext| {
            let nodes = native.update(draw).to_string();
            nodes.contains("This Spotlight sees what you search for")
        };
        uses(1, &mut native);
        assert!(asks(&mut native));
        assert_eq!(picked(&app, &native), None, "it only asked so far");
        native.simulate_keystrokes("escape");
        settle(&mut native);
        assert!(!asks(&mut native));
        assert_eq!(picked(&app, &native), None);
        uses(1, &mut native);
        crate::shell::layers::tests::press("Switch", &mut native);
        settle(&mut native);
        assert!(!asks(&mut native));
        let from = picked(&app, &native).expect("acme's");
        assert_eq!((&*from.network, &*from.program), ("acme", PROGRAM));
        uses(0, &mut native);
        assert!(!asks(&mut native), "the app's own is asked nothing about");
        assert_eq!(picked(&app, &native), None);
    }
}
