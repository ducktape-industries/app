//! A network opened by its link where no account let this device in yet (`backend::by_link`). It comes in hand by its
//! card alone, and its computers are asked only what coming in takes, over a link an introducer carries. Once an
//! account there holds the key this device links by, and a computer of it links with nobody between the two, the
//! network is in hand as any other. One whose computers turn this device down again goes back to being asked so.

use super::*;
use crate::backend::by_link::{self, Told};
use crate::backend::reach;

/// This device's own key `key` asked to have its account hold the one it links by: once for each key, until the person
/// tries again.
pub(super) struct LettingIn {
    key: String,
    asked: Asked,
}

enum Asked {
    UnderWay { _asks: Task<()> },
    Held,
    Refused,
}

fn names_a_computer(now: &Reaching) -> bool {
    matches!(now, Reaching::Named | Reaching::Carried | Reaching::Linked)
}

/// Why the way of a device that an account let in goes on only once its person asks: the network's computers turned it
/// down, or it never began.
fn ended(now: &Reaching, network: &Phrase) -> Option<Phrase> {
    let is_turned_down = match now {
        Reaching::Named => true,
        Reaching::Unmet(steps) => steps.iter().any(|(_, step)| *step == Unmet::Declined),
        Reaching::Unstarted(_) => return Some(reach::unreached(now, network)),
        _ => false,
    };
    is_turned_down.then_some(phrase!(node_turned_this_device_down))
}

impl Session {
    /// Whether the attempt goes by what the network's introducer says, and asks its node nothing.
    pub(super) fn goes_by_its_link(&mut self, origin: &str, cx: &mut Context<Self>) -> bool {
        if by_link::told(origin).is_none() {
            return false;
        }
        let now = reach::reaching(origin).map(|reaching| reaching.borrow().clone());
        let now = now.unwrap_or(Reaching::Nowhere(Nowhere::Unasked));
        self.looked_up(origin, &now, cx);
        true
    }

    /// The looking up of the network of the attempt for `origin` has come to `now`.
    pub(super) fn looked_up(&mut self, origin: &str, now: &Reaching, cx: &mut Context<Self>) {
        let is_named = names_a_computer(now);
        if is_named {
            reach::note_its_card(origin);
            (self.known).update(cx, |known, cx| known.reread(cx));
        }
        let coming_in = match by_link::told(origin) {
            Some(Told::ByInvite) => ComingIn::Waits,
            Some(Told::Open) => ComingIn::Asks,
            Some(Told::Nothing) if is_named => {
                return self.leads_nowhere(origin, by_link::leads_elsewhere(origin), cx);
            }
            Some(Told::Nothing) => {
                let why = reach::unreached(now, &self.network_at(origin, cx));
                if !why.is_empty() {
                    self.leads_nowhere(origin, why, cx);
                }
                return;
            }
            None => return,
        };
        self.comes_by_its_card(origin, coming_in, cx);
    }

    fn leads_nowhere(&mut self, origin: &str, why: Phrase, cx: &mut Context<Self>) {
        let Some(tried) = &mut self.tried else {
            return;
        };
        tried.way = Way::Shut;
        self.edit(|state| state.unreached = why.clone(), cx);
        self.request_over(cx);
        let unanswered = noded_client::Error::Unreachable(why);
        self.unanswered(origin.to_owned(), unanswered, cx);
    }

    fn comes_by_its_card(&mut self, origin: &str, coming_in: ComingIn, cx: &mut Context<Self>) {
        let saved = self.known.read(cx).get().node(origin);
        let Some((saved, genesis)) = saved.and_then(|saved| Some((saved.clone(), saved.genesis?)))
        else {
            return;
        };
        let Some(tried) = self.tried.take() else {
            return;
        };
        self.let_go(cx);
        let chain = crate::runtime::chain_named(&saved.network, &genesis);
        if tried.identifies {
            self.request_over(cx);
            return cx.emit(Identified {
                origin: tried.origin,
                source: tried.source,
                chain,
                answered: None,
            });
        }
        if self.elsewhere(origin, &chain, None, cx) {
            return;
        }
        self.reached_for(cx);
        let keyring = backend::keyring_of(saved.network.clone(), saved.founded, genesis);
        let origin = origin.to_owned();
        let bound = move |this: &mut Self, keyring, cx: &mut Context<Self>| match keyring {
            Ok(keyring) => this.stands_outside(&origin, saved, keyring, coming_in, cx),
            Err(error) => this.connect_failed(&origin, error, cx),
        };
        self.goes_on_with(&tried.origin, keyring, bound, cx);
    }

