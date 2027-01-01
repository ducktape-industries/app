//! `host.guard`, how this device checks its person and the key of its own that signs only then, and `op.guard`, which
//! makes that key for the account in front and hands the view the op that names it a guard (`backend::guard`). How they are
//! checked is theirs to choose on the app's own page (`session::Checks`), so a view has no say in it.
use super::*;
use crate::backend::guard::{self, Whose};

pub(in crate::runtime::kernel) fn follow_guard(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    if wire::decode_asked::<()>(payload).is_err() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "`host.guard` takes no payload",
        );
        return;
    }
    let seat = view.connection.seat.as_ref();
    let chain = seat.map(|seat| seat.chain().to_owned());
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut made = guard::follow();
        let whose = (chain.as_deref().zip(own)).map(|(chain, account)| Whose { chain, account });
        let mut told = None;
        loop {
            made.borrow_and_update();
            let state = wire::encode(&guard::told_to_views(guard::here(whose).await));
            let is_news = told.as_ref() != Some(&state);
            let is_heard = !is_news || items.send(Ok(state.clone())).await;
            if !is_heard || made.changed().await.is_err() {
                return;
            }
            told = Some(state);
        }
    });
}

/// Spends the press it came at, and gives the view that press afresh once the person was checked, for the op it was
/// asked for: the one that sends what this answers.
pub(in crate::runtime::kernel) fn make_guard(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    let beside = match methods::NewGuard::decode_request(payload) {
        Ok(beside) => beside,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(account) = own else {
        return view.refuse(
            id,
            abi::reason::UNAUTHORIZED,
            "this device is on no account",
        );
    };
    let press = view.activation.clone();
    if !asking::may_ask(view, id) {
        return;
    }
    view.activation = press.clone();
    let make = move |node: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            let seat = node.seat()?;
            let whose = Whose {
                chain: seat.chain(),
                account,
            };
            let joining = guard::joining(&node.client, &seat, whose, beside, None, guard::ANEW);
            let op = joining.await.map_err(|unmade| unmade.told())?.op;
            if let Some(press) = press {
                press.renew();
            }
            Ok(methods::NewGuard::encode_reply(&abi::encode(&op)))
        })
    };
    spawn_method(view, id, &[], make, "host_call.op.guard", None);
}
