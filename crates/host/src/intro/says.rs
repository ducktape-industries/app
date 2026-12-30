//! What the intro says, and what its figures are printed with. It speaks of every network alike and names nothing
//! that only one has.

use ducktape_intro::Words as Printed;

use crate::locale::{Phrase, Tongue};

pub const SANS: &str = "Geist";
pub const MONO: &str = "Geist Mono";

/// The page's two colors, and what is said more quietly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub page: u32,
    pub ink: u32,
    pub quiet: u32,
}

const PAPER: u32 = 0x00F9_F8F5;
const INK: u32 = 0x0019_191A;

pub const fn colors(dark: bool) -> Colors {
    match dark {
        true => Colors {
            page: INK,
            ink: PAPER,
            quiet: 0x009A_9A98,
        },
        false => Colors {
            page: PAPER,
            ink: INK,
            quiet: 0x006E_6D69,
        },
    }
}

/// A page's words: under its figure, its paragraph, whose first sentence is underlined, and its row in the index.
#[derive(Clone, Debug)]
pub struct Page {
    pub caption: Phrase,
    pub claim: Phrase,
    pub rest: Phrase,
    pub row: Phrase,
}

pub const NAME: &str = "ducktape";
pub const SKIP: Phrase = crate::sentences::skip;
/// What the first figure asks for, where a finger turns it and where a pointer does.
pub const DRAG: Phrase = crate::sentences::drag_it;
pub const GRAB: Phrase = crate::sentences::grab_it_and_turn_it;

pub const PAGES: [Page; super::story::PAGES] = [
    Page {
        caption: crate::sentences::duct_tape,
        claim: crate::sentences::superworkspace_for_human_agents,
        rest: crate::sentences::chat_documents_code_and_tasks,
        row: crate::sentences::superworkspace,
    },
    Page {
        caption: crate::sentences::teammates_yes_ducks,
        claim: crate::sentences::agents_are_direct_tenants_of,
        rest: crate::sentences::they_sit_in_room_under,
        row: crate::sentences::resident_agents,
    },
    Page {
        caption: crate::sentences::track_shared,
        claim: crate::sentences::every_wall_between_tools_is,
        rest: crate::sentences::so_chat_files_tasks_and,
        row: crate::sentences::commonrail_for_context,
    },
    Page {
        caption: crate::sentences::engine_yours,
        claim: crate::sentences::agents_on_your_team_write,
        rest: crate::sentences::so_workspace_is_theirs_to,
        row: crate::sentences::self_improving_workspace,
    },
    Page {
        caption: crate::sentences::duct_tape_your_turn,
        claim: crate::sentences::build_workspace_nobody_could_sell,
        rest: crate::sentences::your_chats_and_files_stay,
        row: crate::sentences::start_using,
    },
];

/// Code reads the same in every language.
const CODE: &[&str] = &[
    "let pane = split(rect, now);",
    "+ if due <= today { ask(owner) }",
    "- retry(3)",
    "fn route(op: Op) -> Seat {",
    "}",
    "diff +12 -340",
    "commit 7e41c0",
    "- font_size: 11",
    "+ font_size: 15",
    "merge ask",
    "review: approve",
    "impl Tool for Yours {",
    "build ok",
    "test 214 passed",
    "+ button(\"rota\")",
    "- // TODO",
];

/// The language the figures are printed in for whoever `tongue` reads to: that one, or English where neither face they are
/// printed with holds its letters, Latin or Hangul.
pub fn in_print(tongue: Tongue) -> Tongue {
    let has_a_face = |letter: char| matches!(letter, '\0'..='\u{24f}' | '\u{ac00}'..='\u{d7a3}');
    let word = crate::sentences::human_in_print.said(tongue);
    match word.chars().all(has_a_face) {
        true => tongue,
        false => Tongue::ENGLISH,
    }
}

/// What the figures are printed with, for whoever `tongue` reads to.
pub fn printed(tongue: Tongue) -> Printed {
    let said = |words: &[Phrase]| words.iter().map(|word| word.said(tongue).into()).collect();
    let human = crate::sentences::human_in_print;
    let agent = crate::sentences::agent_in_print;
    Printed {
        names: said(&[
            human.clone(),
            agent.clone(),
            human,
            agent,
            crate::sentences::human_and_agent_in_print,
        ]),
        talk: said(&[
            crate::sentences::which_document,
            crate::sentences::the_second_one,
            crate::sentences::on_it,
            crate::sentences::the_type_is_too_small,
            crate::sentences::can_you_make_a_rota,
            crate::sentences::standup_at_four,
            crate::sentences::who_has_this,
            crate::sentences::i_do,
            crate::sentences::looks_right,
            crate::sentences::draft_is_up,
            crate::sentences::reading_it_now,
            crate::sentences::thank_you,
            crate::sentences::cut_this_sentence,
            crate::sentences::works_now,
            crate::sentences::i_disagree,
            crate::sentences::why_so,
            crate::sentences::by_tomorrow_then,
            crate::sentences::tell_me,
        ]),
        loads: said(&[
            crate::sentences::load_of_chat,
            crate::sentences::load_of_pages,
            crate::sentences::load_of_code,
            crate::sentences::load_of_tasks,
            crate::sentences::load_of_chat,
            crate::sentences::load_of_pages,
            crate::sentences::load_of_files,
            crate::sentences::load_of_approvals,
            crate::sentences::load_of_code,
            crate::sentences::load_of_tasks,
        ]),
        code: CODE.iter().map(|&code| code.to_owned()).collect(),
    }
}
