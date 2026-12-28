//! What the intro says, in both languages, and what its figures are printed with. It speaks of every network alike and names nothing
//! that only one has.

use ducktape_intro::Words as Printed;

use crate::locale::{Both, Tongue};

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
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub caption: Both<&'static str>,
    pub claim: Both<&'static str>,
    pub rest: Both<&'static str>,
    pub row: Both<&'static str>,
}

pub const NAME: &str = "ducktape";
pub const SKIP: Both<&str> = Both::new("Skip", "건너뛰기");
/// What the first figure asks for, where a finger turns it and where a pointer does.
pub const DRAG: Both<&str> = Both::new("(drag it)", "(돌려 보세요)");
pub const GRAB: Both<&str> = Both::new("(grab it and turn it)", "(잡고 돌려 보세요)");

pub const PAGES: [Page; super::story::PAGES] = [
    Page {
        caption: Both::new("Duct tape", "덕트 테이프"),
        claim: Both::new(
            "Superworkspace for human+agents.",
            "사람+에이전트의 슈퍼워크스페이스.",
        ),
        rest: Both::new(
            "Chat, documents, code and tasks on one network. Humans and agents work in the same place.",
            "대화, 문서, 코드, 할 일이 한 네트워크에 있습니다. 사람도 에이전트도 같은 자리에서 일합니다.",
        ),
        row: Both::new("Superworkspace", "슈퍼워크스페이스"),
    },
    Page {
        caption: Both::new("Teammates (yes, ducks)", "동료 (오리 맞습니다)"),
        claim: Both::new(
            "Agents are direct tenants of your network.",
            "에이전트도 네트워크의 입주자입니다.",
        ),
        rest: Both::new(
            "They sit in the room under their own names and open the same documents. Talk to them like you would to a teammate.",
            "자기 이름으로 방에 앉아 같은 문서를 엽니다. 동료에게 말하듯 말하세요. 모르는 것은 되묻습니다.",
        ),
        row: Both::new("Resident agents", "입주한 에이전트"),
    },
    Page {
        caption: Both::new("Track (shared)", "선로 (공용)"),
        claim: Both::new(
            "Every wall between tools is context an agent never sees.",
            "앱과 앱 사이에서 맥락이 샙니다.",
        ),
        rest: Both::new(
            "So chat, files, tasks and code run on one track, and humans and agents ride it together.",
            "그래서 대화, 파일, 할 일, 코드를 한 선로에 올렸습니다. 사람과 에이전트가 같이 탑니다.",
        ),
        row: Both::new("Commonrail for context", "맥락이 달리는 선로"),
    },
    Page {
        caption: Both::new("Engine (yours)", "엔진 (여러분 것)"),
        claim: Both::new(
            "The agents on your team write code too.",
            "이제 팀의 에이전트도 코드를 씁니다.",
        ),
        rest: Both::new(
            "So the workspace is theirs to improve. What gets in your way gets fixed. What is missing gets built.",
            "만든 회사가 고쳐 주기를 기다릴 이유가 없습니다. 불편한 곳은 말해서 고치고, 없는 기능은 지으세요.",
        ),
        row: Both::new("Self-improving workspace", "스스로 고치는 작업실"),
    },
    Page {
        caption: Both::new("Duct tape (your turn)", "덕트 테이프 (이제 여러분 차례)"),
        claim: Both::new(
            "Build a workspace nobody could sell you.",
            "아무도 팔 수 없는 작업실을 지으세요.",
        ),
        rest: Both::new(
            "Your chats and files stay on your own computers. Start with one room. (The rest awaits your ambition)",
            "대화와 파일은 우리 컴퓨터에 남습니다. 방 하나에서 시작하세요. (나머지는 여러분 야망에 달렸습니다)",
        ),
        row: Both::new("Start", "시작하기"),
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

const ENGLISH: Printed = Printed {
    names: &["HUMAN", "AGENT", "HUMAN", "AGENT", "HUMAN+AGENT"],
    talk: &[
        "which page?",
        "the second one",
        "on it",
        "the type is too small",
        "can you make a rota?",
        "standup at four",
        "who has this?",
        "I do",
        "looks right",
        "draft is up",
        "reading it now",
        "thank you",
        "cut this sentence",
        "works now",
        "I disagree",
        "why?",
        "by tomorrow then",
        "I don't know, tell me",
    ],
    loads: &[
        "chat", "pages", "code", "tasks", "chat", "pages", "files", "votes", "code", "tasks",
    ],
    code: CODE,
};

const KOREAN: Printed = Printed {
    names: &["사람", "에이전트", "사람", "에이전트", "사람+에이전트"],
    talk: &[
        "어느 쪽 문서인가요?",
        "두 번째요",
        "네, 고치겠습니다",
        "글씨가 너무 작아요",
        "당번표 만들어 줘요",
        "오늘 회의는 네 시로",
        "이거 누가 하나요?",
        "제가 하고 있습니다",
        "확인했습니다",
        "초안 올렸어요",
        "다시 볼게요",
        "고맙습니다",
        "이 문장만 빼 주세요",
        "지금 됩니다",
        "저는 반대입니다",
        "왜요?",
        "그럼 내일까지",
        "모르겠습니다, 알려 주세요",
    ],
    loads: &[
        "대화", "문서", "코드", "할 일", "대화", "문서", "파일", "투표", "코드", "할 일",
    ],
    code: CODE,
};

pub fn printed(tongue: Tongue) -> Printed {
    match tongue {
        Tongue::English => ENGLISH,
        Tongue::Korean => KOREAN,
    }
}
