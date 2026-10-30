//! The status item itself: tray-icon's menu built from the snapshot's items, relabelled in place
//! while their shape holds and rebuilt when it moves; a pick goes out as its id.

use super::{Item, Snapshot};
use futures::channel::mpsc::UnboundedSender;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};

const PREFIX: &str = "ducktape-tray/";

enum Built {
    Item(MenuItem),
    Menu(Submenu, Vec<Built>),
    Line(PredefinedMenuItem),
}

impl Built {
    fn handle(&self) -> &dyn IsMenuItem {
        match self {
            Built::Item(item) => item,
            Built::Menu(menu, _) => menu,
            Built::Line(line) => line,
        }
    }
}

fn build(items: &[Item]) -> Result<Vec<Built>, String> {
    items
        .iter()
        .map(|item| {
            Ok(match item {
                Item::Row {
                    label,
                    pick: Some(pick),
                } => Built::Item(MenuItem::with_id(
                    format!("{PREFIX}{}", pick.id()),
                    label,
                    true,
                    None,
                )),
                Item::Row { label, pick: None } => Built::Item(MenuItem::new(label, false, None)),
                Item::Line => Built::Line(PredefinedMenuItem::separator()),
                Item::Menu { label, items } => {
                    let children = build(items)?;
                    let menu = Submenu::new(label, true);
                    for child in &children {
                        menu.append(child.handle())
                            .map_err(|error| error.to_string())?;
                    }
                    Built::Menu(menu, children)
                }
            })
        })
        .collect()
}

fn same_shape(old: &[Item], new: &[Item]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|pair| match pair {
            (Item::Row { pick: old, .. }, Item::Row { pick: new, .. }) => old == new,
            (Item::Line, Item::Line) => true,
            (Item::Menu { items: old, .. }, Item::Menu { items: new, .. }) => same_shape(old, new),
            _ => false,
        })
}

fn relabel(built: &[Built], old: &[Item], new: &[Item]) {
    for ((built, old), new) in built.iter().zip(old).zip(new) {
        match (built, old, new) {
            (Built::Item(row), Item::Row { label: was, .. }, Item::Row { label, .. })
                if was != label =>
            {
                row.set_text(label)
            }
            (
                Built::Menu(menu, children),
                Item::Menu {
                    label: was,
                    items: old,
                },
                Item::Menu { label, items },
            ) => {
                if was != label {
                    menu.set_text(label);
                }
                relabel(children, old, items);
            }
            _ => {}
        }
    }
}

#[allow(deprecated)]
pub(super) fn typed(title: &str, question: &str, label: &str) -> Option<String> {
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSTextField, NSView};
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
    let mtm = MainThreadMarker::new()?;
    unsafe {
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(question));
        alert.addButtonWithTitle(&NSString::from_str(label.trim_end_matches('…')));
        alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(320., 24.));
        let field = NSTextField::initWithFrame(mtm.alloc(), frame);
        let view: &NSView = &field;
        alert.setAccessoryView(Some(view));
        alert.window().setInitialFirstResponder(Some(view));
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        let sent = alert.runModal() == NSAlertFirstButtonReturn;
        let words = field.stringValue().to_string();
        (sent && !words.trim().is_empty()).then_some(words)
    }
}

pub(super) struct StatusItem {
    tray: TrayIcon,
    icons: [Icon; 2],
    built: Vec<Built>,
}

impl StatusItem {
    pub(super) fn new(send: UnboundedSender<String>) -> Result<Self, String> {
        if unsafe { libc::pthread_main_np() } == 0 {
            return Err("not on the main thread".into());
        }
        let pixels: [&[u8]; 2] = [
            include_bytes!("../../assets/tray-offline.rgba"),
            include_bytes!("../../assets/tray.rgba"),
        ];
        let mut icons = pixels
            .into_iter()
            .map(|bytes| Icon::from_rgba(bytes.to_vec(), 128, 128));
        let icons = [
            icons.next().unwrap().map_err(|error| error.to_string())?,
            icons.next().unwrap().map_err(|error| error.to_string())?,
        ];
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some(id) = event.id.as_ref().strip_prefix(PREFIX) {
                let _ = send.unbounded_send(id.to_owned());
            }
        }));
        let tray = TrayIconBuilder::new()
            .with_id("ducktape")
            .with_icon(icons[0].clone())
            .with_icon_as_template(false)
            .with_menu_on_left_click(true)
            .with_menu(Box::new(Menu::new()))
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            tray,
            icons,
            built: Vec::new(),
        })
    }

    pub(super) fn sync(
        &mut self,
        previous: Option<&Snapshot>,
        next: &Snapshot,
    ) -> Result<(), String> {
        if previous.is_none_or(|old| old.connected != next.connected) {
            self.tray
                .set_icon(Some(self.icons[usize::from(next.connected)].clone()))
                .map_err(|error| error.to_string())?;
        }
        if previous.is_none_or(|old| old.tooltip != next.tooltip) {
            self.tray
                .set_tooltip(Some(&next.tooltip))
                .map_err(|error| error.to_string())?;
        }
        if previous.is_none_or(|old| old.title != next.title) {
            self.tray.set_title(next.title.as_deref());
        }
        if let Some(old) = previous.filter(|old| same_shape(&old.items, &next.items)) {
            relabel(&self.built, &old.items, &next.items);
            return Ok(());
        }
        let built = build(&next.items)?;
        let menu = Menu::new();
        for row in &built {
            menu.append(row.handle())
                .map_err(|error| error.to_string())?;
        }
        self.tray.set_menu(Some(Box::new(menu)));
        self.built = built;
        Ok(())
    }
}
