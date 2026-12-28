//! What this host does on this device, as `host.methods` lists it (`methods::Hosted`): the kinds it
//! answers, by the names older views ask by too, the nodes it draws, the commands its web pages
//! carry out, whether it keeps a take and that it puts what the node offers.
use crate::runtime::wire::methods::{self, Method};
use crate::runtime::wire::{NodeKind, WebCommandKind};

const CATCHES: bool = cfg!(feature = "catch");
const READS_PAGES: bool = cfg!(feature = "page-reader");

pub(super) fn hosted(floats: bool, slotted: bool, finds: bool) -> Vec<String> {
    let floating = ["host.float", "host.unfloat", "host.placement"];
    let carded = ["host.card", "host.card_lower", "host.cards"];
    let keeps_cards = crate::contract::os().cards().is_some();
    let captures = [
        "camera.devices",
        "microphone.devices",
        "microphone.chime",
        "sound.play",
    ];
    let voices = [
        "voice.open",
        "voice.seal",
        "voice.accept",
        "voice.send",
        "voice.mute",
        "voice.output",
        "voice.farewell",
    ];
    let rooms = ["voice.lend", "voice.join"];
    let files = [
        methods::NotifyFiled::KIND,
        methods::NotifyUnfiled::KIND,
        methods::NotifyTold::KIND,
        methods::NotifyChange::KIND,
    ];
    (methods::ALL.iter())
        .chain(methods::former::ALL)
        .filter(|kind| floats || !floating.contains(kind))
        .filter(|kind| keeps_cards || !carded.contains(kind))
        .filter(|kind| cfg!(feature = "av") || !captures.contains(kind))
        .filter(|kind| cfg!(feature = "call") || !voices.contains(kind))
        .filter(|kind| {
            cfg!(all(feature = "call", not(feature = "browser"))) || !rooms.contains(kind)
        })
        .filter(|kind| {
            crate::runtime::store::SHARED_ACROSS_INSTANCES || **kind != methods::StoreTurn::KIND
        })
        .filter(|kind| finds || !files.contains(kind))
        .filter(|kind| slotted || !kind.starts_with("slot."))
        .filter(|kind| CATCHES || **kind != methods::LinkCatch::KIND)
        .filter(|kind| READS_PAGES || **kind != methods::LinkPage::KIND)
        .map(|kind| (*kind).to_owned())
        .chain(
            NodeKind::ALL
                .iter()
                .filter(|node| draws(**node))
                .map(|node| node.listed()),
        )
        .chain(
            WebCommandKind::ALL
                .iter()
                .filter(|command| carries_out(**command))
                .map(|command| command.listed()),
        )
        .chain(cfg!(feature = "call").then(|| crate::runtime::wire::TAKES.to_owned()))
        .chain([methods::PUTS_OFFERED.to_owned()])
        .collect()
}

fn draws(node: NodeKind) -> bool {
    match node {
        NodeKind::Web => cfg!(feature = "web"),
        NodeKind::Camera | NodeKind::Microphone | NodeKind::Screen | NodeKind::Sound => {
            cfg!(feature = "av")
        }
        NodeKind::Remote => cfg!(feature = "call"),
        NodeKind::Video => plays_videos(),
        NodeKind::Unknown => false,
        NodeKind::Text
        | NodeKind::Space
        | NodeKind::UniformList
        | NodeKind::List
        | NodeKind::Container
        | NodeKind::Field
        | NodeKind::Deferred
        | NodeKind::ResizeHandle
        | NodeKind::Sensor
        | NodeKind::RichText
        | NodeKind::Image
        | NodeKind::Svg
        | NodeKind::Canvas
        | NodeKind::Overlay
        | NodeKind::Sheet
        | NodeKind::Anchored
        | NodeKind::Artifact
        | NodeKind::Embed
        | NodeKind::SpotlightRow => cfg!(feature = "ui"),
    }
}

#[cfg(feature = "av")]
fn plays_videos() -> bool {
    crate::contract::os().videos().is_some()
}

#[cfg(not(feature = "av"))]
fn plays_videos() -> bool {
    false
}

#[cfg(feature = "web")]
fn carries_out(command: WebCommandKind) -> bool {
    let pages = ducktape_web::abilities();
    match command {
        WebCommandKind::Load
        | WebCommandKind::Back
        | WebCommandKind::Forward
        | WebCommandKind::Reload
        | WebCommandKind::Stop => true,
        WebCommandKind::SocketAccept | WebCommandKind::SocketSend | WebCommandKind::SocketClose => {
            pages.serves_sockets
        }
        WebCommandKind::Find => pages.finds,
        WebCommandKind::Zoom => pages.zooms,
        WebCommandKind::RetiredStopFinding | WebCommandKind::RetiredPrint => false,
    }
}

#[cfg(not(feature = "web"))]
fn carries_out(_: WebCommandKind) -> bool {
    false
}
