//! A provider connection for signing in and reading the account's models and usage, with or without a node.

use crate::relay::{FORM, url_encode};

const JSON: &str = "application/json";

pub struct Provider(crate::net::Net);

impl Default for Provider {
    fn default() -> Self {
        Self(crate::net::Net::new(None))
    }
}

impl From<&crate::Client> for Provider {
    fn from(client: &crate::Client) -> Self {
        Self(client.http().clone())
    }
}

impl Provider {
    pub async fn read(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(u16, Vec<u8>), String> {
        let answer = self
            .0
            .get_with(url, headers)
            .await
            .map_err(|error| error.to_string())?;
        let status = answer.status();
        let bytes = answer.bytes().await.map_err(|error| error.to_string())?;
        Ok((status, bytes.to_vec()))
    }
}

pub async fn exchange(
    client: &Provider,
    url: &str,
    form: bool,
    fields: &[(String, String)],
    headers: &[(String, String)],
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
        .0
        .post_text_with(url, kind, body, headers)
        .await
        .map_err(|error| format!("{url} could not be reached: {error}"))?;
    let status = answer.status();
    let body = answer.bytes().await.map_err(|error| error.to_string())?;
    Ok((status, body.to_vec()))
}
