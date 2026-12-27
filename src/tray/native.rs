//! The status item itself, AppKit's own: an NSStatusItem whose menu is built from the snapshot's
//! items, updated in place while their shape holds and rebuilt when it moves; a pick goes out as
//! its id, and so does the menu opening.

use super::{Item, Pick, Row, Snapshot};
use futures::channel::mpsc::UnboundedSender;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBitmapImageRep, NSCellImagePosition,
    NSControlStateValueOff, NSControlStateValueOn, NSDeviceRGBColorSpace, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSMenuItemBadge, NSStatusBar, NSStatusItem,
};
use objc2_foundation::{MainThreadMarker, NSSize, NSString};
use std::cell::RefCell;

const ICON_SIDE: isize = 128;

pub(super) struct Ivars {
    send: UnboundedSender<String>,
    ids: RefCell<Vec<String>>,
}

declare_class!(
    struct Target;

    unsafe impl ClassType for Target {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "DucktapeStatusTarget";
    }

    impl DeclaredClass for Target {
        type Ivars = Ivars;
    }

    unsafe impl Target {
        #[method(picked:)]
        fn picked(&self, item: &NSMenuItem) {
            self.send(unsafe { item.tag() });
        }
    }

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        #[method(menuWillOpen:)]
        fn menu_will_open(&self, _: &NSMenu) {
            let _ = self.ivars().send.unbounded_send(Pick::Opening.id());
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, send: UnboundedSender<String>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(Ivars {
            send,
            ids: RefCell::default(),
        });
        unsafe { msg_send_id![super(this), init] }
    }

    fn send(&self, tag: isize) {
        let id = usize::try_from(tag)
            .ok()
            .and_then(|tag| self.ivars().ids.borrow().get(tag).cloned());
        if let Some(id) = id {
            let _ = self.ivars().send.unbounded_send(id);
        }
    }

    fn tag(&self, id: String) -> isize {
        let mut ids = self.ivars().ids.borrow_mut();
        ids.push(id);
        isize::try_from(ids.len() - 1).unwrap_or(-1)
    }
}

enum Built {
    Item(Retained<NSMenuItem>),
    Menu(Retained<NSMenuItem>, Vec<Built>),
    Fixed,
}

fn sonoma() -> bool {
    AnyClass::get("NSMenuItemBadge").is_some()
}

fn item(title: &str, key: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc(),
            &NSString::from_str(title),
            None,
            &NSString::from_str(key),
        )
    }
}

fn words(ns: &NSMenuItem, row: &Row, mtm: MainThreadMarker) {
    let badged = sonoma();
    let title = match (row.trailing.is_empty(), badged) {
        (false, false) => format!("{}  {}", row.label, row.trailing),
        _ => row.label.to_string(),
    };
    unsafe {
        ns.setTitle(&NSString::from_str(&title));
        if badged {
            let badge = (!row.trailing.is_empty()).then(|| {
                NSMenuItemBadge::initWithString(mtm.alloc(), &NSString::from_str(&row.trailing))
            });
            ns.setBadge(badge.as_deref());
        }
        let tip = (!row.tip.is_empty()).then(|| NSString::from_str(&row.tip));
        ns.setToolTip(tip.as_deref());
        ns.setState(match row.checked {
            true => NSControlStateValueOn,
            false => NSControlStateValueOff,
        });
    }
}

fn plain(row: &Row, target: &Target, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let ns = item(&row.label, row.key, mtm);
    unsafe {
        if let Some(pick) = &row.pick {
            ns.setTarget(Some(target));
            ns.setAction(Some(sel!(picked:)));
            ns.setTag(target.tag(pick.id()));
        }
        ns.setEnabled(row.pick.is_some());
    }
    words(&ns, row, mtm);
    ns
}

fn header(title: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    match sonoma() {
        true => unsafe { NSMenuItem::sectionHeaderWithTitle(&NSString::from_str(title), mtm) },
        false => {
            let ns = item(title, "", mtm);
            unsafe { ns.setEnabled(false) };
            ns
        }
    }
}

fn build(menu: &NSMenu, items: &[Item], target: &Target, mtm: MainThreadMarker) -> Vec<Built> {
    items
        .iter()
        .map(|entry| {
            let (ns, built) = match entry {
                Item::Line => (NSMenuItem::separatorItem(mtm), Built::Fixed),
                Item::Header(title) => (header(title, mtm), Built::Fixed),
                Item::Row(row) => {
                    let ns = plain(row, target, mtm);
                    (ns.clone(), Built::Item(ns))
                }
                Item::Menu(row, items) => {
                    let ns = plain(row, target, mtm);
                    let sub = NSMenu::new(mtm);
                    unsafe { sub.setAutoenablesItems(false) };
                    let children = build(&sub, items, target, mtm);
                    ns.setSubmenu(Some(&sub));
                    unsafe { ns.setEnabled(true) };
                    (ns.clone(), Built::Menu(ns, children))
                }
            };
            menu.addItem(&ns);
            built
        })
        .collect()
}

