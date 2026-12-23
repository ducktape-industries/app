use super::{Client, served_once};
use crate::wire;

#[tokio::test]
async fn an_offer_a_later_core_added_a_field_to_still_reads_and_one_cut_short_does_not() {
    let offer = wire::CoreOffer {
        node: vec![4; 32],
        executes: 7,
        commit: None,
        platforms: Vec::new(),
    };
    let whole = abi::encode(&offer);
    let grown = [&whole[..], &[9; 3]].concat();
    let cut = whole[..whole.len() - 1].to_vec();
    for (answer, read) in [(whole, Some(&offer)), (grown, Some(&offer)), (cut, None)] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let served = tokio::spawn(served_once(listener, answer));
        let answered = client.core(&wire::CoreAsk::default()).await;
        served.await.unwrap();
        assert_eq!(answered.ok().as_ref(), read);
    }
}