    fn stands_outside(
        &mut self,
        origin: &str,
        saved: backend::RecentEndpoint,
        keyring: String,
        coming_in: ComingIn,
        cx: &mut Context<Self>,
    ) {
        self.asks_its_node_nothing();
        self.takes_its_views_off();
        let in_hand = self.takes_in_hand(origin, &saved, keyring, coming_in, cx);
        let Some((_, seat)) = in_hand else {
            return;
        };
        if self.network.bind(seat.chain()).is_err() {
            return self.disconnect(cx);
        }
        self.confirming = false;
        cx.emit(SessionEvent::Connected {
            origin: origin.to_owned(),
        });
        self.account.update(cx, |account, cx| {
            account.open_device_key(cx);
            account.resolve(cx);
        });
        self.follow_direct(cx);
    }

    /// This device's reach to the network it is outside of has come to `now`.
    pub(super) fn outside_moved(&mut self, now: &Reaching, cx: &mut Context<Self>) {
        let url = self.state.connected_rpc.clone();
        let is_let_in = by_link::told(&url).is_none();
        if is_let_in {
            return self.comes_nearer(now, cx);
        }
        let why = reach::unreached(now, &self.network_at(&url, cx));
        let link = match why.is_empty() {
            true => Link::Connected,
            false => Link::Unled(why),
        };
        self.stands(link, None, cx);
    }

    /// An account let this device in, and its way to a computer of the network has come to `now`: what keeps that shut is
    /// said as on a device that was inside before.
    fn comes_nearer(&mut self, now: &Reaching, cx: &mut Context<Self>) {
        if *now == Reaching::Linked {
            return self.comes_inside(cx);
        }
        let network = self.network_at(&self.state.connected_rpc, cx);
        if let Some(why) = ended(now, &network) {
            self.stands(Link::Unled(why.clone()), None, cx);
            return self.network.out_of_reach(why);
        }
        let direct = Direct::of(now, &network);
        let link = match &direct {
            Direct::Opening if self.state.link.silence().is_none() => Link::Unheard,
            Direct::Offline => Link::Away(Silence::Offline),
            direct => Link::Away(self.silence(Some(direct), cx)),
        };
        let is_under_way = direct == Direct::Opening;
        self.stands(link, Some(direct), cx);
        if !is_under_way {
            self.network.out_of_reach(reach::unreached(now, &network));
        }
    }

    /// How the network this device is outside of answers it from here on, and how far its own link there has come.
    fn stands(&mut self, link: Link, direct: Option<Direct>, cx: &mut Context<Self>) {
        let answers_again = self.state.link != Link::Connected && link == Link::Connected;
        let another_is_tried = self.tried.is_some();
        self.edit(
            |state| {
                state.direct = direct;
                if !another_is_tried {
                    state.unreached = link.lost().unwrap_or_default();
                }
                state.link = link;
            },
            cx,
        );
        if answers_again {
            self.account
                .update(cx, |account, cx| account.resolve_unanswered(cx));
        }
    }

    /// An account let this device in, and a computer of the network links with it: its node is followed from here on,
    /// and its views are on it.
    fn comes_inside(&mut self, cx: &mut Context<Self>) {
        let origin = self.state.connected_rpc.clone();
        self.stands(Link::Connected, None, cx);
        let seat = self.keys.of(&self.state.chain, &self.state.network);
        let client = self.account.update(cx, |account, cx| {
            account.client().connects_anew();
            account.comes_in(ComingIn::Done, cx);
            account.client()
        });
        self.network.views_start_over();
        if !self.hand_runtime(&client, &seat, cx) {
            return;
        }
        self.source = Some((self.reach.status)(&origin));
        self.confirming = true;
        cx.emit(SessionEvent::Connected { origin });
        self.start_follow(true, cx);
    }

    /// Asks the computers of the network in hand whether an introducer finds it by its link: from when one does, the
    /// account of this device lets it in by that link.
    pub(super) fn asks_whether_it_is_found(&mut self, cx: &mut Context<Self>) {
        let Some(client) = &self.client else {
            return;
        };
        let seat = self.keys.of(&self.state.chain, &self.state.network);
        let asked = (self.reach.found)(client, &seat);
        let chain = seat.chain().to_owned();
        self.asks_found = Some(spawn_on_runtime(cx, asked, move |this, found, cx| {
            let Some(found) = found else {
                return;
            };
            (this.known).update(cx, |known, cx| known.note_whether_found(&chain, found, cx));
            this.vouch(cx);
        }));
    }

