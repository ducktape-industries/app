//! Settings › Spotlight: the view that lays ⌘K's list out, the app's own or one a network the
//! person is in offers. Picking a network's asks first, since it is then shown what is typed and
//! what every network found; going back to the app's own asks nothing.
use super::super::super::super::ink::{self, BODY, Ink, SECONDARY, note, sans};
use super::{OverlayLayer, heading, kept, labelled, parted};
use crate::a11y::Control as _;
use crate::shell::entities::{DialogShown, Hindered, SpotlightChoice};
use crate::shell::keys;
use crate::shell::shortcuts::{self, Does};
use ducktape_host::backend::SpotlightFrom;
use ducktape_host::locale::{InEach, Phrase, Tongue, Words};
use ducktape_host::runtime::consent::{self, Card, Fact};
use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::*;
use view_wire::methods::Capability;

fn what_the_app_knows_of(choice: &SpotlightChoice, alone: bool, t: Tongue) -> Words {
    let Some(from) = &choice.from else {
        return match alone {
            true => say!(t, built_into_app_when_network),
            false => say!(t, built_into_app_and_updated),
        };
    };
    let network = &from.network;
    let goes_on = match choice.runs {
        true => say!(t, one_before_it_goes_on),
        false => say!(t, default_is_used_for_now),
    };
    match (choice.hindered, choice.runs) {
        (None, _) => say!(t, new_versions_come_straight_from, network),
        (Some(Hindered::Elsewhere), false) => say!(t, this_computer_is_not_in, network),
        (Some(Hindered::ListedNoMore), false) => say!(t, network_no_longer_offers_it, network),
        (Some(Hindered::Elsewhere | Hindered::ListedNoMore), true) => {
            say!(t, it_can_no_longer_be, network)
        }
        (Some(Hindered::Coming), _) => say!(t, it_has_not_come_from, network),
        (Some(Hindered::AsksFor(Capability::Op)), _) => say!(t, new_version_was_not_taken, goes_on),
        (Some(Hindered::AsksFor(more)), _) => {
            let allows = Phrase::of(more.allows());
            say!(t, new_version_asks_for_more, allows = &allows, goes_on)
        }
        (Some(Hindered::DidNotOpen), _) => say!(t, new_version_did_not_open, goes_on),
    }
}

fn name_of(choice: &SpotlightChoice, t: Tongue) -> Words {
    match &choice.from {
        None => say!(t, default_spotlight),
        Some(from) => {
            let network = Phrase::as_is(format!("({})", from.network));
            Phrase::joined([choice.name.clone(), network], " ").said(t)
        }
    }
}

