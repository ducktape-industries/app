//! The kernel contract: what every view may ask of the app, with no per-program code on this
//! side of the wire. Each kind of `methods::ALL` is answered here or in this directory, and
//! `tests::the_routed_kinds_are_exactly_the_methods` holds the arms to that list.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use super::{Intent, Topic, View, wire};
use crate::backend::{self, RpcClient, refused};
use wire::methods::{self, Capability, Method as _, refusal};

fn host_fault(error: impl std::fmt::Display) -> wire::Error {
    wire::Error::new(refusal::HOST_FAULT, error.to_string())
}

fn malformed(error: impl std::fmt::Display) -> wire::Error {
    wire::Error::new(refusal::MALFORMED_REQUEST, error.to_string())
}

/// One answer to a view: the bytes it asked for, or the refusal that names
/// why not. Every method in this file hands back exactly this.
pub(super) type Answer = Result<Vec<u8>, wire::Error>;

// The kinds this host answers (`host.methods`): every method but those its
// build or its platform has none of, the ones `answer` hands back as
// unknown (`return false`) where they are.
const NOT_HOSTED_YET: [&str; 1] = [methods::NotifyNeeds::KIND];

fn unhosted(kind: &str) -> bool {
    NOT_HOSTED_YET.contains(&kind) || methods::RETIRED.contains(&kind)
}

fn seated_account(props: &Option<Vec<u8>>) -> Option<u64> {
    props
        .as_deref()
        .and_then(|props| wire::methods::decode::<wire::methods::Session>(props).ok())
        .and_then(|session| session.account)
}

const CATCHES: bool = cfg!(feature = "catch");

fn hosted(floats: bool, fanned: bool, slotted: bool) -> Vec<String> {
    let floating = ["host.float", "host.unfloat", "host.placement"];
    let recipients = ["recipient.list", "recipient.call"];
    let captures = [
        "camera.devices",
        "microphone.devices",
        "microphone.chime",
        "sound.play",
    ];
    let sockets = ["socket.open", "socket.send"];
    let voices = [
        "voice.open",
        "voice.answer",
        "voice.seal",
        "voice.accept",
        "voice.send",
        "voice.mute",
        "voice.output",
        "voice.farewell",
    ];
    let rooms = ["voice.lend", "voice.join"];
    let device_shared = ["store.turn", "notify.opening", "notify.opened"];
    methods::ALL
        .iter()
        .filter(|kind| floats || !floating.contains(kind))
        .filter(|kind| fanned || !recipients.contains(kind))
        .filter(|kind| cfg!(feature = "av") || !captures.contains(kind))
        .filter(|kind| cfg!(feature = "sockets") || !sockets.contains(kind))
        .filter(|kind| cfg!(feature = "call") || !voices.contains(kind))
        .filter(|kind| {
            cfg!(all(feature = "call", not(feature = "browser"))) || !rooms.contains(kind)
        })
        .filter(|kind| super::store::SHARED_ACROSS_INSTANCES || !device_shared.contains(kind))
        .filter(|kind| !unhosted(kind))
        .filter(|kind| slotted || !kind.starts_with("slot."))
        .filter(|kind| CATCHES || **kind != methods::LinkCatch::KIND)
        .map(|kind| (*kind).to_owned())
        .collect()
}

pub(super) mod describe;
pub(super) mod live;
mod node;
mod perf;
mod random;
mod session;
#[cfg(feature = "sockets")]
pub(super) mod socket;
#[cfg(feature = "call")]
#[cfg_attr(feature = "browser", path = "kernel/voice_page.rs")]
pub(super) mod voice;
#[cfg(feature = "call")]
mod voice_items;
#[cfg(all(feature = "call", not(feature = "browser")))]
mod voice_room;
#[cfg(feature = "call")]
mod voice_seal;
pub use node::{Answered, Sent, artifact, send_landed};
pub use node::{Heights, Writes, heights, writes};
pub(super) use node::{Reads, WriteQueue, spawn_reads};
pub mod act;
pub mod acts;
pub mod create;
mod framing;
mod handed;
mod items;
mod lists;
mod reads;
mod replies;
pub(super) mod screen;
pub mod slot;

#[cfg(test)]
pub(super) use node::hold_for_test;
pub(super) use node::{
    Carried, Joints, NodeTask, carried, reconnected, spawn_host_subscription, spawn_reply,
};
use node::{
    blob_get, blob_manifest, blob_section, block, blocks, changes, facts, heads, invite, link_read,
    network, query, spawn_asked, spawn_put, spawn_submit, status, tx, txs, watch,
};
#[cfg(feature = "ui")]
pub(super) use node::{
    reaches_node, spawn_event, spawn_keep, spawn_picture_copy, spawn_preview, spawn_save,
};
pub(super) use replies::Replies;
use replies::{Claim, InFlight};

/// Whether the app is in front of the person: a phone's lifecycle moves it
/// (`set_in_front`), a desktop's app always is. Behind another app no view
/// holds a socket or a poll of the node.
fn front() -> &'static tokio::sync::watch::Sender<bool> {
    static FRONT: OnceLock<tokio::sync::watch::Sender<bool>> = OnceLock::new();
    FRONT.get_or_init(|| tokio::sync::watch::channel(true).0)
}

