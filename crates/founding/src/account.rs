//! The founder's own account: the one its key holds, named as asked; made with the invite the
//! device came to the node by, when it came by one.

use ducktape_locale::Phrase;
use identity::Op;
use noded_client::identity::{Invited, account_of_key, invited, submit_signed};
use noded_client::words;

use crate::Node;

pub async fn account(
    node: &Node<'_>,
    name: &str,
    invite: Option<Invited>,
) -> Result<(u64, String), Phrase> {
    let name = name.trim();
    let key = node.signer.public_key();
    match account_of_key(node.client, node.network, key, node.signer).await? {
        Some((number, held)) if held == name => return Ok((number, held)),
        Some((number, _)) => {
            let rename = Op::SetName {
                account: number,
                name: name.to_owned(),
            };
            submit_signed(node.client, node.network, &rename, node.signer).await?;
            return Ok((number, name.to_owned()));
        }
        None => {}
    }
    let create = Op::Create {
        name: name.to_owned(),
        scheme: node.signer.scheme(),
    };
    let create = invited(create, invite);
    let output = submit_signed(node.client, node.network, &create, node.signer).await?;
    let number = abi::decode::<u64>(&output).map_err(|refusal| words::unread(&refusal.sentence))?;
    Ok((number, name.to_owned()))
}