    /// Asks the node in hand where its computer is, once for each time a link to it came up or did not, where an account
    /// there holds `key`: that is where this device goes from then on. The node tells its network's own alone, so the
    /// account's client asks, which reads by that key.
    pub(super) fn asks_where_it_is(
        &mut self,
        seat: &backend::NetworkSeat,
        key: &str,
        cx: &mut Context<Self>,
    ) {
        let known = self.known.read(cx).get();
        let is_on_it = known.account_of(seat.chain(), key).is_some() && !self.is_outside(cx);
        let has_a_card = by_link::has_a_card(&known.networks, seat.chain());
        let is_to_be_asked = is_on_it && has_a_card && self.asks_where.is_none();
        if !is_to_be_asked {
            return;
        }
        let asked = (self.reach.whereabouts)(&self.account.read(cx).client());
        let chain = seat.chain().to_owned();
        self.asks_where = Some(spawn_on_runtime(cx, asked, move |this, said, cx| {
            let Some(said) = said else {
                return;
            };
            (this.known).update(cx, |known, cx| known.note_whereabouts(&chain, &said, cx));
            this.vouch(cx);
        }));
    }

    /// Has the account of this device hold the key it links by on the network in hand, where it does not yet; whether
    /// that is under way.
    pub(super) fn asks_to_be_let_in(
        &mut self,
        seat: &backend::NetworkSeat,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let known = self.known.read(cx).get();
        let name = by_link::lets_in_next(&known.networks, seat.chain(), key);
        let account = known.account_of(seat.chain(), key);
        let Some((name, (account, _))) = name.zip(account) else {
            return false;
        };
        if let Some(asked) = (self.letting_in.as_ref()).filter(|asked| asked.key == key) {
            return matches!(asked.asked, Asked::UnderWay { .. });
        }
        let client = self.account.read(cx).client();
        let work = (self.reach.lets_in)(&client, seat, account, &name);
        let (chain, by) = (seat.chain().to_owned(), key.to_owned());
        let asks = spawn_on_runtime(cx, work, move |this, let_in, cx| {
            this.was_let_in(&chain, &by, let_in, cx)
        });
        self.letting_in = Some(LettingIn {
            key: key.to_owned(),
            asked: Asked::UnderWay { _asks: asks },
        });
        true
    }

    fn was_let_in(
        &mut self,
        chain: &str,
        by: &str,
        let_in: Result<(), Phrase>,
        cx: &mut Context<Self>,
    ) {
        if let Some(letting_in) = &mut self.letting_in {
            letting_in.asked = match let_in {
                Ok(()) => Asked::Held,
                Err(_) => Asked::Refused,
            };
        }
        match let_in {
            Ok(()) => {
                by_link::note_let_in(chain, by);
                (self.known).update(cx, |known, cx| known.reread(cx));
                if !self.is_outside(cx) {
                    self.follow_direct(cx);
                }
            }
            Err(why) if self.is_outside(cx) => {
                let why = match backend::why_unreached(&self.state.connected_rpc) {
                    unreached if unreached.is_empty() => why,
                    unreached => unreached,
                };
                self.stands(Link::Unled(why), None, cx);
            }
            Err(why) => {
                let why = why.english();
                tracing::info!(target: "ducktape::app", %why, "no account let this device in");
                self.vouch(cx);
            }
        }
    }

    /// A computer of the network in hand linked with the key an account was asked to hold: one that is turned down later
    /// is asked for anew.
    pub(super) fn is_linked(&mut self) {
        self.letting_in
            .take_if(|letting_in| matches!(letting_in.asked, Asked::Held));
    }

    /// The network's computers know this device's key no longer, as where it was taken off its account from another
    /// device: whose it is is asked once more, as from outside.
    pub(super) fn turned_out(&mut self, cx: &mut Context<Self>) {
        let holds_it_already = (self.letting_in.as_ref())
            .is_some_and(|letting_in| matches!(letting_in.asked, Asked::Held));
        if holds_it_already {
            let why = phrase!(node_turned_this_device_down);
            self.edit(|state| state.direct = Some(Direct::Failed(why)), cx);
            return;
        }
        let url = self.state.connected_rpc.clone();
        let goes_out = !backend::has_address(&url);
        if goes_out {
            self.asks_its_node_nothing();
            self.takes_its_views_off();
        }
        by_link::forget_let_in(&self.state.chain);
        (self.known).update(cx, |known, cx| known.reread(cx));
        if goes_out {
            self.account
                .update(cx, |account, cx| account.comes_in(ComingIn::Asks, cx));
        }
        self.follow_direct(cx);
        self.vouch(cx);
    }

    /// The network this device is outside of, tried again as a person asked.
    pub(super) fn tries_again_from_outside(&mut self, cx: &mut Context<Self>) {
        self.letting_in = None;
        self.network.ask_again();
        reach::renew(&self.state.connected_rpc);
        self.follow_direct(cx);
        self.account
            .update(cx, |account, cx| account.resolve_unanswered(cx));
        self.vouch(cx);
    }
}

#[cfg(test)]
mod tests;
