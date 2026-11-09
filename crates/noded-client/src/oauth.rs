//! An OAuth2 token endpoint asked once over the connection's `http`: the fields posted as a form
//! or as JSON, answered with its status and body.

use crate::relay::{FORM, url_encode};

const JSON: &str = "application/json";

pub async fn exchange(
    client: &crate::Client,
    url: &str,
    form: bool,
    fields: &[(String, String)],
) -> Result<(u16, Vec<u8>), String> {
    let (kind, body) = match form {
        true => {
            let pairs: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("{name}={}", url_encode(value)))
                .collect();
            (FORM, pairs.join("&"))
        }
        false => {
            let object: serde_json::Map<String, serde_json::Value> = fields
                .iter()
                .map(|(name, value)| (name.clone(), serde_json::Value::String(value.clone())))
                .collect();
            (JSON, serde_json::Value::Object(object).to_string())
        }
    };
    let answer = client
        .http()
        .post_text(url, kind, body)
        .await
        .map_err(|error| format!("{url} could not be reached: {error}"))?;
    let status = answer.status();
    let body = answer.bytes().await.map_err(|error| error.to_string())?;
    Ok((status, body.to_vec()))
}
