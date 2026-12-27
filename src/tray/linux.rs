//! The status item on Linux: a StatusNotifierItem (KDE, GNOME with its AppIndicator extension)
//! served on a thread of its own, whose menu is built from the snapshot's items as plain rows,
//! counts in brackets; a pick goes out as its id, and so does the menu opening.

use super::{Item, Pick, Row, Snapshot};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use ksni::TrayMethods as _;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, Submenu};

const ICON_SIDE: i32 = 128;

struct Menu {
    snapshot: Option<Snapshot>,
    send: UnboundedSender<String>,
    icons: [ksni::Icon; 2],
}

fn icon(pixels: &[u8]) -> ksni::Icon {
    let data = pixels
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
        .collect();
    ksni::Icon {
        width: ICON_SIDE,
        height: ICON_SIDE,
        data,
    }
}

fn words(row: &Row) -> String {
    match row.trailing.is_empty() {
        true => row.label.to_string(),
        false => format!("{} ({})", row.label, row.trailing),
    }
}

fn entries(items: &[Item]) -> Vec<MenuItem<Menu>> {
    items
        .iter()
        .map(|item| match item {
            Item::Line => MenuItem::Separator,
            Item::Header(title) => StandardItem {
                label: title.to_string(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            Item::Menu(row, items) => Submenu {
                label: words(row),
                submenu: entries(items),
                ..Default::default()
            }
            .into(),
            Item::Row(row) => {
                let id = row.pick.as_ref().map(|pick| pick.id());
                let activate = Box::new(move |menu: &mut Menu, _token: Option<String>| {
                    if let Some(id) = &id {
                        let _ = menu.send.unbounded_send(id.clone());
                    }
                });
                match row.checked {
                    true => CheckmarkItem {
                        label: words(row),
                        checked: true,
                        enabled: row.pick.is_some(),
                        activate,
                        ..Default::default()
                    }
                    .into(),
                    false => StandardItem {
                        label: words(row),
                        enabled: row.pick.is_some(),
                        activate,
                        ..Default::default()
                    }
                    .into(),
                }
            }
        })
        .collect()
}

impl ksni::Tray for Menu {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "dev.ducktape.app".into()
    }

    fn title(&self) -> String {
        "Ducktape".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let connected = self.snapshot.as_ref().is_some_and(|it| it.connected);
        vec![self.icons[usize::from(connected)].clone()]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self
                .snapshot
                .as_ref()
                .map(|it| it.tooltip.to_string())
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    fn menu_about_to_show(&mut self) {
        let _ = self.send.unbounded_send(Pick::Opening.id());
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        self.snapshot
            .as_ref()
            .map(|it| entries(&it.items))
            .unwrap_or_default()
    }
}

pub(super) struct StatusItem {
    snapshots: UnboundedSender<Snapshot>,
}

impl StatusItem {
    pub(super) fn new(send: UnboundedSender<String>) -> Self {
        let (snapshots, mut next) = unbounded::<Snapshot>();
        let menu = Menu {
            snapshot: None,
            send,
            icons: [
                icon(include_bytes!("../../assets/tray-offline.rgba")),
                icon(include_bytes!("../../assets/tray.rgba")),
            ],
        };
        std::thread::spawn(move || {
            futures::executor::block_on(async move {
                let handle = match menu.spawn().await {
                    Ok(handle) => handle,
                    Err(error) => {
                        tracing::warn!(target:"ducktape::app",reason="tray_init_failed",%error,"no StatusNotifierItem host");
                        return;
                    }
                };
                while let Some(snapshot) = next.next().await {
                    handle
                        .update(|menu: &mut Menu| menu.snapshot = Some(snapshot))
                        .await;
                }
            })
        });
        Self { snapshots }
    }

    pub(super) fn sync(&self, next: &Snapshot) {
        let _ = self.snapshots.unbounded_send(next.clone());
    }
}
