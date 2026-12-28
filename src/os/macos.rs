//! macOS raises banners through the user-notification centre, which
//! TERMINATES a process that has no bundle identifier — not an error a
//! caller can catch, the process dies. `cargo test`, `cargo run` and any
//! bare binary are exactly that process, so the identifier is read first.

use super::{ANSWER, DECLINE, DEFAULT};
use ducktape_host::runtime::notify::{Click, Notice, NoticeKind, OpensIn, SOUND};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability};
use objc2_app_kit::NSApplicationDidBecomeActiveNotification;
use objc2_foundation::{
    NSArray, NSBundle, NSDictionary, NSError, NSNotification, NSNotificationCenter, NSSet, NSString,
};
use objc2_user_notifications::{
    UNAlertStyle, UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent,
    UNNotification, UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDefaultActionIdentifier,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use push::Allowed;
use std::ptr::NonNull;
use std::sync::{LazyLock, Mutex, PoisonError};

/// The userInfo key a banner carries what a click opens under (its centre
/// row's id, [`UPDATES`], or a pushed notice's `duck://` link): macOS does
/// not hand `targetContentIdentifier` back in a click's response.
const ROW: &str = "row";
/// The userInfo key a banner carries its chain under: the row is that
/// chain's, and a decline goes to that chain's centre.
const CHAIN: &str = "chain";
/// The `ROW` of the host's update notice.
const UPDATES: &str = "updates";
/// A call's category, of two actions: Answer opens the row as a click
/// does; Decline takes the banner down, on this device alone (SPEC D11).
const CALL: &str = "call";

const NOTICES_PAGE: &str = "x-apple.systempreferences:com.apple.Notifications-Settings.extension";

fn bundle() -> Option<String> {
    // SAFETY: reading the main bundle's identifier is valid on any thread.
    let identifier = unsafe { NSBundle::mainBundle().bundleIdentifier() };
    identifier.map(|identifier| identifier.to_string())
}

pub(crate) fn bundled() -> bool {
    bundle().is_some()
}

static LAST_READ: Mutex<Allowed> = Mutex::new(Allowed::Yes);

type Moves = (async_channel::Sender<()>, async_channel::Receiver<()>);

static MOVED: LazyLock<Moves> = LazyLock::new(|| async_channel::bounded(1));

pub(crate) fn allowed() -> Allowed {
    *LAST_READ.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn moved_or_came_in_front() -> async_channel::Receiver<()> {
    MOVED.1.clone()
}

fn tell_moved() {
    MOVED.0.try_send(()).ok();
}

fn read_what_macos_allows() {
    let answered = block2::RcBlock::new(|settings: NonNull<UNNotificationSettings>| {
        // SAFETY: the centre's own settings, which stand for the call.
        let (status, style) = unsafe {
            let settings = settings.as_ref();
            (settings.authorizationStatus(), settings.alertStyle())
        };
        let allowed = match status {
            UNAuthorizationStatus::NotDetermined => Allowed::Unasked,
            UNAuthorizationStatus::Denied => Allowed::No,
            _ if style == UNAlertStyle::None => Allowed::No,
            _ => Allowed::Yes,
        };
        let mut last = LAST_READ.lock().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *last, allowed) != allowed {
            tell_moved();
        }
    });
    // SAFETY: as in `post`; the block is copied by the framework.
    unsafe {
        UNUserNotificationCenter::currentNotificationCenter()
            .getNotificationSettingsWithCompletionHandler(&answered);
    }
}

fn granted_once_no_other_question_stands() -> bool {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let was_never_asked = allowed() == Allowed::Unasked;
    let (said, heard) = std::sync::mpsc::channel();
    let answered = block2::RcBlock::new(move |granted: Bool, _: *mut NSError| {
        let _ = said.send(granted.as_bool());
    });
    // SAFETY: as in `post`; the block is copied by the framework.
    unsafe {
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::UNAuthorizationOptionAlert
                    | UNAuthorizationOptions::UNAuthorizationOptionSound,
                &answered,
            );
    }
    drop(answered);
    if was_never_asked {
        read_what_macos_allows();
    }
    let granted = heard.recv().unwrap_or(false);
    if was_never_asked {
        read_what_macos_allows();
    }
    granted
}

