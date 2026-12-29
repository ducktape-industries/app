//! What the phone tells the view in its network's `sidebar` role: one window, whose panes are the
//! programs seated on the stack, each with the item and title its view named, and each opening of
//! one, told as the desktop tells its own (`session::slot_feed`).
use super::stack::Stack;
use ducktape_host::session::slot_feed::{self, Named};
use std::collections::BTreeMap;
use view_wire::methods::{SlotPane, SlotShowing, SlotWindow};

pub const WINDOW: u32 = 0;

#[derive(Debug, Default)]
struct Pane {
    route: String,
    named: Named,
    asked: Option<u64>,
    before: Option<Named>,
    looks: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Panes(BTreeMap<u64, Pane>);

fn said(words: &str) -> Option<String> {
    (!words.is_empty()).then(|| words.to_owned())
}

impl Panes {
    fn turning(&mut self, instance: u64) -> &mut Pane {
        let pane = self.0.entry(instance).or_default();
        if pane.before.is_none() {
            pane.before = Some(pane.named.clone());
        }
        pane
    }

    pub fn titled(&mut self, instance: u64, title: &str) {
        self.turning(instance).named.title = said(title);
    }

    pub fn shows(&mut self, instance: u64, route: &str, asked: Option<u64>) {
        let pane = self.turning(instance);
        if pane.route != route {
            pane.route = route.to_owned();
            pane.named.item = None;
        }
        pane.asked = asked;
        if asked.is_none() {
            pane.named.item = said(route);
        }
    }

    pub fn names(&mut self, instance: u64, ask: u64, item: &str) {
        let its_current_ask = (self.0.get(&instance)).is_some_and(|pane| pane.asked == Some(ask));
        if its_current_ask {
            let pane = self.turning(instance);
            pane.asked = None;
            pane.named.item = said(item);
        }
    }

    pub fn title(&self, instance: u64) -> Option<&str> {
        self.0.get(&instance)?.named.title.as_deref()
    }

    pub fn route(&self, instance: u64) -> Option<&str> {
        self.0.get(&instance).map(|pane| pane.route.as_str())
    }

    pub fn opened_by(&mut self, instance: u64, route: Option<&str>, origin: Option<u64>) {
        let pane = self.0.entry(instance).or_default();
        let shows_it = route.is_some_and(|route| {
            (pane.route == route) | (pane.named.item.as_deref() == Some(route))
        });
        pane.looks = origin.filter(|_| !shows_it);
    }

    pub fn turned(&mut self, instance: u64, program: &str) -> Option<(SlotShowing, Option<u64>)> {
        let pane = self.0.get_mut(&instance)?;
        let before = pane.before.take()?;
        let looks = &mut pane.looks;
        slot_feed::opening((WINDOW, program), before, pane.named.clone(), |_| {
            looks.take()
        })
    }

    pub fn showing(&self, program: &str, item: &str, stack: &Stack) -> Vec<u64> {
        let named = |instance: &u64| {
            let pane = self.0.get(instance);
            pane.and_then(|pane| pane.named.item.as_deref()) == Some(item)
        };
        (stack.open().iter())
            .filter(|opened| opened.program == program)
            .map(|opened| opened.instance)
            .filter(named)
            .collect()
    }

    pub fn window(&self, stack: &Stack) -> SlotWindow {
        let seated: Vec<_> = (stack.open().iter())
            .filter(|opened| opened.seated)
            .collect();
        let front = (stack.top_instance())
            .and_then(|top| seated.iter().position(|opened| opened.instance == top))
            .unwrap_or(seated.len());
        let panes = (seated.iter())
            .map(|opened| {
                let named = (self.0.get(&opened.instance)).map(|pane| pane.named.clone());
                let Named { item, title } = named.unwrap_or_default();
                SlotPane {
                    program: opened.program.to_owned(),
                    item: item.unwrap_or_default(),
                    title: title.unwrap_or_default(),
                }
            })
            .collect();
        SlotWindow {
            window: WINDOW,
            panes,
            front_pane: u32::try_from(front).unwrap_or(u32::MAX),
        }
    }

    pub fn retain(&mut self, held: impl Fn(u64) -> bool) {
        self.0.retain(|instance, _| held(*instance));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_names_its_views_item_once_it_answers_and_tells_the_opening_as_its_turn_ends() {
        let (mut panes, mut stack) = (Panes::default(), Stack::default());
        let chat = stack.push("chat");
        panes.shows(chat, "general/4", Some(9));
        panes.titled(chat, "#general");
        assert_eq!(
            panes.turned(chat, "chat"),
            None,
            "told before its item came"
        );
        assert_eq!(panes.window(&stack).panes[0].item, "");
        panes.names(chat, 8, "random");
        assert_eq!(panes.turned(chat, "chat"), None, "an older ask answered");
        panes.names(chat, 9, "general");
        let (showing, origin) = panes.turned(chat, "chat").expect("the opening");
        assert_eq!(
            (&*showing.item, &*showing.title, showing.retitled, origin),
            ("general", "#general", false, None)
        );
        let window = panes.window(&stack);
        assert_eq!((window.window, window.front_pane), (WINDOW, 0));
        assert_eq!(window.panes[0].item, "general");
        assert_eq!(panes.showing("chat", "general", &stack), [chat]);
        assert!(panes.showing("chat", "random", &stack).is_empty());
    }

    #[test]
    fn a_look_is_told_with_its_origin_once_and_the_next_opening_without() {
        let mut panes = Panes::default();
        let opens = |panes: &mut Panes, item: &str| {
            panes.shows(3, item, None);
            panes.turned(3, "chat").map(|(_, origin)| origin)
        };
        panes.opened_by(3, Some("general"), Some(5));
        assert_eq!(opens(&mut panes, "general"), Some(Some(5)));
        assert_eq!(opens(&mut panes, "random"), Some(None));
        panes.opened_by(3, Some("random"), Some(6));
        assert_eq!(opens(&mut panes, "random"), None, "it showed it already");
        assert_eq!(opens(&mut panes, "general"), Some(None), "a stale look");
    }

    #[test]
    fn at_a_root_no_pane_is_in_front() {
        let (panes, mut stack) = (Panes::default(), Stack::default());
        stack.push("chat");
        stack.pick(super::super::stack::Tab::Account, rt::time::Instant::now());
        let window = panes.window(&stack);
        assert_eq!((window.panes.len(), window.front_pane), (1, 1));
    }
}
