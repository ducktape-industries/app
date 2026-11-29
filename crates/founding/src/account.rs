//! The founder's own account: the one its key holds, named as asked.

use identity::Op;
use noded_client::identity::{account_of_key, submit_signed};

use crate::Node;

pub async fn account(node: &Node<'_>, name: &str) -> Result<(u64, String), String> {
    let name = name.trim();
    let key = node.signer.public_key().to_vec();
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
        scheme: abi::Scheme::Ed25519,
    };
    let output = submit_signed(node.client, node.network, &create, node.signer).await?;
    let number = abi::decode::<u64>(&output).map_err(|refusal| refusal.sentence)?;
    Ok((number, name.to_owned()))
}