/// The app went behind another (`false`) or came in front again.
pub fn set_in_front(in_front: bool) {
    front().send_if_modified(|front| std::mem::replace(front, in_front) != in_front);
}

/// Whether the app is in front, as a view's tasks read it.
pub(super) fn in_front() -> tokio::sync::watch::Receiver<bool> {
    front().subscribe()
}

fn debug_mode() -> &'static tokio::sync::watch::Sender<bool> {
    static DEBUG: OnceLock<tokio::sync::watch::Sender<bool>> = OnceLock::new();
    DEBUG.get_or_init(|| tokio::sync::watch::channel(crate::backend::load_debug()).0)
}

pub fn set_debug(on: bool) {
    debug_mode().send_if_modified(|was| std::mem::replace(was, on) != on);
}

pub(super) fn debug() -> tokio::sync::watch::Receiver<bool> {
    debug_mode().subscribe()
}

#[cfg(test)]
pub(super) use rt::task::handle;

/// Jobs under one name run one after another, in the order they were
/// queued, each on the blocking pool (an OS call or a file): a view's
/// banners (`notify`, under its program), so a later banner under a tag
/// never lands before the one it replaces, a view's store file (`store`, under its
/// path), so a `get` reads the `set` before it, and the notification log
/// (under its path). One task per name on [`handle`] runs them; [`drain`]
/// waits on every one of them as the app quits.
pub(super) fn in_order(name: &str, job: impl FnOnce() + Send + 'static) {
    let mut queues = queues();
    let queue = queues.entry(name.to_owned()).or_insert_with(|| {
        let (queue, mut jobs) = tokio::sync::mpsc::unbounded_channel::<Job>();
        drop(rt::task::spawn(async move {
            while let Some(job) = jobs.recv().await {
                let _ = rt::task::blocking(job).await;
            }
        }));
        queue
    });
    let _ = queue.send(Box::new(job));
}

