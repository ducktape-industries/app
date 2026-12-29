//! A live room heard whole (`wire::Node::Voices`): the host follows its tracks itself and plays who
//! comes up with no turn of the view, which has none while a phone is locked. A `Remote` placed for
//! the same track takes the voice over as it plays.
use std::collections::BTreeSet;

use view_wire::methods::LiveAnnounce;

use super::*;

/// A room the tree places, who is up in it, and the speaker held open for whoever comes next.
pub(super) struct Room {
    pub(super) piece: u64,
    room: String,
    hears: Vec<String>,
    except: Vec<String>,
    up: BTreeSet<String>,
    _speaker: Option<voice::Voice>,
    _told: Task<()>,
}

impl Room {
    fn hears(&self, name: &str) -> bool {
        let is_left_out = self.except.iter().any(|left_out| left_out == name);
        let is_a_voice = (self.hears.iter()).any(|start| name.starts_with(start.as_str()));
        is_a_voice && !is_left_out
    }

    fn plays(&self, track: &LiveTrack) -> bool {
        self.room == track.room && self.up.contains(&track.name) && self.hears(&track.name)
    }

    fn heard(&self) -> impl Iterator<Item = LiveTrack> + '_ {
        let names = self.up.iter().filter(move |name| self.hears(name));
        names.map(move |name| LiveTrack {
            room: self.room.clone(),
            name: name.clone(),
        })
    }
}

impl Calls {
    pub(super) fn hands_over(&mut self, track: &LiveTrack) -> Option<Remote> {
        let at = (self.unplaced.iter()).position(|held| held.track == *track)?;
        let mut remote = self.unplaced.swap_remove(at);
        remote.has_moved = true;
        Some(remote)
    }

    fn is_heard_by_its_piece(&self, track: &LiveTrack) -> bool {
        let mut voices =
            (self.remotes.values()).filter(|held| matches!(held.plays, Plays::Audio(..)));
        voices.any(|held| held.track == *track)
    }
}

impl ViewTree {
    pub(in crate::render) fn run_voices(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) {
        let wire::Node::Voices {
            room,
            hears,
            except,
            ..
        } = node
        else {
            unreachable!()
        };
        let Some(live) = self.supplies.live.clone() else {
            return;
        };
        let followed = self.calls.rooms.get(path);
        if followed.is_none_or(|held| held.room != *room) {
            let opened = self.opened_room(room, &live, cx);
            self.calls.rooms.insert(path.clone(), opened);
        }
        let held = self.calls.rooms.get_mut(path).expect("made above");
        held.hears.clone_from(hears);
        held.except.clone_from(except);
    }

    fn opened_room(&mut self, room: &str, live: &HostLive, cx: &mut Context<Self>) -> Room {
        self.calls.pieces += 1;
        let piece = self.calls.pieces;
        let mut tracks = live.tracks(room);
        let told = cx.spawn(async move |tree, cx| {
            while let Some(announce) = tracks.recv().await {
                let heard = tree.update(cx, |tree, cx| tree.room_told(piece, announce, cx));
                if heard.is_err() {
                    break;
                }
            }
        });
        let io = voice::hold(self.calls.named.opened_output(&None));
        Room {
            piece,
            room: room.to_owned(),
            hears: Vec::new(),
            except: Vec::new(),
            up: BTreeSet::new(),
            _speaker: io.voice(|_| {}).ok(),
            _told: told,
        }
    }

    pub(super) fn room_told(&mut self, piece: u64, announce: LiveAnnounce, cx: &mut Context<Self>) {
        let mut rooms = self.calls.rooms.values_mut();
        let Some(room) = rooms.find(|held| held.piece == piece) else {
            return;
        };
        match announce.up {
            true => room.up.insert(announce.name),
            false => room.up.remove(&announce.name),
        };
        self.hear_the_rooms(cx);
    }

    pub(in crate::render) fn hear_the_rooms(&mut self, cx: &mut Context<Self>) {
        let mut unplaced = std::mem::take(&mut self.calls.unplaced);
        unplaced.retain(|held| {
            let plays = (self.calls.rooms.values()).any(|room| room.plays(&held.track));
            plays && !self.calls.is_heard_by_its_piece(&held.track)
        });
        self.calls.unplaced = unplaced;
        let heard: Vec<LiveTrack> = (self.calls.rooms.values()).flat_map(Room::heard).collect();
        for track in heard {
            let is_played = self.calls.is_heard_by_its_piece(&track)
                || self.calls.unplaced.iter().any(|held| held.track == track);
            if !is_played {
                let voice = wire::RemoteMedia::Audio { output: None };
                let remote = self.opened_remote(&track, &voice, cx);
                self.calls.unplaced.push(remote);
            }
        }
    }
}
