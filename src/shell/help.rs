//! The app's help, in a window on the desk: how to open a program, how the
//! windows and the sidebar, the bar or the window tops work, the account, and the keys,
//! in the words of the layout this window is drawn in. A new account, or a founder
//! once the team started, opens on it, greeted, in front; ⌘/, ⌘K's Help
//! and the empty desk's Help bring it back, with the keys first.

use super::layouts::DrawnLayout;
use super::shortcuts::{self, Does, Held, Toward};
use crate::a11y::Control as _;
use ducktape_host::locale::{Tongue, Words};

pub(super) fn help_view(
    super::entities::HelpDrawn {
        welcome,
        words_open_messages,
        dark,
        layout,
        asks,
    }: super::entities::HelpDrawn,
    look: design::Look,
    held: &Held,
    t: Tongue,
) -> gpui_kit::AnyElement {
    use super::ink::*;
    use gpui_kit::*;
    let side = layout == DrawnLayout::Sidebar;
    let headless = layout == DrawnLayout::Headless;
    let ink = Ink::of(look, dark);
    let section = |id: &'static str, title: Words| {
        mono(400, 12.)
            .text_color(ink.muted)
            .pt(px(28.))
            .pb(px(8.))
            .child(capitals(id, title))
    };
    let lines = |section: &'static str, texts: Vec<Words>| {
        texts.into_iter().enumerate().map(move |(n, text)| {
            let id = SharedString::from(format!("{section}/{n}"));
            div().pb(px(6.)).child(note(id, text, ink.ink))
        })
    };
    let lists = super::layouts::shows(layout, t);
    let chrome = chrome_words(layout, t);
    let what_ducktape_is = t.says(
        "Ducktape is a shared workspace where people and agents work \
         together on one network. Everyone there works under the same rules, the programs \
         the network runs, and what is said, written and decided stays on the network your \
         team runs.",
        "Ducktape는 사람과 에이전트가 한 네트워크에서 함께 일하는 공유 작업 공간입니다. \
         그곳의 모두가 네트워크가 돌리는 프로그램이라는 같은 규칙 아래에서 일하고, \
         말하고 쓰고 정한 것은 팀이 돌리는 네트워크에 남습니다.",
    );
    let (heading, lead_text) = match welcome {
        true => (
            t.says("Welcome to Ducktape", "Ducktape에 오신 것을 환영합니다"),
            t.says(
                format!("Your account is ready. {what_ducktape_is} {lists}"),
                format!("계정이 준비됐습니다. {what_ducktape_is} {lists}"),
            ),
        ),
        false => (
            t.says("Ducktape help", "Ducktape 도움말"),
            Words::as_is(format!("{what_ducktape_is} {lists}")),
        ),
    };
    let click = chrome.names_in.as_ref().map(|names_in| {
        t.says(
            format!(
                "Click a program's name in {names_in}. It opens as a tab next to the \
                 window you are in. If it is open already, you go there."
            ),
            format!(
                "{names_in}에서 프로그램 이름을 누르세요. 지금 창 바로 옆에 탭으로 열립니다. \
                 이미 열려 있으면 그 창으로 갑니다."
            ),
        )
    });
    let empty = held.label(Does::NewWindow).map(|n| {
        t.says(
            format!(
                "{n} opens a new tab next to the one you are in: type part of a program's \
                 name, pick it with ↑↓ and open it with ↵."
            ),
            format!(
                "{n}은(는) 지금 탭 옆에 새 탭을 엽니다. 프로그램 이름 일부를 입력하고 ↑↓로 고른 뒤 \
                 ↵로 여세요."
            ),
        )
    });
    let search = held.label(Does::Search);
    let ask = held.label(Does::Ask).filter(|_| asks);
    let searches = spotlight_words(search.as_deref(), asks.then_some(ask.as_deref()), t);
    let open = empty.into_iter().chain([searches]);
    let unfolds = (layout != DrawnLayout::Bar).then(|| {
        t.says(
            "Under Resources, a program with a list of its own unfolds it when clicked; the \
             arrow at the end of its row opens the program.",
            "‘앱’에서 목록이 있는 프로그램은 누르면 목록이 펼쳐지고, 줄 끝의 화살표를 누르면 \
             프로그램이 열립니다.",
        )
    });
    let open: Vec<Words> = click.into_iter().chain(unfolds).chain(open).collect();
    let closes = match held.label(Does::CloseWindow) {
        Some(w) => t.says(
            format!("{w} closes the tab you see and shows the one to its left."),
            format!("{w}은(는) 보던 탭을 닫고 바로 왼쪽 탭을 보여 줍니다."),
        ),
        None => t.says(
            "Closing the tab you see shows the one to its left.",
            "보던 탭을 닫으면 바로 왼쪽 탭이 나옵니다.",
        ),
    };
    let alone = match held.label(Does::Alone) {
        Some(alone) => t.says(
            format!(
                "{alone} or a double-click on a title bar shows only that window; again brings \
                 the others back beside it."
            ),
            format!(
                "{alone}이나 제목 막대 두 번 누르기는 그 창만 보여 주고, 한 번 더 하면 나머지가 \
                 옆에 돌아옵니다."
            ),
        ),
        None => t.says(
            "A double-click on a title bar shows only that window; again brings the others back \
             beside it.",
            "제목 막대를 두 번 누르면 그 창만 보이고, 한 번 더 하면 나머지가 옆에 돌아옵니다.",
        ),
    };
    let sides = (held.together(&Toward::Go.sides())).zip(held.together(&Toward::Carry.sides()));
    let sides = sides.map(|(go, carry)| {
        t.says(
            format!(
                "{go} goes to the window on that side, and {carry} takes the one you are in one \
                 step there: into the window it meets, as a tab, or where there is none, to a \
                 place of its own."
            ),
            format!(
                "{go}은(는) 그쪽에 있는 창으로 갑니다. {carry}은(는) 지금 창을 그쪽으로 한 걸음 \
                 옮깁니다. 그쪽에 창이 있으면 그 창의 탭이 되고, 없으면 그쪽에 따로 놓입니다."
            ),
        )
    });
    let windows = [
        t.says(
            format!(
                "Windows open in one place are tabs in its title bar. Click a tab to turn to its \
                 window, drag it along the bar to change their order, or drag it to a side to put \
                 it beside the others. {closes} Tabs with no room are listed by the + and a number \
                 after the last one."
            ),
            format!(
                "한자리에 연 창은 그 자리의 제목 막대에 탭으로 나란히 보입니다. 탭을 누르면 그 창이 \
                 나오고, 막대를 따라 끌면 순서가 바뀌고, 끌어서 한쪽에 놓으면 나란히 놓입니다. \
                 {closes} 자리가 모자란 탭은 마지막 탭 옆의 +숫자를 누르면 나옵니다."
            ),
        ),
        t.says(
            "Drag a program's name, a row or a link onto a side of a window: it opens there, \
             beside what is open, in the place drawn as you drag. Let go on a window's title \
             bar or in its middle and it opens as a tab there.",
            "프로그램 이름이나 목록의 줄, 링크를 끌어 창의 한쪽에 놓으면, 끄는 동안 그려지는 \
             그 자리에 나란히 열립니다. 창의 제목 막대나 가운데에 놓으면 그 자리에 탭으로 열립니다.",
        ),
        t.says(
            "Drag a title bar to move its window to another side, and the line between two \
             windows to size them. Double-click the line to make them even.",
            "제목 막대를 끌면 창이 다른 자리로 옮겨지고, 창 사이의 선을 끌면 크기가 바뀝니다. \
             선을 두 번 누르면 크기가 같아집니다.",
        ),
        chrome.buttons,
        alone,
    ];
    let windows: Vec<Words> = windows.into_iter().chain(sides).collect();
    let shift_click = (layout == DrawnLayout::Bar).then(|| {
        t.says(
            format!(
                "Shift-click a program's name, or press Shift+{} on it, to show it \
                 in place of the window you are in.",
                super::panes::keep_key()
            ),
            format!(
                "프로그램 이름을 Shift와 함께 누르거나, 이름 위에서 Shift+{}를 누르면 \
                 지금 창 대신 보여 줍니다.",
                super::panes::keep_key()
            ),
        )
    });
    let bar: Vec<Words> = std::iter::once(chrome.line).chain(shift_click).collect();
    let account = [
        t.says(
            format!(
                "The key that signs for you is kept by this device's system. The \
                 account menu, {} your name, holds the rest:",
                match side {
                    false => "under",
                    true => "above",
                }
            ),
            format!(
                "나를 대신해 서명하는 키는 이 기기의 시스템이 보관합니다. 나머지는 이름 {} \
                 계정 메뉴에 있습니다:",
                match side {
                    false => "아래의",
                    true => "위의",
                }
            ),
        ),
        t.says(
            "Invite someone… opens where an invite is made: a link and its QR code that let \
             one person in, once.",
            "사람 초대…는 초대를 만드는 곳을 엽니다. 초대는 링크와 QR 코드이고, 한 사람이 한 번 \
             들어올 수 있습니다.",
        ),
        t.says(
            "Add a device… signs another device in to this account: type the code \
             it shows, and approve only if both show the same fingerprint.",
            "기기 추가…는 다른 기기를 이 계정에 로그인시킵니다. 그 기기가 보여 주는 코드를 \
             입력하고, 양쪽에 같은 지문이 보일 때만 승인하세요.",
        ),
        match words_open_messages {
            true => t.says(
                "Make recovery words… writes down words that get you back in, and open your \
                 old encrypted messages, if you lose every device. Anyone holding them can \
                 do both. Keep them on paper, somewhere safe.",
                "복구 단어 만들기…는 기기를 모두 잃어도 다시 들어와 예전 암호화 메시지까지 열 수 있는 \
                 단어를 적게 합니다. 단어를 가진 누구라도 그렇게 할 수 있으니 종이에 적어 안전한 \
                 곳에 두세요.",
            ),
            false => t.says(
                "Make recovery words… writes down words that get you back in if you \
                 lose every device. Keep them on paper, somewhere safe.",
                "복구 단어 만들기…는 기기를 모두 잃어도 다시 들어올 수 있는 단어를 적게 합니다. \
                 종이에 적어 안전한 곳에 두세요.",
            ),
        },
        t.says(
            "Lock puts this device's key away until you unlock it. The node menu's Use … \
             moves to another node of this network; Manage networks… forgets one.",
            "잠그기는 잠금을 풀 때까지 이 기기의 키를 치워 둡니다. 노드 메뉴의 … 사용은 \
             이 네트워크의 다른 노드로 옮기고, 네트워크 관리…는 네트워크를 잊습니다.",
        ),
    ];
    let keys = shortcuts::listed(held, headless, t).into_iter().enumerate();
    let keys = keys.map(|(n, (chord, what))| {
        div()
            .flex()
            .items_start()
            .line_height(px(13. * 1.55))
            .gap(px(16.))
            .py(px(6.))
            .border_b_1()
            .border_color(ink.line)
            .child(
                mono(400, 12.)
                    .w(px(128.))
                    .flex_shrink_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("keys/{n}/chord")), chord)),
            )
            .child(
                sans(400, 13.)
                    .flex_1()
                    .min_w_0()
                    .text_color(ink.ink)
                    .child(words(SharedString::from(format!("keys/{n}")), what)),
            )
    });
    let keys = keys.map(IntoElement::into_any_element);
    let changes = t.says(
        "Settings, Shortcuts changes any of them but the last ones, and has those of each program.",
        "설정의 단축키에서 바꿀 수 있습니다. 마지막 몇 개만 정해져 있고, 프로그램마다 따로 쓰는 \
         단축키도 거기에 있습니다.",
    );
    let changes = div()
        .pb(px(6.))
        .child(note("keys/changes", changes, ink.muted));
    let section_of_keys = [
        section("keys", t.says("Keys", "키")).into_any_element(),
        changes.into_any_element(),
    ];
    let keys = section_of_keys.into_iter().chain(keys);
    let (keys_first, keys_last) = match welcome {
        true => (None, Some(keys)),
        false => (Some(keys), None),
    };
    let page = div().id("help").size_full().overflow_scroll();
    crate::a11y::scrolls(page, Role::Document, t.says("Help", "도움말"), ink.ink)
        .child(
            div()
                .id("help/page")
                .control(Role::Group, heading.clone())
                .mx_auto()
                .w_full()
                .max_w(px(560.))
                .px(px(32.))
                .py(px(32.))
                .flex()
                .flex_col()
                .child(h1("heading", heading, &ink))
                .child(div().pt(px(12.)).child(lead("lead", lead_text, &ink)))
                .children(keys_first.into_iter().flatten())
                .child(section("open", t.says("Open a program", "프로그램 열기")))
                .children(lines("open", open))
                .child(section("windows", t.says("Windows", "창")))
                .children(lines("windows", windows))
                .child(section("bar", chrome.title))
                .children(lines("bar", bar))
                .child(section("account", t.says("Your account", "내 계정")))
                .children(lines("account", account.into()))
                .children(keys_last.into_iter().flatten()),
        )
        .into_any_element()
}

