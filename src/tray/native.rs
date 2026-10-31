//! The status item itself, AppKit's own: an NSStatusItem whose menu is built from the snapshot's
//! items, updated in place while their shape holds and rebuilt when it moves; a pick goes out as
//! its id, with the words typed in a field.

use super::{Item, Row, Snapshot};
use futures::channel::mpsc::UnboundedSender;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObject};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id, mutability, sel};
use objc2_app_kit::{
    NSBitmapImageRep, NSCellImagePosition, NSColor, NSControlStateValueOff, NSControlStateValueOn,
    NSDeviceRGBColorSpace, NSFont, NSImage, NSMenu, NSMenuItem, NSMenuItemBadge, NSStatusBar,
    NSStatusItem, NSSwitch, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;

const WIDTH: f64 = 300.;
const ICON_SIDE: isize = 128;

pub(super) struct Ivars {
    send: UnboundedSender<(String, String)>,
    ids: RefCell<Vec<String>>,
    menu: RefCell<Option<Retained<NSMenu>>>,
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
            self.send(unsafe { item.tag() }, String::new());
        }

        #[method(switched:)]
        fn switched(&self, switch: &NSSwitch) {
            let id = match unsafe { switch.state() } == NSControlStateValueOn {
                true => "pause/resume",
                false => "pause/always",
            };
            let _ = self.ivars().send.unbounded_send((id.to_owned(), String::new()));
        }

        #[method(answered:)]
        fn answered(&self, field: &NSTextField) {
            let words = unsafe { field.stringValue() }.to_string();
            if words.trim().is_empty() {
                return;
            }
            self.send(unsafe { field.tag() }, words);
            if let Some(menu) = self.ivars().menu.borrow().as_ref() {
                unsafe { menu.cancelTracking() };
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker, send: UnboundedSender<(String, String)>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(Ivars {
            send,
            ids: RefCell::default(),
            menu: RefCell::default(),
        });
        unsafe { msg_send_id![super(this), init] }
    }

    fn send(&self, tag: isize, words: String) {
        let id = usize::try_from(tag)
            .ok()
            .and_then(|tag| self.ivars().ids.borrow().get(tag).cloned());
        if let Some(id) = id {
            let _ = self.ivars().send.unbounded_send((id, words));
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
    Switch(Retained<NSTextField>, Retained<NSSwitch>),
    Fixed,
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn sonoma() -> bool {
    AnyClass::get("NSMenuItemBadge").is_some()
}

fn subtitles() -> bool {
    NSMenuItem::class().responds_to(sel!(setSubtitle:))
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
    let (subtitled, badged) = (subtitles(), sonoma());
    let mut title = row.label.clone();
    if !row.detail.is_empty() && !subtitled {
        title = format!("{title} — {}", row.detail);
    }
    if !row.trailing.is_empty() && !badged {
        title = format!("{title}  {}", row.trailing);
    }
    unsafe {
        ns.setTitle(&NSString::from_str(&title));
        if subtitled {
            let detail = (!row.detail.is_empty()).then(|| NSString::from_str(&row.detail));
            let _: () = msg_send![ns, setSubtitle: detail.as_deref()];
        }
        if badged {
            let badge = (!row.trailing.is_empty()).then(|| {
                NSMenuItemBadge::initWithString(mtm.alloc(), &NSString::from_str(&row.trailing))
            });
            ns.setBadge(badge.as_deref());
        }
        let image = match row.symbol.is_empty() {
            true => None,
            false => NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(row.symbol),
                None,
            ),
        };
        ns.setImage(image.as_deref());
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

fn switch_row(
    label: &str,
    detail: &str,
    on: bool,
    target: &Target,
    mtm: MainThreadMarker,
) -> (Retained<NSMenuItem>, Built) {
    unsafe {
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., WIDTH, 44.));
        let title = NSTextField::labelWithString(&NSString::from_str(label), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(13.)));
        title.setFrame(rect(14., 22., WIDTH - 80., 18.));
        let said = NSTextField::labelWithString(&NSString::from_str(detail), mtm);
        said.setFont(Some(&NSFont::systemFontOfSize(11.)));
        said.setTextColor(Some(&NSColor::secondaryLabelColor()));
        said.setFrame(rect(14., 5., WIDTH - 80., 16.));
        let switch = NSSwitch::initWithFrame(mtm.alloc(), rect(WIDTH - 56., 11., 42., 22.));
        switch.setState(match on {
            true => NSControlStateValueOn,
            false => NSControlStateValueOff,
        });
        switch.setTarget(Some(target));
        switch.setAction(Some(sel!(switched:)));
        view.addSubview(&title);
        view.addSubview(&said);
        view.addSubview(&switch);
        let ns = item(label, "", mtm);
        ns.setView(Some(&view));
        (ns, Built::Switch(said, switch))
    }
}

fn field_row(
    placeholder: &str,
    tag: isize,
    target: &Target,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    unsafe {
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., WIDTH, 30.));
        let field = NSTextField::initWithFrame(mtm.alloc(), rect(14., 4., WIDTH - 28., 22.));
        field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
        field.setTarget(Some(target));
        field.setAction(Some(sel!(answered:)));
        field.setTag(tag);
        view.addSubview(&field);
        let ns = item(placeholder, "", mtm);
        ns.setView(Some(&view));
        ns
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
                Item::Switch { label, detail, on } => switch_row(label, detail, *on, target, mtm),
                Item::Field { placeholder, pick } => (
                    field_row(placeholder, target.tag(pick.id()), target, mtm),
                    Built::Fixed,
                ),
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
            (Item::Switch { .. }, Item::Switch { .. }) | (Item::Line, Item::Line) => true,
            (Item::Header(old), Item::Header(new)) => old == new,
            (Item::Field { pick: old, .. }, Item::Field { pick: new, .. }) => old == new,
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
            (Built::Switch(said, switch), Item::Switch { detail, on, .. }) => unsafe {
                said.setStringValue(&NSString::from_str(detail));
                switch.setState(match on {
                    true => NSControlStateValueOn,
                    false => NSControlStateValueOff,
                });
            },
            _ => {}
        }
    }
}

fn icon(pixels: &[u8], mtm: MainThreadMarker) -> Result<Retained<NSImage>, String> {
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
        Ok(image)
    }
}

pub(super) struct StatusItem {
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
    menu: Retained<NSMenu>,
    icons: [Retained<NSImage>; 2],
    built: Vec<Built>,
    mtm: MainThreadMarker,
}

impl StatusItem {
    pub(super) fn new(send: UnboundedSender<(String, String)>) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or_else(|| "not on the main thread".to_owned())?;
        let icons = [
            icon(include_bytes!("../../assets/tray-offline.rgba"), mtm)?,
            icon(include_bytes!("../../assets/tray.rgba"), mtm)?,
        ];
        let target = Target::new(mtm, send);
        let menu = NSMenu::new(mtm);
        let item = unsafe {
            menu.setAutoenablesItems(false);
            NSStatusBar::systemStatusBar().statusItemWithLength(-1.)
        };
        unsafe { item.setMenu(Some(&menu)) };
        *target.ivars().menu.borrow_mut() = Some(menu.clone());
        Ok(Self {
            item,
            target,
            menu,
            icons,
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
                button.setImage(Some(&self.icons[usize::from(next.connected)]));
                button.setImagePosition(NSCellImagePosition::NSImageLeft);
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
