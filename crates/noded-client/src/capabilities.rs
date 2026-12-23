//! What a node serves beyond its contract, as its `/v1/capabilities` names it, and every choice this client
//! makes from that: it uses only what its node names, passes over a name it does not know, and serves a
//! node that names nothing, one from before the route among them, the contract alone.

use crate::wire::{Layer, route};
use crate::{Client, Error, Result, answered};

pub const FLUSHED: &str = "flushed";
pub const TX_FIND: &str = "tx_find";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities(Vec<String>);

impl Capabilities {
    pub fn named(names: Vec<String>) -> Capabilities {
        Capabilities(names)
    }

    pub fn serves(&self, name: &str) -> bool {
        self.0.iter().any(|served| served == name)
    }

    pub fn read_layer(&self) -> Layer {
        match self.serves(FLUSHED) {
            true => Layer::Flushed,
            false => Layer::Preconfirmed,
        }
    }

    pub fn watch_query(&self) -> &'static str {
        match self.serves(FLUSHED) {
            true => "?keys&flushed",
            false => "?keys",
        }
    }
}

impl Client {
    pub async fn capabilities(&self) -> Capabilities {
        self.asked_capabilities().await.unwrap_or_else(|error| {
            tracing::debug!(target: "ducktape::app", %error, "capabilities not answered");
            Capabilities::default()
        })
    }

    async fn asked_capabilities(&self) -> Result<Capabilities> {
        let asked = answered::<Vec<String>>(self.reads.get(&self.url(route::CAPABILITIES))).await;
        let capabilities = match asked {
            Ok(names) => Capabilities(names),
            Err(Error::Refused(_) | Error::Failed { status: 404, .. }) => Capabilities::default(),
            Err(error) => return Err(error),
        };
        self.heard_capabilities(capabilities.clone());
        Ok(capabilities)
    }

    pub(crate) async fn serves(&self, name: &str) -> Result<bool> {
        let capabilities = match self.heard_already() {
            Some(capabilities) => capabilities,
            None => self.asked_capabilities().await?,
        };
        Ok(capabilities.serves(name))
    }

    fn heard_already(&self) -> Option<Capabilities> {
        self.served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn heard_capabilities(&self, capabilities: Capabilities) {
        *self
            .served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(capabilities);
    }

    pub async fn known_capabilities(&self) -> Capabilities {
        match self.heard_already() {
            Some(capabilities) => capabilities,
            None => self.capabilities().await,
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    async fn node_answering(
        status: &'static str,
        body: Vec<u8>,
    ) -> (Client, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            let mut byte = [0; 1];
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).await.unwrap();
                head.push(byte[0]);
            }
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(answer.as_bytes()).await.unwrap();
            stream.write_all(&body).await.unwrap();
            let head = String::from_utf8_lossy(&head).into_owned();
            head.lines().next().unwrap_or_default().to_owned()
        });
        (client, served)
    }

    #[tokio::test]
    async fn a_node_naming_flushed_is_read_and_watched_at_the_flushed_layer() {
        let names = vec![
            FLUSHED.to_owned(),
            "a name this client does not know".to_owned(),
        ];
        let (client, served) = node_answering("200 OK", abi::encode(&names)).await;
        let capabilities = client.known_capabilities().await;
        assert_eq!(served.await.unwrap(), "GET /v1/capabilities HTTP/1.1");
        assert_eq!(capabilities.read_layer(), Layer::Flushed);
        assert_eq!(capabilities.watch_query(), "?keys&flushed");
        assert_eq!(
            client.known_capabilities().await,
            capabilities,
            "the node is asked once"
        );
    }

    #[tokio::test]
    async fn a_node_that_names_no_flushing_is_served_the_contract_alone() {
        for (status, body) in [
            ("404 Not Found", Vec::new()),
            ("200 OK", abi::encode(&Vec::<String>::new())),
        ] {
            let (client, served) = node_answering(status, body).await;
            let capabilities = client.known_capabilities().await;
            served.await.unwrap();
            assert_eq!(capabilities.read_layer(), Layer::Preconfirmed, "{status}");
            assert_eq!(capabilities.watch_query(), "?keys");
            assert!(
                client
                    .served
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|kept| *kept == capabilities),
                "what the node answered is kept"
            );
        }
    }

    #[tokio::test]
    async fn a_page_in_the_nodes_place_says_nothing_of_what_the_node_serves() {
        for status in ["200 OK", "403 Forbidden", "404 Not Found"] {
            let page = b"<!doctype html><html></html>".to_vec();
            let (client, served) = node_answering(status, page).await;
            assert_eq!(client.known_capabilities().await, Capabilities::default());
            served.await.unwrap();
            assert!(client.served.lock().unwrap().is_none(), "{status}");
        }
    }

    #[tokio::test]
    async fn a_node_not_reached_is_asked_again_next_time() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        drop(listener);
        assert_eq!(client.known_capabilities().await, Capabilities::default());
        assert!(client.served.lock().unwrap().is_none());
    }
}