fn tag(choice: &SpotlightChoice, t: Tongue) -> Option<Words> {
    match (choice.picked, choice.runs) {
        (true, true) => Some(say!(t, in_use)),
        (false, true) => Some(say!(t, in_use_on_this_computer)),
        (true, false) => Some(say!(t, picked)),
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
        let alone = choices.len() == 1;
        let chord = shortcuts::label(Does::Search, cx);
        let chord = chord.map_or(crate::sentences::search, Phrase::as_is);
        let finds = phrase!(press_chord_to_find_things, chord);
        let picks = (!alone).then_some(crate::sentences::spotlight_you_pick_here_opens);
        let what = Phrase::joined([finds].into_iter().chain(picks), " ").said(t);
        let head = [
            heading(say!(t, spotlight), ink),
            note("settings/spotlight/about", what, ink.muted)
                .pb(px(12.))
                .border_b_1()
                .border_color(ink.line),
        ];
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
            let named = say!(t, use_name, name);
            let label = say!(t, use_);
            ink::button_named(id("/use"), label, named, ink::Kind::Small, picks, ink)
        });
        let says_of_itself = (!choice.says_of_itself.is_empty()).then(|| {
            note(
                id("/says-of-itself"),
                choice.says_of_itself.said(t),
                ink.ink,
            )
        });
        let title = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(px(12.))
            .child(sans(500, BODY).child(ink::words(id(""), name)))
            .children(tag.map(|tag| {
                sans(400, SECONDARY)
                    .text_color(ink.muted)
                    .child(ink::words(id("/tag"), tag))
            }));
        parted()
            .py(px(16.))
            .border_b_1()
            .border_color(ink.line)
            .child(labelled(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(title)
                    .children(says_of_itself)
                    .child(note(
                        id("/about"),
                        what_the_app_knows_of(choice, alone, t),
                        ink.muted,
                    )),
            ))
            .children(uses.map(kept))
    }

    fn use_spotlight(&mut self, from: Option<SpotlightFrom>, cx: &mut Context<Self>) {
        match from {
            Some(from) => {
                (self.overlays).update(cx, |overlays, cx| overlays.ask_to_use(from, cx));
                self.entering = Some(self.card.clone());
                cx.notify();
            }
            None => (self.prefs).update(cx, |prefs, cx| prefs.set_spotlight(None, cx)),
        }
    }

    fn answer_to_use(&mut self, yes: bool, cx: &mut Context<Self>) {
        let asked = (self.overlays).update(cx, |overlays, cx| overlays.answer_to_use(cx));
        self.entering = Some(self.modal.clone());
        cx.notify();
        if yes && asked.is_some() {
            (self.prefs).update(cx, |prefs, cx| prefs.set_spotlight(asked, cx));
        }
    }

    /// The card over Settings that says what a network's Spotlight sees and may not do, before it
    /// is picked.
    pub(super) fn asks_to_use(&self, ink: &Ink, cx: &mut Context<Self>) -> Option<AnyElement> {
        let from = self.overlays.read(cx).asks_to_use()?.clone();
        let t = Tongue::of(cx);
        let network = &from.network;
        let chord = shortcuts::label(Does::Search, cx);
        let chord = chord.map_or(crate::sentences::search, Phrase::as_is);
        let fact = |label, value| Fact {
            label,
            value,
            mono: false,
        };
        let words = InEach::made(|t| Card {
            head: say!(t, chord_opens_network_s_spotlight, chord, network),
            body: say!(t, this_spotlight_sees_what_you),
            source: None,
            facts: vec![
                fact(say!(t, used_on), say!(t, every_computer_of_yours)),
                fact(say!(t, new_versions), say!(t, come_by_themselves)),
            ],
            exact: Vec::new(),
            refuse: None,
            verb: say!(t, switch),
            danger: false,
            ways: Vec::new(),
        });
        let head = words.said(t).head.clone();
        let layer = cx.entity().downgrade();
        let answer = move |answer: consent::Answer, cx: &mut App| {
            let yes = answer == consent::Answer::Yes;
            let _ = layer.update(cx, |layer, cx| layer.answer_to_use(yes, cx));
        };
        let (approved, left, shut) = (answer.clone(), answer.clone(), answer.clone());
        let palette = ducktape_host::theme::chosen(cx).palette(self.dark(cx));
        let approved = self.once_in_sight(move |cx: &mut App| approved(consent::Answer::Yes, cx));
        let question = self.question("settings/spotlight/card", cx);
        let hand = consent::Hand::Pointer;
        let card = consent::card(question, &words, hand, palette, t, approved, answer);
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
            .on_action(move |_: &keys::CloseOverlay, _, cx| left(consent::Answer::No, cx))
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
            .on_click(move |_, _, cx| shut(consent::Answer::No, cx))
            .child(card);
        Some(over.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Capability, Hindered, Phrase, SpotlightChoice, SpotlightFrom, Tongue, what_the_app_knows_of,
    };
    use crate::shell::entities::{Entities, Overlay, SessionState, SettingsPage};
    use crate::shell::layers::WindowRoot;
    use crate::shell::layers::tests::{native, show};
    use crate::shell::panes_tests::{console, draw, settle};
    use gpui_kit::{Entity, Modifiers, Point, TestAppContext, VisualTestContext};

    const PROGRAM: &str = "settings-spotlight";
    const PAGE: Option<Overlay> = Some(Overlay::Settings(SettingsPage::Spotlight));

    fn says(choice: &SpotlightChoice) -> [String; 2] {
        [Tongue::ENGLISH, Tongue::brought("ko")]
            .map(|t| what_the_app_knows_of(choice, false, t).to_string())
    }

    fn of_acme(runs: bool, hindered: Option<Hindered>) -> SpotlightChoice {
        SpotlightChoice {
            from: Some(SpotlightFrom {
                chain: "acme-chain".into(),
                network: "acme".into(),
                program: PROGRAM.into(),
            }),
            name: Phrase::as_is("Compact"),
            says_of_itself: Phrase::default(),
            picked: true,
            runs,
            hindered,
        }
    }

    #[test]
    fn a_line_says_how_new_versions_come_or_why_it_does_not_run_and_what_does_meanwhile() {
        assert_eq!(
            says(&of_acme(true, None)),
            [
                "New versions come straight from acme, with no app update.",
                "새 버전은 acme에서 직접 받습니다. 앱을 따로 업데이트할 필요가 없습니다."
            ]
        );
        assert_eq!(
            says(&of_acme(false, Some(Hindered::Elsewhere))),
            [
                "This computer is not in acme, so it uses the default for now. Once it is, it changes to this one.",
                "이 컴퓨터가 acme에 참여하지 않아 기본 Spotlight를 사용합니다. 참여하면 선택한 Spotlight로 전환됩니다."
            ]
        );
        assert_eq!(
            says(&of_acme(true, Some(Hindered::AsksFor(Capability::Op)))),
            [
                "The new version was not taken: it wants to write to the workspace. The one before it goes on.",
                "새 버전이 워크스페이스에 쓰기 권한을 요청해 적용하지 않았습니다. 이전 버전을 계속 사용합니다."
            ]
        );
        let [_, korean] = says(&of_acme(false, Some(Hindered::AsksFor(Capability::Op))));
        assert!(korean.ends_with("현재는 기본값을 사용합니다."), "{korean}");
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

    #[gpui_kit::test]
    fn each_line_says_in_its_views_own_words_what_a_person_gets(cx: &mut TestAppContext) {
        let (_, _, mut native) = offered_one(cx);
        let nodes = native.update(draw).to_string();
        let own = crate::runtime::carried_spotlight_says_of_itself().english();
        assert!(!own.as_str().is_empty(), "the app's own says what it does");
        for said in [own.as_str(), "What Compact does."] {
            assert!(nodes.contains(said), "{said}: {nodes}");
        }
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
        native.simulate_mouse_move(Point::default(), None, Modifiers::none());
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
