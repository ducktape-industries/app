//! What a window does to its panes: the messages the bar, the keys and the
//! panes' own controls send (`pane_message`, `open_here`, `open_view`),
//! and a pane's name. The panes themselves are drawn by
//! `layers::PaneLayer` and `layers::PaneView`; where they sit, stack and
//! which has the keys is `ui::layout`'s; their seats are
//! `entities::Seats`'.
use super::*;
use ducktape_host::history::Arrival;
use ducktape_host::locale::Words;
use gpui_kit::{Context, Window};

pub(in crate::shell) fn label(
    rail: &[crate::runtime::RailRow],
    program: &str,
    t: ducktape_host::locale::Tongue,
) -> Words {
    if program == layout::EMPTY {
        return t.says("Empty", "빈 창");
    }
    if program == layout::HELP {
        return t.says("Help", "도움말");
    }
    if program == layout::MEMORY {
        return t.says("Memory", "메모리");
    }
    if program == layout::ARTIFACT {
        return t.says("Artifact", "아티팩트");
    }
    if program == layout::SETTINGS {
        return t.says("Settings", "설정");
    }
    if program == layout::HALO_LOG {
        return t.says("Halo log", "halo 로그");
    }
    rail.iter().find(|row| row.program == program).map_or_else(
        || Words::as_is(program.to_owned()),
        |row| Words::as_is(row.label.clone()),
    )
}

/// The key that keeps a menu's pick, as this machine's keyboards name it.
pub(super) fn keep_key() -> &'static str {
    match super::keys::mac_labels() {
        true => "Return",
        false => "Enter",
    }
}

impl WindowRoot {
    pub(super) fn pane_message(
        &mut self,
        message: PaneMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_switch();
        let key = self.key;
        let windows = self.app.windows.clone();
        match message {
            PaneMessage::Close(index) => {
                windows.update(cx, |windows, cx| windows.close_pane(key, index, cx))
            }
            PaneMessage::PopOut { index, at } => {
                let network = self.app.net.network.clone();
                let at = at.or_else(|| {
                    let layout = self.layout(cx);
                    let pane = layout.panes.get(index);
                    let in_a_split = layout.stands_alone() == Some(false);
                    let frame = layout.frame(index).filter(|_| in_a_split);
                    let frame = frame.map(|frame| layout::Frame {
                        y: frame.y + layout.over,
                        ..frame
                    });
                    let drawn = self.drawn.read(cx).get();
                    let inset = super::layers::chrome_inset(
                        drawn.layout,
                        super::layers::sidebar_width_of(drawn.sidebar_width, window),
                    );
                    Some(super::windows::unseated(
                        window.bounds(),
                        window.zoom(),
                        inset,
                        frame,
                        window.display(cx).map(|display| display.bounds()),
                        pane.map_or(super::windows::POPOUT_MIN, |pane| {
                            super::windows::popout_min(&network, pane.program)
                        }),
                        super::windows::popout_extent(&network, pane.map(|pane| pane.program)),
                    ))
                });
                windows.update(cx, |windows, cx| {
                    _ = windows.pop_out(key, index, at, None, cx)
                })
            }
            PaneMessage::PopIn => windows.update(cx, |windows, cx| windows.pop_in(key, cx)),
            PaneMessage::Open(program) => {
                let seat = crate::ui::layout::Seat::Any;
                _ = windows.update(cx, |windows, cx| {
                    windows.open_program(key, program, seat, Arrival::Front, cx)
                })
            }
            message => self.desk.update(cx, |desk, cx| desk.moved_by(message, cx)),
        }
        self.panes.update(cx, |panes, _| panes.panes_moved = true);
        cx.notify();
    }

    pub(super) fn open_here(
        &mut self,
        index: usize,
        program: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane_message(PaneMessage::Focus(index), window, cx);
        self.open_view(program, window, cx);
    }

    pub(super) fn open_view(
        &mut self,
        program: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pane_message(PaneMessage::Open(program), window, cx);
    }

    /// The window with the keys, while the desk's own keys are heard.
    fn desk_pane(&self, cx: &gpui_kit::App) -> Option<usize> {
        self.layout(cx).front().filter(|_| self.desk_keys(cx))
    }

    pub(super) fn pane_alone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.desk_pane(cx) {
            self.pane_message(PaneMessage::Alone(index), window, cx);
        }
    }

    pub(super) fn pane_to_side(
        &mut self,
        side: layout::Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.desk_pane(cx).is_some() {
            self.pane_message(PaneMessage::Side(side), window, cx);
        }
    }
}