pub(crate) fn ask_or_open_the_page_of_what_they_said() {
    match (allowed(), bundle()) {
        (Allowed::Unasked, _) => {
            std::thread::spawn(granted_once_no_other_question_stands);
        }
        (_, Some(app)) => crate::shell::entities::open_page(format!("{NOTICES_PAGE}?id={app}")),
        (_, None) => {}
    }
}

fn read_again_as_the_app_comes_in_front() {
    let came = block2::RcBlock::new(|_: NonNull<NSNotification>| {
        read_what_macos_allows();
        tell_moved();
    });
    // SAFETY: called on the main thread, where AppKit posts it; the centre keeps the block and its observer.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidBecomeActiveNotification),
            None,
            None,
            &came,
        );
    }
}

declare_class!(
    /// The notification centre's delegate: a banner the host raised
    /// shows even while this app is in front (the host already decided
    /// it should), and a click on one opens the row it names.
    struct Clicks;

    unsafe impl ClassType for Clicks {
        type Super = NSObject;
        type Mutability = mutability::InteriorMutable;
        const NAME: &'static str = "DucktapeNoticeClicks";
    }

    impl DeclaredClass for Clicks {}

    unsafe impl NSObjectProtocol for Clicks {}

    unsafe impl UNUserNotificationCenterDelegate for Clicks {
        #[method(userNotificationCenter:willPresentNotification:withCompletionHandler:)]
        fn will_present(
            &self,
            _centre: &UNUserNotificationCenter,
            _notification: &UNNotification,
            shown: &block2::Block<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            shown.call((UNNotificationPresentationOptions::UNNotificationPresentationOptionBanner
                | UNNotificationPresentationOptions::UNNotificationPresentationOptionList
                | UNNotificationPresentationOptions::UNNotificationPresentationOptionSound,));
        }

        #[method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:)]
        fn did_receive(
            &self,
            _centre: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &block2::Block<dyn Fn()>,
        ) {
            // SAFETY: reads off the response the framework hands in.
            let (action, row, chain, tag) = unsafe {
                let content = response.notification().request().content();
                let info = content.userInfo();
                let key = NSString::from_str(ROW);
                // the row and its chain are only ever written as strings (`post`)
                let row = info
                    .objectForKey(AsRef::<AnyObject>::as_ref(&*key))
                    .map(|row| Retained::cast::<NSString>(row).to_string());
                let key = NSString::from_str(CHAIN);
                let chain = info
                    .objectForKey(AsRef::<AnyObject>::as_ref(&*key))
                    .map(|chain| Retained::cast::<NSString>(chain).to_string());
                (
                    response.actionIdentifier(),
                    row,
                    chain.unwrap_or_default(),
                    content.threadIdentifier().to_string(),
                )
            };
            // SAFETY: a framework constant.
            let default = &*action == unsafe { UNNotificationDefaultActionIdentifier };
            let click = row.and_then(|row| match row.as_str() {
                UPDATES => Some(Click::Updates),
                link if link.starts_with("duck://") => Some(Click::Link(link.to_owned())),
                row => row.parse::<u64>().ok().map(|row| Click::Row {
                    chain: chain.clone(),
                    row,
                    opens_in: None,
                }),
            });
            let action = match default {
                true => DEFAULT.to_owned(),
                false => action.to_string(),
            };
            if action == DECLINE {
                // the centre holding its chain's log hears it: the one in
                // hand, or that network's followed set
                withdraw(&chain, std::slice::from_ref(&tag));
                ducktape_host::runtime::notify::declined(&chain, &tag);
            } else if let Some(click) = click.and_then(|click| super::pressed(click, &action)) {
                super::clicked(click, None);
            }
            done.call(());
        }
    }
);

/// The centre holds its delegate weakly: this one is kept for the life
/// of the process. Every category a banner may name goes in with it.
fn listen(centre: &UNUserNotificationCenter) {
    static LISTENING: std::sync::Once = std::sync::Once::new();
    LISTENING.call_once(|| {
        let clicks: Retained<Clicks> =
            unsafe { msg_send_id![super(Clicks::alloc().set_ivars(())), init] };
        // SAFETY: the delegate outlives the centre's use of it (leaked).
        unsafe {
            centre.setDelegate(Some(ProtocolObject::from_ref(&*clicks)));
            buttons(centre);
        }
        std::mem::forget(clicks);
    });
}

