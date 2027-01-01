//! The kernel contract: what every view may ask of the app, with no per-program code on this
//! side of the wire. Each kind of `methods::ALL` is answered here or in this directory, and
//! `tests::the_routed_kinds_are_exactly_the_methods` holds the arms to that list.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use futures::future::LocalBoxFuture;

use super::{Intent, Props, Topic, View, wire};
use crate::backend::{self, RpcClient, refused};
use ducktape_locale::{Phrase, Tongue, Words};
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

pub(super) fn done() -> Answer {
    Ok(wire::encode(&()))
}

fn seated_account(props: &Option<Props>) -> Option<u64> {
    props.as_ref()?.session().account
}

mod away;
pub(super) mod describe;
pub(super) mod languages;
pub(super) mod live;
mod node;
mod perf;
mod random;
mod session;
#[cfg(feature = "call")]
#[cfg_attr(feature = "browser", path = "kernel/voice_page.rs")]
pub(super) mod voice;
#[cfg(feature = "call")]
mod voice_items;
#[cfg(all(feature = "call", not(feature = "browser")))]
mod voice_room;
#[cfg(feature = "call")]
mod voice_seal;
mod worn;
#[cfg(feature = "ui")]
pub(super) use node::built_from;
pub use node::{Sent, artifact, send_landed};
pub use node::{StandingAnswer, Writes, standing_answer, writes};
pub(super) use node::{WriteQueue, clear_kept};
pub mod acts;
mod cards;
mod confirming;
pub mod create;
mod framing;
mod handed;
mod hosted;
mod items;
mod labels;
mod lists;
pub mod pages;
pub(super) mod reads;
mod replies;
mod seen;
pub mod slot;

use hosted::hosted;
pub(super) use node::{
    Carried, Farewell, Joints, NodeTask, any_awaited, any_unanswered, awaited,
    awaited_beside_writes, carried, farewells, farewells_under_way, joins_no_follow_from_before,
    reads_here, reconnected, say_kept, spawn_host_subscription, spawn_read_here, spawn_reply,
    spawn_turn,
};
#[cfg(test)]
pub(super) use node::{
    asked_at_length_for_test, asked_for_test, follows_for_test, hold_for_test, read_here_for_test,
    writes_for_test,
};
use node::{
    blob_get, blob_manifest, blob_section, block, blocks, changes, facts, heads, link_read, query,
    spawn_asked, spawn_put, spawn_submit, status, tx, txs, unseal, watch,
};
#[cfg(feature = "ui")]
pub(super) use node::{
    reaches_node, spawn_event, spawn_keep, spawn_picture_copy, spawn_preview, spawn_save,
    spawn_shrink,
};
use replies::{Claim, InFlight};
pub(super) use replies::{Replies, is_an_answer};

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

pub(super) fn in_order(name: &str, job: impl FnOnce() + Send + 'static) {
    in_turn(name, move || {
        job();
        std::future::ready(())
    });
}

/// [`in_order`] for a job that waits on the device: the next one starts once it has ended.
pub(super) fn in_turn<F: Future<Output = ()> + 'static>(
    name: &str,
    job: impl FnOnce() -> F + Send + 'static,
) {
    let mut queues = queues();
    let queue = queues.entry(name.to_owned()).or_insert_with(|| {
        let (queue, mut jobs) = tokio::sync::mpsc::unbounded_channel::<Job>();
        drop(rt::task::spawn(async move {
            while let Some(job) = jobs.recv().await {
                let _ = rt::task::blocking_on(job).await;
            }
        }));
        queue
    });
    let _ = queue.send(Box::new(move || Box::pin(job())));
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
                Box::pin(std::future::ready(()))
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

type Job = Box<dyn FnOnce() -> LocalBoxFuture<'static, ()> + Send>;
type Queues = HashMap<String, tokio::sync::mpsc::UnboundedSender<Job>>;

/// [`in_order`]'s queues by name.
fn queues() -> std::sync::MutexGuard<'static, Queues> {
    static QUEUES: OnceLock<Mutex<Queues>> = OnceLock::new();
    QUEUES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) enum PaneUse {
    Independent,
    AtHandoff,
    UntilClose,
}