fn same_shape(old: &[Item], new: &[Item]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|pair| match pair {
            (Item::Row(old), Item::Row(new)) => old.pick == new.pick && old.key == new.key,
            (Item::Menu(_, old), Item::Menu(_, new)) => same_shape(old, new),
            (Item::Line, Item::Line) => true,
            (Item::Header(old), Item::Header(new)) => old == new,
            _ => false,
        })
}

fn update(built: &[Built], items: &[Item], mtm: MainThreadMarker) {
    for (built, entry) in built.iter().zip(items) {
        match (built, entry) {
            (Built::Item(ns), Item::Row(row)) => words(ns, row, mtm),
            (Built::Menu(ns, children), Item::Menu(row, items)) => {
                words(ns, row, mtm);
                update(children, items, mtm);
            }
            _ => {}
        }
    }
}

fn icon(mtm: MainThreadMarker) -> Result<Retained<NSImage>, String> {
    let pixels = include_bytes!("../../assets/menu-bar.rgba");
    let bytes = usize::try_from(ICON_SIDE * ICON_SIDE * 4).unwrap_or(0);
    if pixels.len() != bytes {
        return Err("the status icon is not 128 × 128 RGBA".into());
    }
    unsafe {
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            mtm.alloc(),
            std::ptr::null_mut(),
            ICON_SIDE,
            ICON_SIDE,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            ICON_SIDE * 4,
            32,
        )
        .ok_or_else(|| "no bitmap for the status icon".to_owned())?;
        let data = rep.bitmapData();
        if data.is_null() {
            return Err("the status icon's bitmap has no data".into());
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), data, bytes);
        let image = NSImage::initWithSize(mtm.alloc(), NSSize::new(18., 18.));
        image.addRepresentation(&rep);
        image.setTemplate(true);
        Ok(image)
    }
}

pub(super) struct StatusItem {
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
    menu: Retained<NSMenu>,
    built: Vec<Built>,
    mtm: MainThreadMarker,
}

impl StatusItem {
    pub(super) fn new(send: UnboundedSender<String>) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or_else(|| "not on the main thread".to_owned())?;
        let icon = icon(mtm)?;
        let target = Target::new(mtm, send);
        let menu = NSMenu::new(mtm);
        let item = unsafe {
            menu.setAutoenablesItems(false);
            menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
            NSStatusBar::systemStatusBar().statusItemWithLength(-1.)
        };
        let button = (unsafe { item.button(mtm) })
            .ok_or_else(|| "the status item has no button".to_owned())?;
        unsafe {
            item.setMenu(Some(&menu));
            button.setImage(Some(&icon));
            button.setImagePosition(NSCellImagePosition::NSImageLeft);
        }
        Ok(Self {
            item,
            target,
            menu,
            built: Vec::new(),
            mtm,
        })
    }

    pub(super) fn sync(
        &mut self,
        previous: Option<&Snapshot>,
        next: &Snapshot,
    ) -> Result<(), String> {
        let mtm = self.mtm;
        let button = unsafe { self.item.button(mtm) }
            .ok_or_else(|| "the status item has no button".to_owned())?;
        unsafe {
            if previous.is_none_or(|old| old.connected != next.connected) {
                button.setAppearsDisabled(!next.connected);
            }
            if previous.is_none_or(|old| old.tooltip != next.tooltip) {
                button.setToolTip(Some(&NSString::from_str(&next.tooltip)));
            }
            if previous.is_none_or(|old| old.title != next.title) {
                button.setTitle(&NSString::from_str(next.title.as_deref().unwrap_or("")));
            }
        }
        match previous.filter(|old| same_shape(&old.items, &next.items)) {
            Some(_) => update(&self.built, &next.items, mtm),
            None => {
                unsafe { self.menu.removeAllItems() };
                self.target.ivars().ids.borrow_mut().clear();
                self.built = build(&self.menu, &next.items, &self.target, mtm);
            }
        }
        Ok(())
    }
}

pub(super) fn dock(shown: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let policy = match shown {
        true => NSApplicationActivationPolicy::Regular,
        false => NSApplicationActivationPolicy::Accessory,
    };
    let _ = NSApplication::sharedApplication(mtm).setActivationPolicy(policy);
}
