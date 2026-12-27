//! What a halo, or the node that runs one in itself, answers `/v1/listed` with once its network settled it.
use crate::wire::{HALO_HEADER, NO_HALO, listed_halo, route};
use crate::{Client, Error, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    /// Its network lists the halo: its key, none from a node older than the answer that names it.
    Listed(Option<Vec<u8>>),
    /// None is listed now, and why; `runs_none` where the node says it is set to run none, which an older one never says.
    Unlisted { why: String, runs_none: bool },
}

impl Client {
    pub async fn listed(&self) -> Result<Listing> {
        let answer = self.http().get(&self.url(route::LISTED)).await?;
        let status = answer.status();
        let runs_none = answer.header(HALO_HEADER).as_deref() == Some(NO_HALO);
        let body = answer.bytes().await?;
        let sentence = || String::from_utf8_lossy(&body).into_owned();
        match status {
            200 => Ok(Listing::Listed(listed_halo(&body))),
            503 => Ok(Listing::Unlisted {
                why: sentence(),
                runs_none,
            }),
            status => Err(Error::Failed {
                status,
                sentence: sentence(),
            }),
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    async fn listing(answer: &'static str) -> Result<Listing> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let served = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            let answer = format!("HTTP/1.1 {answer}");
            stream.write_all(answer.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
        });
        let listed = client.listed().await;
        served.await.unwrap();
        listed
    }

    fn unlisted(why: &str, runs_none: bool) -> Listing {
        Listing::Unlisted {
            why: why.to_owned(),
            runs_none,
        }
    }

    #[tokio::test]
    async fn a_node_set_to_run_no_halo_is_told_from_one_whose_halo_is_not_listed_now() {
        let set_so = "503 Service Unavailable\r\nducktape-halo: none\r\nContent-Length: 3\r\nConnection: close\r\n\r\noff";
        assert_eq!(listing(set_so).await.unwrap(), unlisted("off", true));
        let down =
            "503 Service Unavailable\r\nContent-Length: 7\r\nConnection: close\r\n\r\nno room";
        assert_eq!(listing(down).await.unwrap(), unlisted("no room", false));
    }

    #[tokio::test]
    async fn a_listed_halo_is_one_whether_its_node_names_it_or_is_older_than_that() {
        let named = "200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n0c6f";
        let key = Some(vec![0x0c, 0x6f]);
        assert_eq!(listing(named).await.unwrap(), Listing::Listed(key));
        let older = "200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nlisted";
        assert_eq!(listing(older).await.unwrap(), Listing::Listed(None));
    }

    #[tokio::test]
    async fn a_node_older_than_the_question_answers_nothing_of_its_halo() {
        let older = "404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let missed = listing(older).await;
        assert!(matches!(missed, Err(Error::Failed { status: 404, .. })));
    }
}