/// The buttons a banner may have, in the language the shell speaks: a call's Answer and Decline, and
/// for another network's notice the place its own click does not open.
fn buttons(centre: &UNUserNotificationCenter) {
    let t = super::tongue();
    // SAFETY: the categories and their actions are copied by the centre.
    unsafe {
        let answer = UNNotificationAction::actionWithIdentifier_title_options(
            &NSString::from_str(ANSWER),
            &NSString::from_str(&say!(t, answer)),
            UNNotificationActionOptions::UNNotificationActionOptionForeground,
        );
        let decline = UNNotificationAction::actionWithIdentifier_title_options(
            &NSString::from_str(DECLINE),
            &NSString::from_str(&say!(t, decline)),
            UNNotificationActionOptions::UNNotificationActionOptionDestructive,
        );
        let category = |id: &str, actions: Vec<Retained<UNNotificationAction>>| {
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                &NSString::from_str(id),
                &NSArray::from_vec(actions),
                &NSArray::from_vec(Vec::<Retained<NSString>>::new()),
                UNNotificationCategoryOptions(0),
            )
        };
        let mut categories = vec![category(CALL, vec![answer, decline])];
        for place in OpensIn::ALL {
            let open = UNNotificationAction::actionWithIdentifier_title_options(
                &NSString::from_str(place.word()),
                &NSString::from_str(&place.said(t)),
                UNNotificationActionOptions::UNNotificationActionOptionForeground,
            );
            categories.push(category(place.word(), vec![open]));
        }
        let categories = NSArray::from_vec(categories);
        // `NSSet::from_vec` takes only classes whose hash cannot change
        let categories: Retained<NSSet<UNNotificationCategory>> = msg_send_id![
            NSSet::<UNNotificationCategory>::class(),
            setWithArray: &*categories
        ];
        centre.setNotificationCategories(&categories);
    }
}

/// The shell speaks another language: the banners to come have their buttons in it.
pub(super) fn speaks() {
    if bundled() {
        // SAFETY: as in `post`.
        let centre = unsafe { UNUserNotificationCenter::currentNotificationCenter() };
        buttons(&centre);
    }
}

/// The delegate and the categories in place at the host's start: the
/// centre takes categories in on its own time, so a first banner raised
/// right after them could show no button.
pub(super) fn start() {
    if bundled() {
        // SAFETY: as in `post`.
        unsafe { listen(&UNUserNotificationCenter::currentNotificationCenter()) };
        read_what_macos_allows();
        read_again_as_the_app_comes_in_front();
    }
}

