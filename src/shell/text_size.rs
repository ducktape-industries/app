//! Cmd/Ctrl + and − step the size in Settings (`Prefs`). The window menu steps a single pane's
//! size (`Desk`) until it matches the others or the user resets it.

use super::layers::WindowRoot;
use ducktape_host::locale::Tongue;
use ducktape_host::session::TextSize;
use gpui_kit::{App, Context};

/// From the size that stands to the next, or `None` to give up the one chosen.
pub(super) type Step = Option<fn(TextSize) -> TextSize>;

pub(super) fn tell(size: TextSize, cx: &mut App) {
    let (t, points) = (Tongue::of(cx), size.points());
    super::spoken::say(say!(t, text_size_points, points), cx);
}

impl WindowRoot {
    pub(super) fn size_every_window(&self, step: Step, cx: &mut Context<Self>) {
        let prefs = self.app.prefs.clone();
        prefs.update(cx, |prefs, cx| match step {
            Some(step) => {
                let size = step(prefs.get().drawn_text_size());
                prefs.choose_text_size(size, cx);
            }
            None => prefs.set_text_size(None, cx),
        });
        let drawn = prefs.read(cx).get().drawn_text_size();
        tell(drawn, cx);
    }

    pub(super) fn size_front_window(&self, step: Step, cx: &mut Context<Self>) {
        let is_covered = self.overlays.read(cx).get().is_some();
        let front = self.desk.read(cx).get().front_pane();
        let front = front.filter(|_| !is_covered).map(|pane| pane.instance);
        if let Some(instance) = front {
            self.size_window(instance, step, cx);
        }
    }

    pub(super) fn size_window(&self, instance: u64, step: Step, cx: &mut Context<Self>) {
        let every_window = self.app.prefs.read(cx).get().drawn_text_size();
        let mut views = (self.desk.read(cx).get().panes.iter()).filter(|pane| pane.is_view());
        let Some(pane) = views.find(|pane| pane.instance == instance) else {
            return;
        };
        let stands = pane.text_size.unwrap_or(every_window);
        let own = step.map(|step| step(stands));
        let own = own.filter(|size| *size != every_window);
        self.desk
            .update(cx, |desk, cx| desk.set_text_size(instance, own, cx));
        tell(own.unwrap_or(every_window), cx);
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;