pub(super) fn pane_use(capability: Capability, operation: &str) -> PaneUse {
    match (capability, operation) {
        (Capability::Host, "share_text") => PaneUse::AtHandoff,
        (Capability::File, "pick")
        | (Capability::Slot, "create")
        | (Capability::Host, "card")
        | (Capability::Link, "catch")
        | (Capability::Sound, "play")
        | (Capability::Microphone, "chime")
        | (Capability::Live, "publish" | "subscribe" | "tracks")
        | (Capability::Session, "watch")
        | (Capability::Voice, "open" | "join" | "lend") => PaneUse::UntilClose,
        _ => PaneUse::Independent,
    }
}

pub(super) fn is_connected(view: &mut View, id: u64) -> bool {
    node::connected(view, id).is_some()
}

/// Whether the program `view` is of fills one of the network's offices.
fn is_of_an_office(view: &View) -> bool {
    let offices = view.connection.on.roster().offices();
    super::consent::is_in_office(view.program, offices.as_ref())
}

/// Routes one kernel request; `false` when the kind is not the kernel's.
pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
    props: &Option<Props>,
) -> bool {
    let answered_by_its_module = super::clipboard::answer(view, capability, operation, id, payload)
        || super::code::answer(view, capability, operation, id, payload)
        || super::picker::answer(view, capability, operation, id, payload)
        || super::notify::answer(view, capability, operation, id, payload)
        || super::store::answer(view, capability, operation, id, payload, props)
        || super::secret::answer(view, capability, operation, id, payload, props)
        || super::keys::answer(view, capability, operation, id, payload, props)
        || super::answers::answer(view, capability, operation, id, payload);
    if answered_by_its_module {
        return true;
    }
    match (capability, operation) {
        (Capability::Host, "visible") => {
            if wire::decode_asked::<()>(payload).is_err() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "visibility subscription takes no payload",
                );
                return true;
            }
            let visible = wire::encode(&view.visible);
            view.subscribe(Topic::Visible, id, Some(visible));
        }
        (Capability::Host, "before") => match methods::HostBefore::decode_request(payload) {
            Ok(()) => {
                let before = methods::HostBefore::encode_reply(&view.before);
                view.subscribe(Topic::Before, id, Some(before));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "over_all") => match methods::WatchOverAll::decode_request(payload) {
            Ok(()) => {
                let over_all = methods::WatchOverAll::encode_reply(&view.over_all);
                view.subscribe(Topic::OverAll, id, Some(over_all));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        // a host with no window to float a pane into (a phone's) knows
        // none of the three
        (Capability::Host, "float" | "unfloat" | "placement") if !view.floats => return false,
        (Capability::Host, "debug") => {
            if wire::decode_asked::<()>(payload).is_err() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "debug subscription takes no payload",
                );
                return true;
            }
            let on = *view.debug_mode.borrow_and_update();
            view.subscribe(Topic::Debug, id, Some(wire::encode(&on)));
        }
        (Capability::Host, "felt") => match methods::HostFelt::decode_request(payload) {
            Ok(haptic) => {
                let is_felt = methods::HostFelt::encode_reply(&view.haptics.feels(haptic));
                view.subscribe(Topic::Felt(haptic), id, Some(is_felt));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Perf, "views") => match methods::PerfViews::decode_request(payload) {
            Ok(ask) => {
                let own = perf::page(view, &ask);
                view.reply(id, Ok(methods::PerfViews::encode_reply(&own)));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Perf, "record") => {
            if wire::decode_asked::<()>(payload).is_err() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "record subscription takes no payload",
                );
                return true;
            }
            view.record_holds.push((id, crate::perf::watch()));
            view.stream_item(id, wire::encode(&true));
        }
        (Capability::Key, "mls") => return false,
        (Capability::Key, "mls_turn") => return false,
        (Capability::Key, "sign") => key_sign(view, id, payload),
        (Capability::Key, "keep") => node::keep_device(view, id, payload, seated_account(props)),
        (Capability::Device, "sign") => {
            node::sign_for_program(view, id, payload, seated_account(props));
        }
        (Capability::Host, "methods") => {
            let hosted = methods::Hosted {
                level: wire::WIRE_LEVEL,
                kinds: hosted(hosted::Standing::of(view)),
            };
            view.reply(id, Ok(methods::HostMethods::encode_reply(&hosted)));
        }
        (Capability::Host, "placement") => {
            if wire::decode_asked::<()>(payload).is_err() {
                view.refuse(
                    id,
                    refusal::MALFORMED_REQUEST,
                    "placement subscription takes no payload",
                );
                return true;
            }
            let placement = wire::encode(&view.placement);
            view.subscribe(Topic::Placement, id, Some(placement));
        }
        // a window above every other app's: only at the person's press or
        // key (a view on a clock never raises one), taken by the ask. The
        // reply is what the platform allows; `host.placement` follows with
        // what it did
        (Capability::Host, "float") => match wire::decode_asked::<methods::Float>(payload) {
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
                view.reply(id, Ok(wire::encode(&placement)));
            }
            Ok(_) => view.refuse(
                id,
                refusal::MALFORMED_REQUEST,
                "`host.float` names a size of at least its minimum, at least 1",
            ),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        // it only takes a window away: no press needed
        (Capability::Host, "unfloat") => match wire::decode_asked::<()>(payload) {
            Ok(()) => {
                view.intents.push(Intent::Unfloat);
                view.done(id);
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "showing") => match wire::decode_asked::<String>(payload) {
            Ok(route) => {
                view.intents.push(Intent::Showing(route.clone()));
                view.showing = Some(route);
                view.done(id);
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "navigate") => {
            match wire::decode_asked::<methods::Navigation>(payload) {
                Ok(step) => {
                    let needs_a_press =
                        matches!(step, methods::Navigation::Back | methods::Navigation::Done);
                    let refused = needs_a_press && !view.take_activation();
                    if refused {
                        view.refuse(
                            id,
                            refusal::NEEDS_GESTURE,
                            "Back or Done needs a press or key",
                        );
                        return true;
                    }
                    view.intents.push(Intent::Navigate(step));
                    view.done(id);
                }
                Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
            }
        }
        (Capability::Host, "return") => {
            if wire::decode_asked::<()>(payload).is_err() {
                view.refuse(id, refusal::MALFORMED_REQUEST, "return takes no payload");
                return true;
            }
            view.subscribe(Topic::Return, id, None);
            view.sync_route();
        }
        (Capability::Host, "route") => {
            if wire::decode_asked::<()>(payload).is_err() {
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
            if let Some(call) = node::enveloped(view, id, payload) {
                let ask = wire::encode(&call);
                spawn_asked(view, id, &ask, query, "host_call.program.query")
            }
        }
        (Capability::Chain, "status") => {
            spawn_asked(view, id, payload, status, "host_call.chain.status")
        }
        (Capability::Chain, "ask") => {
            spawn_asked(view, id, payload, node::told, "host_call.chain.ask")
        }
        (Capability::Chain, "blocks") => {
            spawn_asked(view, id, payload, blocks, "host_call.chain.blocks")
        }
        (Capability::Chain, "block") => {
            spawn_asked(view, id, payload, block, "host_call.chain.block")
        }
        (Capability::Chain, "tx") => spawn_asked(view, id, payload, tx, "host_call.chain.tx"),
        (Capability::Chain, "door") => match methods::ChainDoor::decode_request(payload) {
            Ok(methods::HaloAt::Node) => {
                spawn_asked(view, id, payload, node::door, "host_call.chain.door")
            }
            Ok(methods::HaloAt::Computer) => {
                let here = props.as_ref().and_then(Props::halo);
                view.reply(id, Ok(methods::ChainDoor::encode_reply(&here)));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Chain, "facts") => {
            spawn_asked(view, id, payload, facts, "host_call.chain.facts")
        }
        (Capability::Chain, "txs") => spawn_asked(view, id, payload, txs, "host_call.chain.txs"),
        (Capability::Invite, "create") => {
            if !is_of_an_office(view) {
                view.refuse(
                    id,
                    refusal::UNDECLARED_CAPABILITY,
                    "`invite.create` is for the view of a program in an office: this view's program is in none",
                );
                return true;
            }
            node::spawn_invite(view, id, payload)
        }
        // a device invite carries the node's access info: an office's own view's, as `create`
        (Capability::Invite, "device") => {
            if !is_of_an_office(view) {
                view.refuse(
                    id,
                    refusal::UNDECLARED_CAPABILITY,
                    "`invite.device` is for the view of a program in an office: this view's program is in none",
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
        // a write: to any program, after the person's native yes where the
        // program says the op takes something away, or a view no vote
        // reviewed writes to an office (`consent`)
        (Capability::Op, "submit") => {
            let Some(call) = node::enveloped(view, id, payload) else {
                return true;
            };
            spawn_submit(view, id, call, seated_account(props));
        }
        (Capability::Op, "bulk") => node::spawn_bulk(view, id, payload, seated_account(props)),
        (Capability::Op, "submit_each") => {
            node::spawn_each(view, id, payload, seated_account(props));
        }
        (Capability::Op, "guard") => node::make_guard(view, id, payload, seated_account(props)),
        (Capability::Host, "guard") => {
            node::follow_guard(view, id, payload, seated_account(props));
        }
        (Capability::Op, "allow") => node::allow(view, id, payload),
        (Capability::Op, "held") => node::held(view, id, payload),
        (Capability::Op, "out") => node::out(view, id, payload),
        (Capability::Op, "farewell") => {
            node::leave_farewell(view, id, payload, seated_account(props))
        }
        // blobs put in the person's name, with no card: the host builds
        // the blobs-role op itself from the bytes the view hands it
        // (`node::put`), so a view can only ask it to keep bytes, never
        // craft a blobs op (a `Receipt`). The card's reason, a view
        // crafting an op to an office (`consent`), does not
        // arise.
        (Capability::Op, "put") => spawn_put(view, id, payload),
        (Capability::Blob, "get") => spawn_asked(view, id, payload, blob_get, "host_call.blob.get"),
        (Capability::Blob, "unseal") => unseal(view, id, payload),
        (Capability::Link, "read") => {
            spawn_asked(view, id, payload, link_read, "host_call.link.read")
        }
        (Capability::Blob, "manifest") => {
            spawn_asked(view, id, payload, blob_manifest, "host_call.blob.manifest")
        }
        (Capability::Blob, "section") => {
            spawn_asked(view, id, payload, blob_section, "host_call.blob.section")
        }
        (Capability::Program, "describe") => describe::answer(view, id, payload),
        (Capability::Program, "changes") => changes(view, id, payload),
        (Capability::Program, "watch") => watch(view, id, payload),
        (Capability::Chain, "heads") => heads(view, id, payload),
        (Capability::Link, "visit") => visit_link(view, id, payload),
        (Capability::Link, "press") => press_link(view, id, payload),
        #[cfg(feature = "catch")]
        (Capability::Link, "catch") => catch_link(view, id, payload),
        #[cfg(feature = "page-reader")]
        (Capability::Link, "page") => read_page(view, id, payload),
        (Capability::Host, "show") => {
            match wire::decode_asked::<methods::Place>(payload) {
                Ok(methods::Place::AddDevice) if seated_account(props).is_none() => view.refuse(
                    id,
                    refusal::UNKNOWN_REQUEST,
                    "there is no reader's account to add a device to",
                ),
                Ok(
                    place @ (methods::Place::CameraSettings | methods::Place::MicrophoneSettings),
                ) if !settings_page(&place) => view.refuse(
                    id,
                    refusal::UNKNOWN_REQUEST,
                    "this host has no settings page for the device",
                ),
                Ok(methods::Place::Page(key)) if !pages::has(&key) => view.refuse(
                    id,
                    refusal::UNKNOWN_REQUEST,
                    "this host has no page under that key",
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
                    view.done(id);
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
            node::spawn_reply(view, id, crate::render::av::cameras(view.tongue()))
        }
        #[cfg(feature = "av")]
        (Capability::Microphone, "devices") => {
            node::spawn_reply(view, id, crate::render::av::microphones(view.tongue()))
        }
        // the speaker test: a sound, so only at the person's press or key
        // (a view on a clock never chimes), answered once it has sounded
        #[cfg(feature = "av")]
        (Capability::Microphone, "chime") => match wire::decode_asked::<Option<String>>(payload) {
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
        (Capability::Sound, "play") => match wire::decode_asked::<methods::SaveFile>(payload) {
            Ok(_) if !view.take_activation() => view.refuse(
                id,
                refusal::NEEDS_GESTURE,
                "`sound.play` needs a press or key",
            ),
            Ok(sound) => node::spawn_sound(view, id, sound),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "network_away") => return away::follow(view, id, payload),
        (Capability::Host, "network_mark") => return worn::mark(view, id, payload),
        (Capability::Host, "network_words") => return worn::words(view, id, payload),
        (Capability::Host, "words_wanted") => return worn::words_wanted(view, id, payload),
        (Capability::Host, "badge") => match wire::decode_asked::<i64>(payload).ok() {
            Some(count) => {
                view.intents.push(Intent::Badge(count));
                view.done(id);
            }
            None => view.refuse(
                id,
                refusal::MALFORMED_REQUEST,
                "`host.badge` carries no count",
            ),
        },
        (Capability::Host, "share_text") => {
            let Some(share) = crate::contract::os().share_text() else {
                return false;
            };
            match methods::ShareText::decode_request(payload) {
                Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
                Ok(_) if !view.take_activation() => view.refuse(
                    id,
                    refusal::NEEDS_GESTURE,
                    "`host.share_text` needs a press or key",
                ),
                Ok(text) => {
                    share(&text);
                    view.done(id);
                }
            }
        }
        (Capability::Host, "card") => return cards::raise(view, id, payload),
        (Capability::Host, "card_lower") => return cards::lower(view, id, payload),
        (Capability::Host, "cards") => return cards::follow(view, id, payload),
        (Capability::Host, "haptic") => match methods::HostHaptic::decode_request(payload) {
            Ok(haptic) => {
                if view.visible {
                    view.intents.push(Intent::Haptic(haptic));
                }
                view.reply(id, Ok(Vec::new()));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "items") => items::follow(view, id, payload),
        (Capability::Host, "item") => items::answered(view, id, payload),
        (Capability::Host, "framing") => framing::follow_framing(view, id, payload),
        (Capability::Host, "frame_ask") => framing::ask(view, id, payload),
        (Capability::Host, "frame_tell") => framing::tell(view, id, payload),
        (Capability::Host, "frame_answer") => framing::answered(view, id, payload),
        (Capability::Host, "create_asks") => create::follow_asks(view, id, payload),
        (Capability::Host, "created") => create::answered(view, id, payload),
        (Capability::Host, "acts") => acts::offer_acts(view, id, payload),
        (Capability::Host, "act_runs") => acts::follow_runs(view, id, payload),
        (Capability::Host, "act_ran") => acts::answered(view, id, payload),
        (Capability::Host, "read_parts") => reads::parts(view, id, payload),
        (Capability::Host, "start_read_display") => reads::start(view, id, payload),
        (Capability::Host, "read_places") => reads::follow(view, id, payload),
        (Capability::Host, "notice_counts") => reads::count(view, id, payload),
        (Capability::Host, "shown") => reads::told(view, id, payload),
        (Capability::Host, "reads_owed") => reads::owed(view, id, payload),
        (Capability::Host, "reads_taken") => reads::taken(view, id, payload),
        (Capability::Host, "reads_told") => reads::tell(view, id, payload),
        (Capability::Spotlight, "found") => match wire::decode_asked::<()>(payload) {
            Ok(()) => view.follow_spotlight(id),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Spotlight, "ask") => match wire::decode_asked::<()>(payload) {
            Ok(()) => view.follow_spotlight_ask(id),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Host, "pages") => pages::follow(view, id, payload),
        (Capability::Host, "locale") => match methods::HostLocale::decode_request(payload) {
            Ok(()) => slot::follow_watched(view, id, crate::locale::follow()),
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Slot, "typed") if slot::finds(view) => slot::follow_typed(view, id),
        (Capability::Slot, "found") if slot::finds(view) => slot::set_found(view, id, payload),
        (Capability::Slot, "askable") if slot::finds(view) => {
            slot::errands::set_askable(view, id, payload)
        }
        (Capability::Slot, "questions") if slot::finds(view) => {
            slot::errands::follow_questions(view, id)
        }
        (Capability::Slot, "send") if slot::finds(view) => {
            slot::errands::send(view, id, payload, seated_account(props))
        }
        (Capability::Slot, "done") if slot::finds(view) => slot::errands::done(view, id, payload),
        (Capability::Slot, _) if !slot::seated(view) => return false,
        (Capability::Slot, "windows") => slot::follow_windows(view, id),
        (Capability::Slot, "rail") => slot::follow_rail(view, id),
        (Capability::Slot, "doorless") => slot::follow_doorless(view, id),
        (Capability::Slot, "unread") => slot::follow_unread(view, id),
        (Capability::Slot, "oldest_unread") => reads::oldest(view, id, payload),
        (Capability::Slot, "findable") => slot::set_findable(view, id, payload),
        (Capability::Slot, "trails") => slot::set_trails(view, id, payload),
        (Capability::Slot, "choices") => slot::follow_choices(view, id),
        (Capability::Slot, "choices_taken") => slot::take_choices(view, id, payload),
        (Capability::Slot, "listed") => lists::follow_listed::<lists::Flat>(view, id),
        (Capability::Slot, "list") => lists::list::<lists::Flat>(view, id, payload),
        (Capability::Slot, "folder_listed") => lists::follow_listed::<lists::Levels>(view, id),
        (Capability::Slot, "folder_list") => lists::list::<lists::Levels>(view, id, payload),
        (Capability::Slot, "titled") => lists::follow_listed::<lists::Titled>(view, id),
        (Capability::Slot, "titles") => lists::list::<lists::Titled>(view, id, payload),
        (Capability::Slot, "endings") => lists::list::<lists::Ending>(view, id, payload),
        (Capability::Slot, "itemed") => lists::follow_listed::<lists::Itemed>(view, id),
        (Capability::Slot, "items_of") => lists::list::<lists::Itemed>(view, id, payload),
        (Capability::Slot, "showing_from") => slot::follow_showing_from(view, id),
        (Capability::Slot, "close") => slot::close(view, id, payload),
        (Capability::Slot, "creatables") => create::follow_creatables(view, id),
        (Capability::Slot, "create") => create::create(view, id, payload),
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
        (Capability::Host, "title") => match wire::decode_asked::<String>(payload) {
            Ok(title) => {
                view.intents.push(Intent::Title(shown_title(&title)));
                view.done(id);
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
        (Capability::Lane, "follow") => node::follow_lane(view, id, payload),
        #[cfg(feature = "call")]
        (Capability::Voice, "open") => voice::open(view, id, payload),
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
        _ => return false,
    }
    true
}

fn key_sign(view: &mut View, id: u64, payload: &[u8]) {
    let signing = match wire::decode_asked::<methods::Signing>(payload) {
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
        let key = seat.seated_key().await.map_err(backend::unsigned)?;
        let namespace = ::program::view_sign::VIEW_SIGN.as_bytes();
        let proof = seat
            .seats()
            .seated_sign(&key, namespace, &statement)
            .await
            .map_err(backend::unsigned)?;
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

fn visit_link(view: &mut View, id: u64, payload: &[u8]) {
    let held = std::mem::take(&mut view.held);
    let kind = methods::LinkVisit::KIND;
    let methods::Visit {
        link,
        place,
        origin,
    } = match methods::LinkVisit::decode_request(payload) {
        Ok(visit) => visit,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !openable(&link) {
        let refused = format!("`{kind}` opens a duck:// or https:// link, or an email address");
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
    }
    let is_a_page_here =
        place == methods::LinkPlace::Here && super::roster::stays_on(&view.connection.chain, &link);
    let is_where_they_start = is_a_page_here && slot::greets(view);
    if !is_where_they_start && !view.take_activation() {
        let refused = format!("`{kind}` needs a press or key");
        return view.refuse(id, refusal::NEEDS_GESTURE, refused);
    }
    let intent = match (held.secondary, place, origin) {
        (false, methods::LinkPlace::Card, _) => Intent::OpenCard(link),
        (false, methods::LinkPlace::Beside, _) => Intent::OpenPane(link),
        (false, methods::LinkPlace::Window, _) => Intent::OpenWindow(link),
        (false, methods::LinkPlace::Here, Some(origin)) => Intent::OpenLinkFrom(link, origin),
        (true, _, _) | (false, methods::LinkPlace::Here, None) => held.opens(link),
    };
    view.intents.push(intent);
    view.done(id);
}

/// Reads a page only where the person's own hand gave this view its address (`by_hand`): a view that
/// chose one could send off, in the address, what it reads here.
#[cfg(feature = "page-reader")]
fn read_page(view: &mut View, id: u64, payload: &[u8]) {
    let kind = methods::LinkPage::KIND;
    let address = match methods::LinkPage::decode_request(payload) {
        Ok(address) => address,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !address.starts_with("https://") {
        let refused = format!("`{kind}` reads an https:// page");
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
    }
    if !view.by_hand.spends(&address) {
        let refused = format!("`{kind}` reads, once, an address the person typed or pasted here");
        return view.refuse(id, refusal::NEEDS_GESTURE, refused);
    }
    node::spawn_reply(view, id, async move {
        let page = ducktape_page_reader::read(&address).await;
        Ok(wire::encode(&page.map(linked_page)))
    });
}

#[cfg(feature = "page-reader")]
fn linked_page(page: ducktape_page_reader::Page) -> methods::LinkedPage {
    methods::LinkedPage {
        title: page.title,
        description: page.description,
        picture: page.picture.map(|picture| methods::PagePicture {
            jpeg: picture.jpeg,
            width: picture.width,
            height: picture.height,
        }),
    }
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
    let (catching, caught) = match crate::browser::catch(&ask.back, view.tongue()) {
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
    let (port, t) = (catching.port(), view.tongue());
    view.catches.retain(|held| held.port() != port);
    view.catches.push(catching);
    view.intents.push(Intent::OpenLink(ask.url));
    node::spawn_reply(view, id, async move {
        let returned = caught.await;
        let returned = returned
            .map_err(|error| wire::Error::new(refusal::HOST_FAULT, error.said(t).to_string()))?;
        Ok(methods::LinkCatch::encode_reply(&returned))
    });
}

fn press_link(view: &mut View, id: u64, payload: &[u8]) {
    let link = match wire::decode_asked::<String>(payload) {
        Ok(link) => link,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if !openable(&link) {
        let refused = "`link.press` presses a duck:// or https:// link, or an email address";
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused.to_owned());
    }
    if !view.take_activation() {
        let refused = "`link.press` needs a press or key";
        return view.refuse(id, refusal::NEEDS_GESTURE, refused.to_owned());
    }
    let held = std::mem::take(&mut view.held);
    let pressed = match held.secondary {
        true => {
            view.intents.push(held.opens(link));
            methods::Pressed::Opened
        }
        false => methods::Pressed::Preview { at: held.at },
    };
    view.reply(id, Ok(wire::encode(&pressed)));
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

/// Whether `link.visit` may open `link`: `duck://` or `https://` with
/// something after it, or an email address ([`methods::mail_address`]).
pub(crate) fn openable(link: &str) -> bool {
    let leads_to_a_page = ["duck://", "https://"].iter().any(|scheme| {
        link.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    });
    leads_to_a_page || methods::mail_address(link).is_some()
}

pub use rt::process::local_offset;

/// Unix second `seconds` as its UTC day: `27 Sep 2026`.
pub fn day(seconds: u64, t: Tongue) -> Words {
    let (year, month, day) = civil(seconds);
    say!(t, day_month_year, day, month = named(month), year)
}

pub fn minute(seconds: u64, t: Tongue) -> Words {
    let (_, month, day) = civil(seconds);
    let (hour, minute, half) = clock(seconds);
    say!(
        t,
        day_month_at_time,
        day,
        month = named(month),
        hour,
        minute,
        half
    )
}

/// Unix second `seconds` as its UTC time of day: `11:12 PM`.
pub fn time_of_day(seconds: u64, t: Tongue) -> Words {
    let (hour, minute, half) = clock(seconds);
    say!(t, time_of_day, hour, minute, half)
}

fn clock(seconds: u64) -> (u64, String, Phrase) {
    let (of_day, minute) = (seconds / 3_600 % 24, seconds / 60 % 60);
    let hour = match of_day % 12 {
        0 => 12,
        hour => hour,
    };
    let half = match of_day < 12 {
        true => crate::sentences::am,
        false => crate::sentences::pm,
    };
    (hour, format!("{minute:02}"), half)
}

fn named(month: i64) -> Phrase {
    use crate::sentences::*;
    [jan, feb, mar, apr, may, jun, jul, aug, sep, oct, nov, dec][(month - 1) as usize].clone()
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
    let millis = wire::decode_asked::<i64>(payload).ok()?;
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
            result: done(),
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
fn settings_page(place: &methods::Place) -> bool {
    #[cfg(feature = "ui")]
    return crate::render::av::settings_page(place).is_some();
    #[cfg(not(feature = "ui"))]
    {
        let _ = place;
        false
    }
}