/// Done once every job queued so far under every [`in_order`] name has
/// run: one more job behind each queue's last, and they run in order. The
/// app's quit waits on it (`runtime::quitting`), so a `set` a view was
/// answered, or a log the centre handed over, is on disk before the
/// process ends.
pub(super) fn drain() -> impl Future<Output = ()> {
    let ran: Vec<_> = queues()
        .values()
        .map(|queue| {
            let (tell, told) = tokio::sync::oneshot::channel::<()>();
            let _ = queue.send(Box::new(move || {
                let _ = tell.send(());
            }));
            told
        })
        .collect();
    async move {
        for told in ran {
            let _ = told.await;
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;
type Queues = HashMap<String, tokio::sync::mpsc::UnboundedSender<Job>>;

/// [`in_order`]'s queues by name.
fn queues() -> std::sync::MutexGuard<'static, Queues> {
    static QUEUES: OnceLock<Mutex<Queues>> = OnceLock::new();
    QUEUES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Routes one kernel request; `false` when the kind is not the kernel's.
pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
    props: &Option<Vec<u8>>,
) -> bool {
    let answered_by_its_module = super::clipboard::answer(view, capability, operation, id, payload)
        || super::code::answer(view, capability, operation, id, payload)
        || super::picker::answer(view, capability, operation, id, payload)
        || super::notify::answer(view, capability, operation, id, payload)
        || super::store::answer(view, capability, operation, id, payload, props)
        || super::secret::answer(view, capability, operation, id, payload, props)
        || super::keys::answer(view, capability, operation, id, payload, props);
    if answered_by_its_module {
        return true;
    }
    match (capability, operation) {
        // a notifier that runs for one account (every pane's view, the app's own) knows neither
        (Capability::Recipient, "list" | "call") if view.fanout.is_none() => return false,
        (Capability::Recipient, "list") => super::notifier::list_recipients(view, id, payload),
        (Capability::Recipient, "call") => super::notifier::call_for_recipient(view, id, payload),
        (Capability::Host, "visible") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "visibility subscription takes no payload",
                );
                return true;
            }
            let visible = methods::encode(&view.visible);
            view.subscribe(Topic::Visible, id, Some(visible));
        }
        // a host with no window to float a pane into (a phone's) knows
        // none of the three
        (Capability::Host, "float" | "unfloat" | "placement") if !view.floats => return false,
        (Capability::Host, "debug") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "debug subscription takes no payload",
                );
                return true;
            }
            let on = *view.debug_mode.borrow_and_update();
            view.subscribe(Topic::Debug, id, Some(methods::encode(&on)));
        }
        (Capability::Perf, "views") => match methods::PerfViews::decode_request(payload) {
            Ok(ask) => node::spawn_reply(view, id, async move {
                Ok(methods::PerfViews::encode_reply(&perf::page(&ask)))
            }),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Perf, "record") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "record subscription takes no payload",
                );
                return true;
            }
            view.record_holds.push((id, crate::perf::watch()));
            view.stream_item(id, methods::encode(&true));
        }
        (Capability::Notify, "needs") => return false,
        (Capability::Key, "mls") => return false,
        (Capability::Key, "mls_turn") => return false,
        (Capability::Notify, "answered") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "answered subscription takes no payload",
                );
                return true;
            }
            view.subscribe(Topic::Answered, id, None);
            view.sync_answer();
        }
        (Capability::Key, "sign") => key_sign(view, id, payload),
        (Capability::Host, "methods") => {
            let hosted = methods::Hosted {
                level: wire::WIRE_LEVEL,
                kinds: hosted(view.floats, view.fanout.is_some(), slot::seated(view)),
            };
            view.reply(id, Ok(methods::HostMethods::encode_reply(&hosted)));
        }
        (Capability::Host, "placement") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "placement subscription takes no payload",
                );
                return true;
            }
            let placement = methods::encode(&view.placement);
            view.subscribe(Topic::Placement, id, Some(placement));
        }
        // a window above every other app's: only at the person's press or
        // key (a view on a clock never raises one), taken by the ask. The
        // reply is what the platform allows; `host.placement` follows with
        // what it did
        (Capability::Host, "float") => match methods::decode::<methods::Float>(payload) {
            Ok(float) if floatable(&float) => {
                if !view.take_activation() {
                    view.refuse(
                        id,
                        refusal::NEEDS_GESTURE,
                        "`host.float` needs a press or key",
                    );
                    return true;
                }
                view.intents.push(Intent::Float(float));
                let placement = methods::Placement {
                    floating: true,
                    on_top: float.on_top && view.keeps_above,
                };
                view.reply(id, Ok(methods::encode(&placement)));
            }
            Ok(_) => view.refuse(
                id,
                refusal::MALFORMED_REQUEST,
                "`host.float` names a size of at least its minimum, at least 1",
            ),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        // it only takes a window away: no press needed
        (Capability::Host, "unfloat") => match methods::decode::<()>(payload) {
            Ok(()) => {
                view.intents.push(Intent::Unfloat);
                view.reply(id, Ok(Vec::new()));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        // the route the view shows, and the routes its program's views
        // show on screen (`screen`)
        (Capability::Host, "showing") => match methods::decode::<String>(payload) {
            Ok(route) => {
                view.intents.push(Intent::Showing(route.clone()));
                view.showing = Some(route);
                view.screen_moved();
                view.reply(id, Ok(methods::encode(&())));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "screen") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "screen subscription takes no payload",
                );
                return true;
            }
            screen::follow(view, id);
        }
        (Capability::Host, "navigate") => match methods::decode::<methods::Navigation>(payload) {
            Ok(step) => {
                let back = step == methods::Navigation::Back;
                let refused = back && !view.take_activation();
                if refused {
                    view.refuse(id, refusal::NEEDS_GESTURE, "Back needs a press or key");
                    return true;
                }
                view.intents.push(Intent::Navigate(step));
                view.reply(id, Ok(Vec::new()));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "return") => {
            if !payload.is_empty() {
                view.refuse(id, refusal::MALFORMED_REQUEST, "return takes no payload");
                return true;
            }
            view.subscribe(Topic::Return, id, None);
            view.sync_route();
        }
        (Capability::Host, "route") => {
            if !payload.is_empty() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "route subscription takes no payload",
                );
                return true;
            }
            view.subscribe(Topic::Route, id, None);
            view.sync_route();
        }
        (Capability::Program, "query") => {
            if node::enveloped(view, id, payload).is_some() {
                spawn_asked(view, id, payload, query, "host_call.program.query")
            }
        }
        (Capability::Chain, "status") => {
            spawn_asked(view, id, payload, status, "host_call.chain.status")
        }
        (Capability::Chain, "network") => {
            spawn_asked(view, id, payload, network, "host_call.chain.network")
        }
        (Capability::Chain, "blocks") => {
            spawn_asked(view, id, payload, blocks, "host_call.chain.blocks")
        }
        (Capability::Chain, "block") => {
            spawn_asked(view, id, payload, block, "host_call.chain.block")
        }
        (Capability::Chain, "tx") => spawn_asked(view, id, payload, tx, "host_call.chain.tx"),
        (Capability::Chain, "traffic") => {
            spawn_asked(view, id, payload, node::traffic, "host_call.chain.traffic")
        }
        (Capability::Chain, "storage") => {
            spawn_asked(view, id, payload, node::storage, "host_call.chain.storage")
        }
        (Capability::Chain, "catalog") => {
            spawn_asked(view, id, payload, node::catalog, "host_call.chain.catalog")
        }
        (Capability::Chain, "slow_blocks") => spawn_asked(
            view,
            id,
            payload,
            node::slow_blocks,
            "host_call.chain.slow_blocks",
        ),
        (Capability::Chain, "facts") => {
            spawn_asked(view, id, payload, facts, "host_call.chain.facts")
        }
        (Capability::Chain, "txs") => spawn_asked(view, id, payload, txs, "host_call.chain.txs"),
        // the node's key signs an invite: only a role's own view asks
        // for one (a view no vote reviewed could hand it to its program)
        (Capability::Invite, "create") => {
            if !super::consent::bound(view.program, view.connection.on.roster().roles().as_ref()) {
                view.refuse(
                    id,
                    refusal::UNDECLARED_CAPABILITY,
                    "`invite.create` is a role's own view's: this view's program is bound to no role",
                );
                return true;
            }
            spawn_asked(view, id, payload, invite, "host_call.invite.create")
        }
        // a device invite carries the node's access info: a role's own view's, as `create`
        (Capability::Invite, "device") => {
            if !super::consent::bound(view.program, view.connection.on.roster().roles().as_ref()) {
                view.refuse(
                    id,
                    refusal::UNDECLARED_CAPABILITY,
                    "`invite.device` is a role's own view's: this view's program is bound to no role",
                );
                return true;
            }
            spawn_asked(
                view,
                id,
                payload,
                node::device_invite,
                "host_call.invite.device",
            )
        }
        // a write: to any program, after the person's native yes where
        // the op removes or suspends a key or an agent, or is a view no
        // vote reviewed writing to a role (`consent::needed`)
        (Capability::Op, "submit") => {
            let Some(call) = node::enveloped(view, id, payload) else {
                return true;
            };
            let own = seated_account(props);
            let roles = view.connection.on.roster().roles();
            let allowed = view.allowed.holds(&call.target);
            match super::consent::needed(
                view.program,
                roles.as_ref(),
                &call.target,
                &call.body,
                own,
            ) {
                None => spawn_submit(view, id, payload),
                Some(_) if allowed => spawn_submit(view, id, payload),
                Some(words) => node::spawn_consented(view, id, payload, call, words),
            }
        }
        (Capability::Op, "bulk") => node::spawn_bulk(view, id, payload, seated_account(props)),
        (Capability::Op, "allow") => node::allow(view, id, payload, seated_account(props)),
        (Capability::Op, "held") => node::held(view, id, payload),
        // blobs put in the person's name, with no card: the host builds
        // the blobs-role op itself from the bytes the view hands it
        // (`node::put`), so a view can only ask it to keep bytes, never
        // craft a blobs op (a `Receipt`). The card's reason, a view
        // crafting an op to a role's program (`consent::needed`), does not
        // arise.
        (Capability::Op, "put") => spawn_put(view, id, payload),
        (Capability::Op, "catalog_put") => spawn_asked(
            view,
            id,
            payload,
            node::catalog_put,
            "host_call.op.catalog_put",
        ),
        (Capability::Blob, "get") => spawn_asked(view, id, payload, blob_get, "host_call.blob.get"),
        (Capability::Link, "read") => {
            spawn_asked(view, id, payload, link_read, "host_call.link.read")
        }
        (Capability::Blob, "manifest") => {
            spawn_asked(view, id, payload, blob_manifest, "host_call.blob.manifest")
        }
        (Capability::Blob, "section") => {
            spawn_asked(view, id, payload, blob_section, "host_call.blob.section")
        }
        (Capability::Program, "describe") => spawn_asked(
            view,
            id,
            payload,
            describe::describe,
            "host_call.program.describe",
        ),
        (Capability::Program, "changes") => changes(view, id, payload),
        (Capability::Program, "watch") => watch(view, id, payload),
        (Capability::Chain, "heads") => heads(view, id, payload),
        (Capability::Link, "open") => {
            let opened = opened_by(std::mem::take(&mut view.held));
            open_link(view, id, payload, methods::LinkOpen::KIND, opened)
        }
        (Capability::Link, "pane") => open_link(
            view,
            id,
            payload,
            methods::LinkPane::KIND,
            Intent::OpenPaneInFront,
        ),
        (Capability::Link, "press") => press_link(view, id, payload),
        #[cfg(feature = "catch")]
        (Capability::Link, "catch") => catch_link(view, id, payload),
        (Capability::Link, "open_from") => open_link_from(view, id, payload),
        (Capability::Link, "shows") => link_shows(view, id, payload),
        (Capability::Link, "window") => open_link(
            view,
            id,
            payload,
            methods::LinkWindow::KIND,
            Intent::OpenWindow,
        ),
        // one of the host's own places, as a link: only the person's press
        // or key brings one up. The reader's account is shown only where
        // there is one (`roster::props`), a refused camera's or
        // microphone's system settings only where this host has that page
        // (`render/av.rs`); a place this host does not know does not decode
        (Capability::Host, "show") => {
            match methods::decode::<methods::Place>(payload) {
                Ok(methods::Place::Account | methods::Place::AddDevice)
                    if props
                        .as_deref()
                        .and_then(|props| methods::decode::<methods::Session>(props).ok())
                        .and_then(|session| session.account)
                        .is_none() =>
                {
                    view.refuse(
                        id,
                        refusal::UNKNOWN_REQUEST,
                        "there is no reader's account to show",
                    )
                }
                Ok(
                    place @ (methods::Place::CameraSettings | methods::Place::MicrophoneSettings),
                ) if !settings_page(place) => view.refuse(
                    id,
                    refusal::UNKNOWN_REQUEST,
                    "this host has no settings page for the device",
                ),
                Ok(place) => {
                    if !view.take_activation() {
                        view.refuse(
                            id,
                            refusal::NEEDS_GESTURE,
                            "`host.show` needs a press or key",
                        );
                        return true;
                    }
                    view.intents.push(Intent::Show(place));
                    view.reply(id, Ok(Vec::new()));
                }
                Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
            }
        }
        // the cameras, microphones and speakers (`render/av.rs`), listed
        // on a blocking thread and answered when they are. A build without
        // av captures nothing: it has none of the three (`_ => return
        // false`, an unknown request)
        #[cfg(feature = "av")]
        (Capability::Camera, "devices") => {
            node::spawn_reply(view, id, crate::render::av::cameras())
        }
        #[cfg(feature = "av")]
        (Capability::Microphone, "devices") => {
            node::spawn_reply(view, id, crate::render::av::microphones())
        }
        // the speaker test: a sound, so only at the person's press or key
        // (a view on a clock never chimes), answered once it has sounded
        #[cfg(feature = "av")]
        (Capability::Microphone, "chime") => match methods::decode::<Option<String>>(payload) {
            Ok(output) => {
                if !view.take_activation() {
                    view.refuse(
                        id,
                        refusal::NEEDS_GESTURE,
                        "`microphone.chime` needs a press or key",
                    );
                    return true;
                }
                node::spawn_reply(view, id, crate::render::av::chime(output));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        #[cfg(feature = "av")]
        (Capability::Sound, "play") => match methods::decode::<methods::SaveFile>(payload) {
            Ok(_) if !view.take_activation() => view.refuse(
                id,
                refusal::NEEDS_GESTURE,
                "`sound.play` needs a press or key",
            ),
            Ok(sound) => node::spawn_sound(view, id, sound),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "network_mark") => {
            let picture = match methods::decode::<Option<[u8; 32]>>(payload) {
                Ok(picture) => picture,
                Err(error) => {
                    view.refuse(id, refusal::MALFORMED_REQUEST, error);
                    return true;
                }
            };
            let provider = view.connection.on.roster().mark_provider();
            if provider != Some(view.program) {
                view.refuse(
                    id,
                    refusal::UNDECLARED_CAPABILITY,
                    "Only the network’s profile role can supply its mark.",
                );
                return true;
            }
            view.intents.push(Intent::NetworkMark {
                connection: view.connection.rev,
                picture,
            });
            view.reply(id, Ok(Vec::new()));
        }
        (Capability::Host, "badge") => match methods::decode::<i64>(payload).ok() {
            Some(count) => {
                view.intents.push(Intent::Badge(count));
                view.reply(id, Ok(Vec::new()));
            }
            None => view.refuse(
                id,
                refusal::MALFORMED_REQUEST,
                "`host.badge` carries no count",
            ),
        },
        (Capability::Host, "items") => items::follow(view, id, payload),
        (Capability::Host, "item") => items::answered(view, id, payload),
        (Capability::Host, "framed") => framing::follow(view, id, payload),
        (Capability::Host, "framing") => framing::follow_framing(view, id, payload),
        (Capability::Host, "frame_ask") => framing::ask(view, id, payload),
        (Capability::Host, "frame_tell") => framing::tell(view, id, payload),
        (Capability::Host, "frame_answer") => framing::answered(view, id, payload),
        (Capability::Host, "create_asks") => create::follow_asks(view, id, payload),
        (Capability::Host, "created") => create::answered(view, id, payload),
        (Capability::Host, "act_asks") => act::follow_asks(view, id, payload),
        (Capability::Host, "acted") => act::answered(view, id, payload),
        (Capability::Host, "acts") => acts::offer_acts(view, id, payload),
        (Capability::Host, "act_runs") => acts::follow_runs(view, id, payload),
        (Capability::Host, "act_ran") => acts::answered(view, id, payload),
        (Capability::Host, "read_parts") => reads::parts(view, id, payload),
        (Capability::Host, "start_read_display") => reads::start(view, id, payload),
        (Capability::Host, "read_places") => reads::follow(view, id, payload),
        (Capability::Host, "notice_counts") => reads::count(view, id, payload),
        (Capability::Host, "shown") => reads::told(view, id, payload),
        (Capability::Slot, _) if !slot::seated(view) => return false,
        (Capability::Slot, "windows") => slot::follow_windows(view, id),
        (Capability::Slot, "rail") => slot::follow_rail(view, id),
        (Capability::Slot, "doorless") => slot::follow_doorless(view, id),
        (Capability::Slot, "unread") => slot::follow_unread(view, id),
        (Capability::Slot, "oldest_unread") => reads::oldest(view, id, payload),
        (Capability::Slot, "findable") => slot::set_findable(view, id, payload),
        (Capability::Slot, "trails") => slot::set_trails(view, id, payload),
        (Capability::Slot, "listed") => lists::follow_listed::<lists::Flat>(view, id),
        (Capability::Slot, "list") => lists::list::<lists::Flat>(view, id, payload),
        (Capability::Slot, "folder_listed") => lists::follow_listed::<lists::Levels>(view, id),
        (Capability::Slot, "folder_list") => lists::list::<lists::Levels>(view, id, payload),
        (Capability::Slot, "titled") => lists::follow_listed::<lists::Titled>(view, id),
        (Capability::Slot, "titles") => lists::list::<lists::Titled>(view, id, payload),
        (Capability::Slot, "endings") => lists::list::<lists::Ending>(view, id, payload),
        (Capability::Slot, "itemed") => lists::follow_listed::<lists::Itemed>(view, id),
        (Capability::Slot, "items_of") => lists::list::<lists::Itemed>(view, id, payload),
        (Capability::Slot, "opened") => slot::follow_opened(view, id),
        (Capability::Slot, "showing") => slot::follow_showing(view, id),
        (Capability::Slot, "showing_from") => slot::follow_showing_from(view, id),
        (Capability::Slot, "close") => slot::close(view, id, payload),
        (Capability::Slot, "creatables") => create::follow_creatables(view, id),
        (Capability::Slot, "create") => create::create(view, id, payload),
        (Capability::Slot, "actables") => act::follow_actables(view, id),
        (Capability::Slot, "act") => act::act(view, id, payload),
        (Capability::Notify, "lists") => lists::follow_asks::<lists::Flat>(view, id, payload),
        (Capability::Notify, "list") => lists::answered::<lists::Flat>(view, id, payload),
        (Capability::Notify, "folder_lists") => {
            lists::follow_asks::<lists::Levels>(view, id, payload)
        }
        (Capability::Notify, "folder_list") => lists::answered::<lists::Levels>(view, id, payload),
        (Capability::Notify, "titles") => lists::follow_asks::<lists::Titled>(view, id, payload),
        (Capability::Notify, "title") => lists::answered::<lists::Titled>(view, id, payload),
        (Capability::Notify, "endings") => lists::follow_asks::<lists::Ending>(view, id, payload),
        (Capability::Notify, "ended") => lists::answered::<lists::Ending>(view, id, payload),
        (Capability::Notify, "items_of") => lists::follow_asks::<lists::Itemed>(view, id, payload),
        (Capability::Notify, "item_of") => lists::answered::<lists::Itemed>(view, id, payload),
        (Capability::Host, "title") => match methods::decode::<String>(payload) {
            Ok(title) => {
                view.intents.push(Intent::Title(shown_title(&title)));
                view.reply(id, Ok(Vec::new()));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Clock, "ticks") => match tick_period(payload) {
            Some(period) => view.clocks.push(Clock {
                id,
                period,
                due: rt::time::Instant::now() + period,
            }),
            None => view.refuse(
                id,
                refusal::MALFORMED_REQUEST,
                "`clock.ticks` names no period",
            ),
        },
        // tracks through the connected node, off consensus (`live.rs`)
        (Capability::Live, "publish") => live::publish(view, id, payload),
        (Capability::Live, "send") => live::send(view, id, payload),
        (Capability::Live, "subscribe") => live::subscribe(view, id, payload),
        (Capability::Live, "tracks") => live::tracks(view, id, payload),
        // a room's session through the connected node (`session.rs`)
        (Capability::Session, "watch") => session::watch(view, id, payload, props),
        (Capability::Session, "send") => session::send(view, id, payload),
        (Capability::Lane, "call") => match node::own_lane(view.program, payload) {
            Ok(()) => spawn_asked(view, id, payload, node::lane_call, "host_call.lane.call"),
            Err(why) => view.refuse(id, refusal::MALFORMED_REQUEST, why),
        },
        #[cfg(feature = "sockets")]
        (Capability::Socket, "open") => socket::open(view, id, payload),
        #[cfg(feature = "sockets")]
        (Capability::Socket, "send") => socket::send(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "open") => voice::open(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "answer") => voice::answer(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "send") => voice::send(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "mute") => voice::mute(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "output") => voice::output(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "seal") => voice::seal(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "accept") => voice::accept(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "farewell") => voice::farewell(view, id, payload),
        #[cfg(all(feature = "call", not(feature = "browser")))]
        (Capability::Voice, "lend") => voice_room::lend(view, id, payload),
        #[cfg(all(feature = "call", not(feature = "browser")))]
        (Capability::Voice, "join") => voice_room::join(view, id, payload),
        (Capability::Text, "measure") => measure_text(view, id, payload),
        (Capability::Host, "random") => random::random(view, id, payload),
        (Capability::Host, "id") => {
            let prefix = methods::decode::<String>(payload).unwrap_or_default();
            let prefix = prefix.trim();
            let named =
                !prefix.is_empty() && prefix.bytes().all(|byte| byte.is_ascii_alphanumeric());
            match named {
                true => view.reply(
                    id,
                    Ok(methods::encode(&noded_client::ids::fresh_id(prefix))),
                ),
                false => view.refuse(id, refusal::MALFORMED_REQUEST, "`host.id` names no prefix"),
            }
        }
        _ => return false,
    }
    true
}

fn key_sign(view: &mut View, id: u64, payload: &[u8]) {
    let signing = match methods::decode::<methods::Signing>(payload) {
        Ok(signing) => signing,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !view.take_activation() {
        return view.refuse(
            id,
            refusal::NEEDS_GESTURE,
            "`key.sign` needs a press or key",
        );
    }
    let Some(seat) = (view.connection.seat.clone()).filter(backend::NetworkSeat::seated) else {
        return view.refuse(
            id,
            refusal::SESSION_LOCKED,
            "this device's key is locked; unlock it first",
        );
    };
    let statement =
        ::program::view_sign::statement(view.program, &signing.purpose, &signing.message);
    node::spawn_reply(view, id, async move {
        let key = seat.seated_key().await?;
        let namespace = ::program::view_sign::VIEW_SIGN.as_bytes();
        let proof = seat
            .seats()
            .seated_sign(&key, namespace, &statement)
            .await?;
        Ok(methods::KeySign::encode_reply(&proof))
    });
}

/// A `host.title` as the window shows it, one line of the view's own text
/// ([`plain`] chars), no space at either end.
pub fn shown_title(title: &str) -> String {
    let title: String = title.chars().filter(plain).collect();
    title.trim().to_owned()
}

/// The host's own words as the wire carries them: one line of [`plain`]
/// chars, at most 200 bytes.
#[cfg(feature = "av")]
pub fn wire_line(words: &str) -> String {
    let mut line = shown_title(words);
    while line.len() > 200 {
        line.pop();
    }
    line.trim_end().to_owned()
}

/// Whether the host shows a char of a view's text as it is, on one line: no
/// control character, no bidi embedding, override or isolate (each
/// reorders what follows it), no line or paragraph separator. Direction
/// marks and joiners stay: an RTL name or an emoji needs them.
pub fn plain(c: &char) -> bool {
    !(c.is_control()
        || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// Whether a `host.float` names a size a window can have: each side at
/// least its minimum, the minimum at least 1. The shell fits it to the
/// display it opens on.
fn floatable(float: &methods::Float) -> bool {
    (1..=float.width).contains(&float.min_width) && (1..=float.height).contains(&float.min_height)
}

fn opened_by(held: super::Holding) -> fn(String) -> Intent {
    match (held.secondary, held.shift) {
        (false, _) => Intent::OpenLink,
        (true, false) => Intent::OpenPaneBehind,
        (true, true) => Intent::OpenPaneInFront,
    }
}

fn open_link(
    view: &mut View,
    id: u64,
    payload: &[u8],
    kind: &'static str,
    opened: fn(String) -> Intent,
) {
    let link = match methods::decode::<String>(payload) {
        Ok(link) => link,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !openable(&link) {
        let refused = format!("`{kind}` opens a duck:// or https:// link");
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
    }
    if !view.take_activation() {
        let refused = format!("`{kind}` needs a press or key");
        return view.refuse(id, refusal::NEEDS_GESTURE, refused);
    }
    view.intents.push(opened(link));
    view.reply(id, Ok(Vec::new()));
}

fn open_link_from(view: &mut View, id: u64, payload: &[u8]) {
    let held = std::mem::take(&mut view.held);
    let from = match methods::LinkOpenFrom::decode_request(payload) {
        Ok(from) => from,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let kind = methods::LinkOpenFrom::KIND;
    if !openable(&from.link) {
        let refused = format!("`{kind}` opens a duck:// or https:// link");
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
    }
    if !view.take_activation() {
        let refused = format!("`{kind}` needs a press or key");
        return view.refuse(id, refusal::NEEDS_GESTURE, refused);
    }
    let intent = match held.secondary {
        false => Intent::OpenLinkFrom(from.link, from.origin),
        true => opened_by(held)(from.link),
    };
    view.intents.push(intent);
    view.reply(id, Ok(Vec::new()));
}

#[cfg(feature = "catch")]
fn catch_link(view: &mut View, id: u64, payload: &[u8]) {
    let kind = methods::LinkCatch::KIND;
    let ask = match methods::LinkCatch::decode_request(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !ask.url.starts_with("https://") {
        let refused = format!("`{kind}` opens an https:// page");
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
    }
    if !view.take_activation() {
        let refused = format!("`{kind}` needs a press or key");
        return view.refuse(id, refusal::NEEDS_GESTURE, refused);
    }
    let (catching, caught) = match crate::browser::catch(&ask.back) {
        Ok(caught) => caught,
        Err(crate::browser::Refused::NotLoopback) => {
            let refused =
                format!("`{kind}` catches http://127.0.0.1:<port> or http://localhost:<port>");
            return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
        }
        Err(crate::browser::Refused::Held(error)) => {
            return view.refuse(id, refusal::HOST_FAULT, error);
        }
        Err(crate::browser::Refused::Unavailable) => {
            let refused = format!("`{kind}` is not served by this host");
            return view.refuse(id, refusal::UNKNOWN_REQUEST, refused);
        }
    };
    let port = catching.port();
    view.catches.retain(|held| held.port() != port);
    view.catches.push(catching);
    view.intents.push(Intent::OpenLink(ask.url));
    node::spawn_reply(view, id, async move {
        let returned = caught.await;
        let returned = returned.map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))?;
        Ok(methods::LinkCatch::encode_reply(&returned))
    });
}

fn press_link(view: &mut View, id: u64, payload: &[u8]) {
    let link = match methods::decode::<String>(payload) {
        Ok(link) => link,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !openable(&link) {
        let refused = "`link.press` presses a duck:// or https:// link";
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused.to_owned());
    }
    if !view.take_activation() {
        let refused = "`link.press` needs a press or key";
        return view.refuse(id, refusal::NEEDS_GESTURE, refused.to_owned());
    }
    let held = std::mem::take(&mut view.held);
    let pressed = match held.secondary {
        true => {
            view.intents.push(opened_by(held)(link));
            methods::Pressed::Opened
        }
        false => methods::Pressed::Preview { at: held.at },
    };
    view.reply(id, Ok(methods::encode(&pressed)));
}

fn link_shows(view: &mut View, id: u64, payload: &[u8]) {
    match methods::LinkShows::decode_request(payload) {
        Ok(links) => view.intents.push(Intent::LinkShows(id, links)),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

impl View {
    pub(crate) fn link_shows_answered(&mut self, id: u64, shows: Vec<Option<methods::Shows>>) {
        self.reply(id, Ok(methods::LinkShows::encode_reply(&shows)));
    }
}

fn measure_text(view: &mut View, id: u64, payload: &[u8]) {
    match methods::MeasureText::decode_request(payload) {
        Ok(runs) => view.intents.push(Intent::MeasureText(id, runs)),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

impl View {
    pub(crate) fn text_measured(&mut self, id: u64, sizes: Vec<methods::TextSize>) {
        self.reply(id, Ok(methods::MeasureText::encode_reply(&sizes)));
    }

    pub(crate) fn text_unmeasured(&mut self, id: u64) {
        let why = "this view's pane is in no window, so no face measures its text";
        self.refuse(id, refusal::HOST_FAULT, why);
    }
}

/// Whether `link.open` may open `link`: `duck://` or `https://` with
/// something after it.
fn openable(link: &str) -> bool {
    ["duck://", "https://"].iter().any(|scheme| {
        link.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    })
}

pub use rt::process::local_offset;

/// Unix second `seconds` as its UTC day: `27 Sep 2026`.
pub fn day(seconds: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (year, month, day) = civil(seconds);
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}

/// Unix second `seconds` as its UTC year, month and day (Howard Hinnant's algorithm).
pub fn civil(seconds: u64) -> (i64, i64, i64) {
    let z = (seconds / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The reader's UTC offset in minutes now, as `Event::Offset` carries it
/// (`View::sync_offset`), from the OS's local time.
pub(super) fn offset_minutes() -> i32 {
    (local_offset(super::notify::wall()) / 60) as i32
}

pub(super) struct Clock {
    pub(super) id: u64,
    period: std::time::Duration,
    due: rt::time::Instant,
}

/// A `clock.ticks` payload: the period in milliseconds, more than none. A
/// period shorter than a frame ticks once a redraw ([`ticked`]).
fn tick_period(payload: &[u8]) -> Option<std::time::Duration> {
    let millis = methods::decode::<i64>(payload).ok()?;
    let named = millis > 0;
    named.then(|| std::time::Duration::from_millis(millis as u64))
}

/// Every clock item due at `now`, and the deadline re-armed for each. The
/// instant is an argument so the rule is decided, not timed: the widget
/// hands it `Instant::now()`, a test hands it the deadline it chose.
pub(super) fn ticked(clocks: &mut [Clock], now: rt::time::Instant) -> Vec<wire::Event> {
    let mut items = Vec::new();
    for clock in clocks.iter_mut() {
        if clock.due > now {
            continue;
        }
        // ONE ITEM PER REDRAW, however far behind: a window that was not
        // drawn for a minute owes the view one tick, not four thousand.
        clock.due = now + clock.period;
        items.push(wire::Event::Response {
            id: clock.id,
            result: Ok(Vec::new()),
            done: false,
        });
    }
    items
}

/// When the nearest clock item comes due, for the redraw the widget asks
/// the shell to schedule.
pub(super) fn next_tick(clocks: &[Clock]) -> Option<rt::time::Instant> {
    clocks.iter().map(|clock| clock.due).min()
}

#[cfg(test)]
pub(super) mod tests;

/// Whether this host has a settings page for `place`'s device
/// (`render::av`): a host with no screen has none.
fn settings_page(place: methods::Place) -> bool {
    #[cfg(feature = "ui")]
    return crate::render::av::settings_page(place).is_some();
    #[cfg(not(feature = "ui"))]
    {
        let _ = place;
        false
    }
}
