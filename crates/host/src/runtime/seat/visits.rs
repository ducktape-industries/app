//! A seat's part in its window's history (`crate::history`): where its view's scrollers stood at the
//! person's last act on the page, or as a route or a return came, is told ahead of the place the view
//! names next, and is put back as the view stands where Back or Forward returned it, which ends there.
use crate::history::Stood;
use crate::render::ViewTree;
use crate::runtime::{Destination, Intent};
use gpui_kit::{App, Entity};
use view_wire::methods::Navigation;

#[derive(Default)]
pub(super) struct Visits {
    left: Option<Stood>,
    awaits: bool,
    returns: Option<(Vec<u8>, Stood)>,
}

impl Visits {
    pub(super) fn goes_elsewhere(handed: Option<&Destination>, intents: &[Intent]) -> bool {
        let visits = |intent: &Intent| matches!(intent, Intent::Navigate(Navigation::Visit(_)));
        handed.is_some() || intents.iter().any(visits)
    }

    pub(super) fn follow(
        &mut self,
        handed: Option<Destination>,
        intents: Vec<Intent>,
        tree: Option<&Entity<ViewTree>>,
        cx: &mut App,
    ) -> Vec<Intent> {
        let Some(tree) = tree else {
            return intents;
        };
        if tree.update(cx, |tree, _| tree.acted()) {
            self.left = Some(tree.read(cx).stood());
        }
        let mut told = Vec::with_capacity(intents.len());
        match handed {
            Some(Destination::Route(_)) => {
                let awaited = std::mem::replace(&mut self.awaits, true);
                let kept = self.left.take().filter(|_| awaited);
                self.left = Some(kept.unwrap_or_else(|| tree.read(cx).stood()));
                self.returns = None;
            }
            Some(Destination::Return(place, stood)) => {
                told.push(Intent::Left(tree.read(cx).stood()));
                *self = Self {
                    returns: Some((place, stood)),
                    ..Self::default()
                };
            }
            None => {}
        }
        for intent in intents {
            match &intent {
                Intent::Navigate(Navigation::Visit(_)) => {
                    self.awaits = false;
                    told.push(self.tells_what_is_left(tree, cx));
                    tree.update(cx, |tree, _| tree.leaves());
                }
                Intent::Navigate(Navigation::Replace(place)) => {
                    self.awaits = false;
                    let returned = self.returns.take().filter(|(to, _)| to == place);
                    if let Some((_, stood)) = returned {
                        tree.update(cx, |tree, cx| tree.stands_again(stood, cx));
                        continue;
                    }
                    told.push(self.tells_what_is_left(tree, cx));
                }
                _ => {}
            }
            told.push(intent);
        }
        told
    }

    fn tells_what_is_left(&mut self, tree: &Entity<ViewTree>, cx: &App) -> Intent {
        let left = self.left.take();
        Intent::Left(left.unwrap_or_else(|| tree.read(cx).stood()))
    }
}

#[cfg(test)]
mod tests;
