//! The recovery words on a touch screen, over the host's own account steps: an account's words typed to
//! add this device, or once more on the account (`Step::Recover`), and the account backed up (`Step::Phrase`):
//! why, then a new key's words, once.

use super::*;
use ducktape_host::backend::recovery::typed::Sheet;
use ducktape_host::backend::{Retype, Typed};
use ducktape_host::word_places::{self, PLACE_IDS, PlacesEvent, WordPlaces};
use gpui_kit::base::input::Backspace;

const RECOVERY_WORDS: Phrase = crate::sentences::recovery_words;

pub(super) struct Fields {
    places: Entity<WordPlaces>,
    place_keys: Vec<Entity<TextInput<InputMode>>>,
    page: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl Fields {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Join>) -> Self {
        let places = cx.new(|cx| WordPlaces::new(window, cx));
        let inputs: Vec<_> = places.read(cx).all_inputs().cloned().collect();
        let place_keys = inputs
            .iter()
            .map(|input| TextInput::new(input, TextInputConfiguration::default(), cx))
            .collect();
        let subscriptions = [
            cx.subscribe_in(&places, window, |this, _, event, window, cx| {
                this.places_moved(*event, window, cx)
            }),
            cx.observe(&places, |_, _, cx| cx.notify()),
        ];
        Self {
            places,
            place_keys,
            page: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }
}

impl Join {
    fn places_moved(&mut self, event: PlacesEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PlacesEvent::Typed => self
                .shared
                .account
                .update(cx, |account, cx| account.clear_error(cx)),
            PlacesEvent::Filled => window.blur(cx),
            PlacesEvent::Entered => self.recover(window, cx),
        }
    }

    fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let places = self.recovery.places.clone();
        if let Some(phrase) = places.update(cx, |places, cx| places.submit(window, cx)) {
            self.shared
                .account
                .update(cx, |account, cx| account.recover_with(phrase, cx));
        }
    }

    pub(super) fn recovery_back(&mut self, cx: &mut Context<Self>) -> bool {
        match self.shown(cx) {
            Some(Step::Recover) => self
                .shared
                .account
                .update(cx, |account, cx| account.recover_cancel(cx)),
            Some(Step::Phrase) => self
                .shared
                .account
                .update(cx, |account, cx| account.phrase_close(cx)),
            _ => return false,
        }
        true
    }

    pub(super) fn recovery_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown(cx);
        if shown != Some(Step::Recover) {
            let places = self.recovery.places.clone();
            places.update(cx, |places, cx| places.wipe(window, cx));
        }
        if !matches!(shown, Some(Step::Recover | Step::Phrase)) {
            self.recovery.page.set_offset(Default::default());
        }
    }

    pub(super) fn use_a_recovery_key(
        &self,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = say!(Tongue::of(cx), use_recovery_words);
        Row::new("join/recover", "icons/key-round.svg", title, palette)
            .opens()
            .on_press(cx.listener(|this, _, _, cx| {
                this.shared
                    .account
                    .update(cx, |account, cx| account.recover_show(cx))
            }))
    }

    pub(super) fn recover_step(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let session = self.shared.session.read(cx).get();
        let account = self.shared.account.read(cx).get();
        let busy = account.busy;
        let typed = match *self.shared.screen.read(cx).get() {
            Screen::Recover { typed } => typed,
            _ => Typed::ToJoin,
        };
        let places = self.recovery.places.read(cx);
        let sheet = places.sheet(window, cx);
        let unsent = (!account.error.is_empty()).then(|| account.error.clone());
        let problem = sheet
            .problem()
            .or(unsent)
            .map(|said| says_what_is_wrong(said.said(t), palette));
        let offered = sheet.offered();
        let header = header(session, palette, cx);
        let mut add = button(
            "join/recover-submit",
            match (typed, busy) {
                (Typed::Again(Retype::OpenMessages) | Typed::ToApprove, true) => {
                    say!(t, setting_up)
                }
                (Typed::Again(Retype::OpenMessages), false) => {
                    say!(t, open_messages_too)
                }
                (Typed::Again(Retype::Move), true) => say!(t, registering),
                (Typed::Again(Retype::Move), false) => say!(t, register_again),
                (Typed::ToApprove, false) => say!(t, approve_on_this_device),
                (Typed::ToJoin, true) => say!(t, adding),
                (Typed::ToJoin, false) => say!(t, add_this_device),
            },
            Kind::Primary,
            None,
            busy,
            palette,
        );
        if !busy {
            add = add.on_press(cx.listener(|this, _, window, cx| this.recover(window, cx)));
        }
        let other_paper = button(
            "join/recover-other-paper",
            places.other_paper().said(t),
            Kind::Quiet,
            None,
            false,
            palette,
        )
        .on_press(cx.listener(|this, _, window, cx| {
            let places = this.recovery.places.clone();
            places.update(cx, |places, cx| places.switch(window, cx))
        }));
        let named = word_places::TITLE.said(t);
        let asked = div()
            .flex()
            .flex_col()
            .gap(px(look::gap::SM))
            .child(
                palette
                    .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, named.clone()),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("join/how", places.asks(typed).said(t)),
            );
        let form = div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(asked)
            .child(self.places_sheet(&sheet, palette, cx))
            .child(other_paper.w_full());
        let submit = div()
            .flex_none()
            .px(px(look::GUTTER))
            .py(px(look::gap::XS))
            .child(add.w_full());
        self.page("join/recovering", named, header, form, palette)
            .children(problem)
            .children((!offered.is_empty()).then(|| self.offers(offered, palette, cx)))
            .child(submit)
    }

    fn page(
        &self,
        id: &'static str,
        named: Words,
        header: Div,
        body: Div,
        palette: Palette,
    ) -> Div {
        let page = look::scrolls(id, named, palette).track_scroll(&self.recovery.page);
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(page.flex_1().min_h(px(look::HIT)).child(body))
            .child(look::brings_the_typed_field_into_sight(&self.recovery.page))
    }

    fn places_sheet(&self, sheet: &Sheet, palette: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let places = self.recovery.places.read(cx);
        let cells = places.inputs().zip(&self.recovery.place_keys).enumerate();
        let cells = cells.map(|(nth, (input, keys))| {
            let problem = sheet.problem_of(nth);
            let is_typed_in = sheet.keys == Some(nth);
            let field = Field {
                input,
                keys: word_places::keyboard(),
                id: PLACE_IDS[nth],
                label: WordPlaces::name_of(nth, t),
                placeholder: None,
                mono: false,
                focused: is_typed_in,
                required: true,
                private: true,
                under: problem.map_or(Under::Nothing, |said| Under::RefusedOnThePage(said.said(t))),
            };
            let ink = match field.under {
                Under::RefusedOnThePage(_) => palette.danger(),
                _ => palette.muted(),
            };
            let number = palette
                .text(look::SECONDARY, FontWeight::NORMAL, ink)
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .min_w(px(24.))
                .flex_none()
                .child((nth + 1).to_string());
            let cell = div()
                .relative()
                .child(field.ruled(number, palette))
                .child(TextInput::element(keys))
                .children(
                    is_typed_in.then(|| look::asks_for_the_whole_of_its_box(&self.recovery.page)),
                );
            field.spoken(cell, cx).into_any_element()
        });
        let across = match palette.stacked() {
            true => 1,
            false => 2,
        };
        let down = sheet.letters.len().div_ceil(across);
        let mut cells = cells.collect::<Vec<_>>().into_iter();
        let columns = (0..across).map(|_| {
            let column = div().flex_1().min_w_0().flex().flex_col().gap(px(1.));
            column.children(cells.by_ref().take(down))
        });
        let columns: Vec<_> = columns.collect();
        div()
            .id("join/recover-words")
            .control(Role::Group, RECOVERY_WORDS.said(t))
            .on_action(cx.listener(|this, _: &Backspace, window, cx| {
                let places = this.recovery.places.clone();
                places.update(cx, |places, cx| places.back(window, cx))
            }))
            .flex()
            .map(|sheet| match palette.stacked() {
                true => sheet.flex_col(),
                false => sheet,
            })
            .gap(px(1.))
            .border_1()
            .border_color(palette.faint())
            .bg(palette.border_strong())
            .children(columns)
    }

    fn offers(&self, offered: &[&'static str], palette: Palette, cx: &Context<Self>) -> Div {
        let strip = div()
            .min_h(px(look::HIT))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(palette.border());
        strip.children(offered.iter().enumerate().map(|(nth, word)| {
            let ids = [
                "join/recover-offered-1",
                "join/recover-offered-2",
                "join/recover-offered-3",
            ];
            let word = *word;
            let offer = div()
                .id(ids[nth])
                .debug_selector(move || ids[nth].to_owned())
                .control(Role::Button, Words::as_is(word))
                .flex_1()
                .min_w_0()
                .min_h(px(look::HIT))
                .flex()
                .items_center()
                .justify_center()
                .when(nth > 0, |offer| {
                    offer.border_l_1().border_color(palette.border())
                })
                .active(|style| style.opacity(look::PRESSED))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .on_press(cx.listener(move |this, _, window, cx| {
                    let places = this.recovery.places.clone();
                    places.update(cx, |places, cx| places.take(word, window, cx))
                }))
                .child(
                    palette
                        .line(look::BODY, FontWeight::MEDIUM, palette.foreground())
                        .child(word),
                );
            a11y::private(offer)
        }))
    }

    pub(super) fn phrase_step(&self, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let account = self.shared.account.read(cx);
        let [title, says] = account.back_up_says(t);
        let words = account
            .phrase()
            .map(|phrase| words_grid(phrase, palette, t));
        let error = &account.get().error;
        let refused = (!error.is_empty()).then(|| notice("join/problem", error.said(t), palette));
        let asked = div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                palette
                    .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, title.clone()),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("join/how", says),
            );
        let body = match words {
            Some(words) => {
                let done = say!(t, done);
                let done = button(
                    "join/phrase-done",
                    done,
                    Kind::Primary,
                    None,
                    false,
                    palette,
                )
                .on_press(cx.listener(|this, _, _, cx| {
                    this.recovery_back(cx);
                }));
                asked.child(words).child(done.w_full())
            }
            None => {
                let show = say!(t, show_recovery_words);
                let show = button(
                    "join/phrase-show",
                    show,
                    Kind::Primary,
                    None,
                    false,
                    palette,
                )
                .on_press(cx.listener(|this, _, _, cx| {
                    this.shared
                        .account
                        .update(cx, |account, cx| account.recovery_words_show(cx))
                }));
                let later = say!(t, not_now);
                let later = button(
                    "join/phrase-cancel",
                    later,
                    Kind::Quiet,
                    None,
                    false,
                    palette,
                )
                .on_press(cx.listener(|this, _, _, cx| {
                    this.recovery_back(cx);
                }));
                asked
                    .children(refused)
                    .child(show.w_full())
                    .child(later.w_full())
            }
        };
        let session = self.shared.session.read(cx).get();
        let header = header(session, palette, cx);
        self.page("join/phrase", title, header, body, palette)
    }
}