/// `asks` is where an agent can be asked, with the key that asks where it has one.
fn spotlight_words(search: Option<&str>, asks: Option<Option<&str>>, t: Tongue) -> Words {
    let finds = match search {
        Some(search) => t.says(
            format!("{search} searches programs, networks and actions from anywhere."),
            format!("{search}은(는) 어디서든 프로그램, 네트워크, 동작을 찾습니다."),
        ),
        None => t.says(
            "Search finds programs, networks and actions.",
            "검색은 프로그램, 네트워크, 동작을 찾습니다.",
        ),
    };
    let sends = match asks {
        None => return finds,
        Some(Some(ask)) => t.says(
            format!(
                "Tab there, or {ask}, switches it to Ask: what you type goes to an agent, and the \
                 conversation opens."
            ),
            format!(
                "거기서 Tab이나 {ask}를 누르면 묻기로 바뀌어, 입력한 내용이 에이전트에게 가고, 그 대화가 열립니다."
            ),
        ),
        Some(None) => t.says(
            "Tab there switches it to Ask: what you type goes to an agent, and the conversation opens.",
            "거기서 Tab을 누르면 묻기로 바뀌어, 입력한 내용이 에이전트에게 가고, 그 대화가 열립니다.",
        ),
    };
    Words::as_is(format!("{finds} {sends}"))
}