pub(super) fn post(notice: &Notice, click: Option<Click>) -> bool {
    if !bundled() {
        tracing::debug!(
            target: "ducktape::app",
            reason = "no_bundle_identifier",
            "skipped a desktop notice: this process is not an app bundle"
        );
        return false;
    }
    // SAFETY: plain framework work on objects this function owns; the
    // centre is thread-safe by contract and copies what it is handed.
    let (centre, request) = unsafe {
        let centre = UNUserNotificationCenter::currentNotificationCenter();
        listen(&centre);
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notice.title));
        content.setSubtitle(&NSString::from_str(&notice.network));
        content.setBody(&NSString::from_str(&notice.body));
        if !notice.tag.is_empty() {
            content.setThreadIdentifier(&NSString::from_str(&notice.tag));
        }
        // what a click opens, and on which chain
        if let Some(click) = &click {
            let (opens, chain) = match click {
                Click::Row { chain, row, .. } => (row.to_string(), chain.as_str()),
                Click::Updates => (UPDATES.to_string(), ""),
                Click::Link(link) => (link.clone(), ""),
            };
            let row = NSDictionary::<NSString, NSString>::from_vec(
                &[&*NSString::from_str(ROW), &*NSString::from_str(CHAIN)],
                vec![NSString::from_str(&opens), NSString::from_str(chain)],
            );
            // a dictionary of strings is a property list, as userInfo holds
            content.setUserInfo(&Retained::cast::<NSDictionary>(row));
        }
        // a notice quacks (the bundle's Resources, `bundle-app-macos.sh`;
        // a name macOS does not find plays its default), a call keeps the
        // default
        let sound = match notice.kind {
            NoticeKind::Call => UNNotificationSound::defaultSound(),
            NoticeKind::Notice => UNNotificationSound::soundNamed(&NSString::from_str(SOUND)),
        };
        content.setSound(Some(&sound));
        let offered = notice.opens_in.filter(|_| click.is_some());
        let category = match (notice.kind, offered) {
            (NoticeKind::Call, _) => Some(CALL),
            (NoticeKind::Notice, Some(place)) => Some(place.word()),
            (NoticeKind::Notice, None) => None,
        };
        if let Some(category) = category {
            content.setCategoryIdentifier(&NSString::from_str(category));
        }
        // A tag REPLACES: the banner standing under it goes, and this one
        // takes its place. Not by reusing its identifier: two requests
        // under one identifier added a moment apart cancel each other in
        // the centre (a tag's second banner took both down).
        // The host's notice (the one a click opens Updates from) stands
        // under one identifier for the install instead: any process takes
        // it down or puts the next one in its place.
        // ponytail: two host notices added a moment apart would cancel
        // each other as above; one per staged release never comes close.
        let host = matches!(click, Some(Click::Updates));
        let identifier = match host {
            true => HOST_NOTICE.to_string(),
            false => ducktape_host::runtime::notify::request_id(),
        };
        if host {
            let standing = NSArray::from_vec(vec![NSString::from_str(&identifier)]);
            centre.removePendingNotificationRequestsWithIdentifiers(&standing);
            centre.removeDeliveredNotificationsWithIdentifiers(&standing);
        } else if !notice.tag.is_empty() {
            let standing = standing()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(
                    (notice.chain.clone(), notice.tag.clone()),
                    identifier.clone(),
                );
            if let Some(standing) = standing {
                let standing = NSArray::from_vec(vec![NSString::from_str(&standing)]);
                centre.removePendingNotificationRequestsWithIdentifiers(&standing);
                centre.removeDeliveredNotificationsWithIdentifiers(&standing);
            }
        }
        let request: Retained<UNNotificationRequest> =
            UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&identifier),
                &content,
                None,
            );
        (centre, request)
    };
    if !granted_once_no_other_question_stands() {
        return false;
    }
    let (said, heard) = std::sync::mpsc::channel();
    let added = block2::RcBlock::new(move |error: *mut NSError| {
        let _ = said.send(error.is_null());
    });
    // SAFETY: as above; the block is copied by the framework.
    unsafe { centre.addNotificationRequest_withCompletionHandler(&request, Some(&added)) };
    drop(added);
    heard.recv().unwrap_or(false)
}

/// The banners standing under `tags` on `chain`, taken down.
pub(super) fn withdraw(chain: &str, tags: &[String]) {
    let mut standing = standing()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let gone: Vec<String> = (tags.iter())
        .filter_map(|tag| standing.remove(&(chain.to_owned(), tag.clone())))
        .collect();
    drop(standing);
    if gone.is_empty() || !bundled() {
        return;
    }
    // SAFETY: as in `post`.
    unsafe {
        let centre = UNUserNotificationCenter::currentNotificationCenter();
        let standing = gone.iter().map(|id| NSString::from_str(id)).collect();
        let standing = NSArray::from_vec(standing);
        centre.removePendingNotificationRequestsWithIdentifiers(&standing);
        centre.removeDeliveredNotificationsWithIdentifiers(&standing);
    }
}

/// The host notice's request identifier: one for the install.
const HOST_NOTICE: &str = "ducktape-update";

/// The host's notice down, whichever process raised it.
pub(super) fn withdraw_host() {
    if !bundled() {
        return;
    }
    // SAFETY: as in `post`.
    unsafe {
        let centre = UNUserNotificationCenter::currentNotificationCenter();
        let standing = NSArray::from_vec(vec![NSString::from_str(HOST_NOTICE)]);
        centre.removePendingNotificationRequestsWithIdentifiers(&standing);
        centre.removeDeliveredNotificationsWithIdentifiers(&standing);
    }
}

/// The banner each chain's tag is standing under, by its request
/// identifier: two networks' programs may share a tag, and each stands.
type Standing = std::collections::HashMap<(String, String), String>;

fn standing() -> &'static std::sync::Mutex<Standing> {
    static STANDING: std::sync::OnceLock<std::sync::Mutex<Standing>> = std::sync::OnceLock::new();
    STANDING.get_or_init(Default::default)
}