fn words_grid(phrase: &str, palette: Palette, t: Tongue) -> Stateful<Div> {
    let words: Vec<&str> = phrase.split_whitespace().collect();
    let half = words.len().div_ceil(2).max(1);
    let columns = words.chunks(half).enumerate().map(|(column, chunk)| {
        let cells = chunk.iter().enumerate();
        let cells = cells.map(|(row, word)| word_cell(column * half + row, word, palette));
        div().flex_1().min_w_0().flex().flex_col().children(cells)
    });
    let columns: Vec<_> = columns.collect();
    div()
        .id("join/phrase-words")
        .control(Role::Group, RECOVERY_WORDS.said(t))
        .flex()
        .map(|grid| match palette.stacked() {
            true => grid.flex_col(),
            false => grid.gap(px(look::gap::LG)),
        })
        .children(columns)
}

fn word_cell(nth: usize, word: &str, palette: Palette) -> Stateful<Div> {
    let number = Words::as_is((nth + 1).to_string());
    let word = Words::as_is(word.to_owned());
    let said = Words::joined([number.clone(), word.clone()], ". ");
    let number = palette
        .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
        .font_family(ducktape_host::fonts::FAMILY_MONO)
        .min_w(px(24.))
        .flex_none()
        .child(number);
    let cell = div()
        .min_h(px(look::HIT))
        .flex()
        .items_center()
        .gap(px(look::gap::SM))
        .child(number)
        .id(("join/phrase-said", nth))
        .label(said)
        .child(
            palette
                .text(look::BODY, FontWeight::NORMAL, palette.foreground())
                .child(word),
        );
    a11y::private(cell)
}