struct ChromeWords {
    names_in: Option<Words>,
    title: Words,
    buttons: Words,
    line: Words,
}

fn chrome_words(layout: DrawnLayout, t: Tongue) -> ChromeWords {
    let marks = t.says(
        "the bell, for notifications; the dot, for how your node is doing;",
        "알림을 보는 종; 노드 상태를 보는 점;",
    );
    let tail = t.says(
        format!(
            "{marks} your name, for the account menu; and the gear, for Ducktape's settings \
             (appearance, notifications, networks)."
        ),
        format!(
            "{marks} 계정 메뉴를 여는 내 이름; \
             Ducktape 설정(모양, 알림, 네트워크)을 여는 톱니바퀴."
        ),
    );
    let rail = t.says(
        "The tiles down the left edge are your networks: click one to switch \
         to it, drop one on another to reorder them, and Add a network… and Manage \
         networks… follow them.",
        "왼쪽 가장자리의 타일이 내 네트워크입니다. 누르면 그 네트워크로 전환하고, \
         다른 타일 위에 놓으면 순서가 바뀌며, 그 아래에 네트워크 추가…와 네트워크 관리…가 있습니다.",
    );
    let desk_buttons = t.says(
        "In a title bar, ⋯ copies the window's link, opens the same program once \
         more in a new tab, shows the window alone, moves it out into one of its own (its arrow \
         brings it back), or closes all of the bar's tabs at once, and × closes the window you see.",
        "제목 막대의 ⋯에서는 창의 링크를 복사하고, 같은 프로그램을 새 탭에 하나 더 열고, 그 창만 \
         보거나, 창을 따로 떼어 내거나(떼어 낸 창의 화살표로 되돌립니다), 그 막대의 탭을 한 번에 모두 \
         닫습니다. ×는 보던 창을 닫습니다.",
    );
    let column = t.says(
        format!(
            "Top to bottom: the network's name; Search; Now, what others just did; Desk; then \
             Workspace, the network's folders and your direct rooms, or Resources, every \
             program the network runs. Along the foot: {tail} {rail}"
        ),
        format!(
            "위부터: 네트워크 이름; 검색; 다른 사람들이 방금 한 일을 보여 주는 활동 현황; 데스크; 그다음 \
             작업 공간(네트워크의 폴더와 내 개인 방) 또는 앱(네트워크가 돌리는 모든 프로그램). \
             아래쪽: {tail} {rail}"
        ),
    );
    match layout {
        DrawnLayout::Headless => ChromeWords {
            names_in: None,
            title: t.says("The control center", "컨트롤 센터"),
            buttons: t.says(
                "In a title bar, × closes the window.",
                "제목 막대의 ×는 창을 닫습니다.",
            ),
            line: t.says(
                format!(
                    "The control center is one small window with the sidebar, and what you open \
                     from it comes up in a window of its own. {column} Closed, it comes back \
                     with Open Ducktape in the tray icon's menu. At the top of every other \
                     window: the network's name, to switch networks; {marks} and your name."
                ),
                format!(
                    "컨트롤 센터는 사이드바가 든 작은 창 하나이고, 거기서 연 것은 제 창으로 뜹니다. \
                     {column} 닫아도 트레이 아이콘 메뉴의 Ducktape 열기로 다시 나옵니다. \
                     다른 창마다 위쪽에: 네트워크를 전환하는 네트워크 이름; {marks} 내 이름."
                ),
            ),
        },
        DrawnLayout::Bar => ChromeWords {
            names_in: Some(t.says("the bar", "막대")),
            title: t.says("The bar", "막대"),
            buttons: desk_buttons,
            line: t.says(
                format!("Left to right: the programs; Search; {tail} {rail}"),
                format!("왼쪽부터: 프로그램; 검색; {tail} {rail}"),
            ),
        },
        DrawnLayout::Sidebar => ChromeWords {
            names_in: Some(t.says("the column", "옆 목록")),
            title: t.says("The sidebar", "사이드바"),
            buttons: desk_buttons,
            line: column,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{chrome_words, spotlight_words};
    use crate::shell::layouts::DrawnLayout;
    use ducktape_host::locale::Tongue;

    #[test]
    fn only_separate_windows_switch_networks_by_name_and_list_their_programs_in_the_column() {
        let headless = chrome_words(DrawnLayout::Headless, Tongue::ENGLISH);
        let bar = chrome_words(DrawnLayout::Bar, Tongue::ENGLISH);
        let sidebar = chrome_words(DrawnLayout::Sidebar, Tongue::ENGLISH);
        assert!(headless.line.contains("name, to switch networks"));
        assert!(headless.line.contains(sidebar.line.as_str()));
        assert!(headless.line.contains("Open Ducktape"));
        assert_eq!(headless.names_in, None);
        assert!(!headless.buttons.contains('⋯'));
        assert!(bar.buttons.contains("⋯ copies the window's link"));
        assert!(!bar.line.contains("network's name"));
        assert!(!sidebar.line.contains("to switch networks;"));
        assert!(bar.line.contains("Manage networks…"));
        assert!(sidebar.line.contains("Manage networks…"));
    }

    #[test]
    fn search_is_told_with_ask_only_where_an_agent_can_be_asked() {
        let told = |asks| spotlight_words(Some("K"), asks, Tongue::ENGLISH);
        assert!(told(Some(Some("E"))).contains("or E, switches it to Ask"));
        assert!(told(Some(None)).contains("Tab there switches it to Ask"));
        assert!(!told(None).contains("Ask"));
        assert!(told(None).contains("K searches programs"));
        let keyless = spotlight_words(None, None, Tongue::ENGLISH);
        assert!(keyless.contains("Search finds programs"));
    }

    #[test]
    fn the_sidebar_is_told_by_the_sidebar_programs_sections() {
        let lists = crate::shell::layouts::shows(DrawnLayout::Sidebar, Tongue::ENGLISH);
        let line = chrome_words(DrawnLayout::Sidebar, Tongue::ENGLISH).line;
        for section in ["Desk", "Workspace", "Resources"] {
            assert!(lists.contains(section));
            assert!(line.contains(section));
        }
        assert!(!line.contains("empty windows"));
    }
}