fn says_what_is_wrong(problem: Words, palette: Palette) -> Stateful<Div> {
    let alert = a11y::scrolls(
        div().id("join/problem").min_h_0().overflow_y_scroll(),
        Role::Alert,
        problem.clone(),
        palette.foreground(),
    )
    .debug_selector(|| "join/problem".to_owned())
    .aria_value(SharedString::from(problem.clone()))
    .child(
        palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.danger())
            .px(px(look::GUTTER))
            .py(px(look::gap::XS))
            .child(problem),
    );
    Patch::default().live(Live::Assertive).on(alert)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{on_the_account_step, paste_over, press, until};
    use super::*;
    use ducktape_host::backend::recovery::not_a_recovery_phrase;
    use ducktape_host::contract::SoftKeyboard;
    use ducktape_host::contract::testing::{
        keyboards_asked_for_test, os_edits_touched_text_for_test, touch_first_for_test,
    };
    use ducktape_host::session::Standing;
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

    fn a_keyboard_that_learns_nothing() -> SoftKeyboard {
        SoftKeyboard::Show(Keyboard {
            kind: view_wire::VirtualKeyboard::Text,
            secure: true,
            takes_pictures: false,
        })
    }

    const PAPER: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    fn typing_the_words(cx: &mut TestAppContext) -> (Entity<Join>, Shared, &mut VisualTestContext) {
        touch_first_for_test(true);
        os_edits_touched_text_for_test(true);
        let (join, shared, cx) = on_the_account_step(cx);
        press(cx, "join/recover");
        assert_eq!(shown(&join, cx), Some(Step::Recover));
        keyboards_asked_for_test();
        press(cx, PLACE_IDS[0]);
        (join, shared, cx)
    }

    fn shown(join: &Entity<Join>, cx: &mut VisualTestContext) -> Option<Step> {
        join.read_with(cx, |join, cx| join.shown(cx))
    }

    fn sheet(join: &Entity<Join>, cx: &mut VisualTestContext) -> Sheet {
        join.update_in(cx, |join, window, cx| {
            join.recovery.places.read(cx).sheet(window, cx)
        })
    }

    fn write(join: &Entity<Join>, words: &str, cx: &mut VisualTestContext) {
        press(cx, PLACE_IDS[0]);
        let first = join.read_with(cx, |join, cx| {
            let places = join.recovery.places.read(cx);
            places.inputs().next().cloned().expect("the first place")
        });
        paste_over(&first, words, cx);
    }

    fn typed(join: &Entity<Join>, cx: &mut VisualTestContext) -> String {
        sheet(join, cx).phrase().trim().to_owned()
    }

    fn refused(shared: &Shared, cx: &mut VisualTestContext) -> Phrase {
        (shared.account).read_with(cx, |account, _| account.get().error.clone())
    }

    fn busy(shared: &Shared, cx: &mut VisualTestContext) -> bool {
        (shared.account).read_with(cx, |account, _| account.get().busy)
    }

    fn heard(cx: &mut VisualTestContext) -> String {
        cx.update(ducktape_host::render::draw_frame);
        let nodes = cx.update(|window, _| {
            let tree = window.sent_a11y_tree();
            ducktape_host::ax::snapshot("phone", tree.as_ref(), window, true)
        });
        serde_json::to_string(&nodes).expect("the nodes")
    }

    #[gpui_kit::test]
    fn the_first_instruction_fits_a_paper_of_either_length(cx: &mut TestAppContext) {
        let (_, _, cx) = typing_the_words(cx);
        let said = heard(cx);
        let longer = "If it has 24 words, press Type 24 words below.";
        assert!(said.contains(longer), "{said}");
        assert!(!said.contains("12 words"), "{said}");
        press(cx, "join/recover-other-paper");
        let said = heard(cx);
        let shorter = "If it has 12 words, press Type 12 words below.";
        assert!(said.contains(shorter), "{said}");
    }

    #[gpui_kit::test]
    fn words_that_make_no_key_are_refused_and_stay_to_be_mended_until_back(
        cx: &mut TestAppContext,
    ) {
        let (join, shared, cx) = typing_the_words(cx);
        let (cut_short, _) = PAPER.rsplit_once(' ').expect("twelve words");
        let misspelt = format!("{cut_short} ducktape");
        for wrong in [cut_short, &misspelt] {
            write(&join, wrong, cx);
            press(cx, "join/recover-submit");
            assert!(cx.debug_bounds("join/problem").is_some());
            assert_eq!(sheet(&join, cx).keys, Some(11), "the place to mend");
            assert_eq!(typed(&join, cx), wrong);
            assert!(refused(&shared, cx).is_empty(), "sent as they are");
        }
        let swapped = PAPER.replacen("winner thank", "thank winner", 1);
        write(&join, &swapped, cx);
        assert_eq!(sheet(&join, cx).keys, None, "the last word was typed");
        assert!(cx.debug_bounds("join/problem").is_some());
        press(cx, "join/recover-submit");
        assert_eq!(refused(&shared, cx), not_a_recovery_phrase(&swapped));
        assert_eq!(shown(&join, cx), Some(Step::Recover));
        assert!(!busy(&shared, cx));

        write(&join, PAPER, cx);
        assert!(refused(&shared, cx).is_empty(), "an edit takes it down");
        assert!(cx.debug_bounds("join/problem").is_none());
        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert_eq!(shown(&join, cx), Some(Step::Name));
        assert_eq!(typed(&join, cx), "", "the words outlived their step");
    }

    #[gpui_kit::test]
    fn a_word_offered_over_the_keyboard_is_taken_and_the_keys_go_on(cx: &mut TestAppContext) {
        let (join, _, cx) = typing_the_words(cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        keyboards_asked_for_test();
        let first = cx.debug_bounds(PLACE_IDS[0]).expect("the first place");
        cx.simulate_click(first.center(), Modifiers::none());
        cx.simulate_keystrokes("s a u");
        cx.run_until_parked();
        press(cx, "join/recover-offered-2");
        let taken = sheet(&join, cx);
        assert_eq!(taken.letters[0], "sausage");
        assert_eq!(taken.keys, Some(1));
        assert!(
            !keyboards_asked_for_test().contains(&SoftKeyboard::Hide),
            "the keyboard went as a word was taken"
        );
        assert!(cx.debug_bounds("join/recover-offered-2").is_none());
        write(&join, PAPER, cx);
        assert_eq!(
            keyboards_asked_for_test().last(),
            Some(&SoftKeyboard::Hide),
            "every word is in and the keyboard still covers the button"
        );
    }

    fn above_the_keys(paper: &str, width: f32, height: f32, points: u64, cx: &mut TestAppContext) {
        use ducktape_host::session::TextSize;
        use gpui_kit::{TouchEvent, TouchPhase, size};

        let (join, shared, cx) = typing_the_words(cx);
        shared.account.update(cx, |account, _| {
            let chain = account.seat().chain().to_owned();
            account.seed_network("", &chain, "")
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let words = paper.split_whitespace().count();
        if words == 24 {
            press(cx, "join/recover-other-paper");
        }
        let (before, word) = paper.rsplit_once(' ').expect("a last word");
        let (first, penultimate) = before.rsplit_once(' ').expect("a word before it");
        write(&join, first, cx);
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|window, cx| {
            cx.set_global(TextSize::of_points(Some(points)));
            window.refresh();
        });
        cx.run_until_parked();
        for letter in penultimate.chars() {
            cx.simulate_keystrokes(&letter.to_string());
        }
        cx.simulate_keystrokes("space x x");
        cx.run_until_parked();
        let problem = cx.debug_bounds("join/problem").expect("the wrong word");
        let add = cx.debug_bounds("join/recover-submit").expect("add");
        assert!(problem.size.height > px(0.) && problem.bottom() <= add.top());
        cx.simulate_keystrokes("backspace backspace");
        for letter in word.chars() {
            cx.simulate_keystrokes(&letter.to_string());
        }
        cx.run_until_parked();
        let last = words - 1;
        assert_eq!(sheet(&join, cx).keys, Some(last));
        assert_eq!(typed(&join, cx), paper);
        assert!(cx.debug_bounds("join/problem").is_none());
        let field = cx.debug_bounds(PLACE_IDS[last]).expect("the last place");
        let add = cx.debug_bounds("join/recover-submit").expect("add");
        assert!(field.top() >= px(look::HEADER) && field.bottom() <= add.top());
        assert!(add.bottom() <= px(height));
        assert!(add.left() >= px(0.) && add.right() <= px(width));
        assert!(add.size.height >= px(look::HIT));
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            cx.simulate_event(TouchEvent {
                phase,
                position: add.center(),
                ..Default::default()
            });
        }
        cx.run_until_parked();
        assert!(busy(&shared, cx) || !refused(&shared, cx).is_empty());
        press(cx, "back");
    }

    #[gpui_kit::test]
    fn the_twelfth_word_needs_no_return_to_reach_add(cx: &mut TestAppContext) {
        above_the_keys(PAPER, 402., 478., 17, cx);
    }

    #[gpui_kit::test]
    fn an_older_paper_with_large_letters_leaves_add_in_reach(cx: &mut TestAppContext) {
        let paper = "legal winner thank year wave sausage worth useful \
                     legal winner thank year wave sausage worth useful \
                     legal winner thank year wave sausage worth title";
        above_the_keys(paper, 320., 300., 33, cx);
    }

    #[gpui_kit::test]
    fn words_whose_network_does_not_answer_stay_to_be_sent_again(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        (shared.account).update(cx, |account, _| {
            let chain = account.seat().chain().to_owned();
            account.seed_network("", &chain, "")
        });
        write(&join, PAPER, cx);
        for _ in 0..2 {
            press(cx, "join/recover-submit");
            until(cx, |cx| {
                !busy(&shared, cx) && !refused(&shared, cx).is_empty()
            });
            assert_ne!(refused(&shared, cx), not_a_recovery_phrase(PAPER));
            assert!(cx.debug_bounds("join/problem").is_some());
            assert_eq!(shown(&join, cx), Some(Step::Recover));
            assert_eq!(typed(&join, cx), PAPER);
            shared
                .account
                .update(cx, |account, cx| account.clear_error(cx));
        }
    }

    #[gpui_kit::test]
    fn a_second_press_sends_nothing_and_back_lets_go_of_what_was_sent(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        write(&join, PAPER, cx);
        let sent = |cx: &mut VisualTestContext| {
            let (held, let_go) = futures::channel::oneshot::channel::<()>();
            shared.account.update(cx, |account, cx| {
                let call = cx.spawn(async move |_, _| {
                    let _held = held;
                    std::future::pending::<()>().await
                });
                account.begin_call(call, cx)
            });
            cx.run_until_parked();
            let_go
        };
        let mut let_go = sent(cx);
        press(cx, "join/recover-submit");
        let first = cx.debug_bounds(PLACE_IDS[0]).expect("the first place");
        cx.simulate_click(first.center(), Modifiers::none());
        cx.simulate_keystrokes("enter");
        assert_eq!(let_go.try_recv(), Ok(None), "a second press took its place");
        assert!(busy(&shared, cx));

        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert!(let_go.try_recv().is_err(), "Back left it going");
        assert_eq!(shown(&join, cx), Some(Step::Name));
        assert!(!busy(&shared, cx));
        assert_eq!(typed(&join, cx), "");
    }

    #[gpui_kit::test]
    fn the_words_leave_the_screen_once_this_device_is_on_the_account(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        write(&join, PAPER, cx);
        press(cx, PLACE_IDS[0]);
        keyboards_asked_for_test();
        (shared.account).update(cx, |account, cx| {
            account.joined(Ok(Some((7, "mina".into()))), cx)
        });
        cx.run_until_parked();
        assert_ne!(shown(&join, cx), Some(Step::Recover));
        assert_eq!(typed(&join, cx), "");
        assert_eq!(keyboards_asked_for_test().last(), Some(&SoftKeyboard::Hide));
        let stands = (shared.account).read_with(cx, |account, _| account.get().standing());
        assert_eq!(stands, Standing::Account(7, "mina".into()));
    }

    #[gpui_kit::test]
    fn every_recovery_word_is_typed_on_a_keyboard_that_learns_nothing(cx: &mut TestAppContext) {
        let (_, _, cx) = typing_the_words(cx);
        let secret = a_keyboard_that_learns_nothing();
        assert_eq!(keyboards_asked_for_test().last(), Some(&secret));
        press(cx, PLACE_IDS[0]);
        assert_eq!(keyboards_asked_for_test(), [secret], "a tap in the place");
    }

    #[gpui_kit::test]
    fn an_account_is_backed_up_by_one_press_that_asks_nothing_back(cx: &mut TestAppContext) {
        let (join, shared, cx) = on_the_account_step(cx);
        (shared.account).update(cx, |account, cx| {
            account.joined(Ok(Some((7, "mina".into()))), cx);
            let chain = account.seat().chain().to_owned();
            account.seed_network("", &chain, "");
            account.back_up(cx)
        });
        cx.run_until_parked();
        let shows_words = |cx: &mut VisualTestContext| {
            let shown = cx.debug_bounds("join/phrase-done").is_some();
            let held = (shared.account).read_with(cx, |account, _| account.phrase().is_some());
            assert_eq!(shown, held);
            shown
        };
        press(cx, "join/phrase-show");
        assert!(shows_words(cx), "held back while no node answers");
        assert!(refused(&shared, cx).is_empty());
        assert!(cx.debug_bounds("join/problem").is_none());
        assert!(cx.debug_bounds("join/phrase-cancel").is_none());
        let no = Err(Phrase::as_is("no"));
        (shared.account).update(cx, |account, cx| {
            let words = account.phrase().cloned().expect("on the page");
            account.recovery_key_added(&words, no, cx)
        });
        cx.run_until_parked();
        assert!(!shows_words(cx), "words that open nothing");
        assert!(cx.debug_bounds("join/problem").is_some());
        press(cx, "join/phrase-show");
        assert!(shows_words(cx));
        press(cx, "join/phrase-done");
        assert!(!shows_words(cx));
        assert_ne!(shown(&join, cx), Some(Step::Phrase));

        shared.account.update(cx, |account, cx| account.back_up(cx));
        cx.run_until_parked();
        press(cx, "join/phrase-cancel");
        assert_ne!(shown(&join, cx), Some(Step::Phrase), "held to it");
    }
}
