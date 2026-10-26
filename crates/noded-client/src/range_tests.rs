use super::*;

async fn ranges(lengths: &[u64], bytes: Vec<u8>) -> Result<BlobsStream> {
    let chunks = futures::stream::iter(bytes.into_iter().map(|byte| Ok(Bytes::from(vec![byte]))));
    BlobsStream::with_lengths(Box::pin(chunks), Some(lengths.iter().copied().collect())).await
}

#[tokio::test]
async fn split_range_records_include_missing_and_zero_length_items() {
    let mut wire = 3u32.to_le_bytes().to_vec();
    wire.extend_from_slice(&[1, b'a', b'b', 0, 1]);
    let body_len = wire.len() as u64;
    let mut stream = ranges(&[2, 9, 0], wire).await.unwrap();
    assert_eq!(stream.next_blob().await.unwrap(), Some(true));
    assert_eq!(stream.piece().await.unwrap().unwrap(), "a");
    assert_eq!(stream.piece().await.unwrap().unwrap(), "b");
    assert!(stream.piece().await.unwrap().is_none());
    assert_eq!(stream.next_blob().await.unwrap(), Some(false));
    assert_eq!(stream.next_blob().await.unwrap(), Some(true));
    assert!(stream.piece().await.unwrap().is_none());
    assert_eq!(stream.next_blob().await.unwrap(), None);
    assert_eq!(stream.received, body_len);
}

#[tokio::test]
async fn a_cut_preserves_completed_records_and_exposes_received_partial_bytes() {
    let mut wire = 2u32.to_le_bytes().to_vec();
    wire.extend_from_slice(&[1, b'a', 1, b'b']);
    let body_len = wire.len() as u64;
    let mut stream = ranges(&[1, 2], wire).await.unwrap();
    assert_eq!(stream.next_blob().await.unwrap(), Some(true));
    assert_eq!(stream.piece().await.unwrap().unwrap(), "a");
    assert_eq!(stream.next_blob().await.unwrap(), Some(true));
    assert_eq!(stream.piece().await.unwrap().unwrap(), "b");
    assert!(stream.piece().await.is_err());
    assert_eq!(stream.received, body_len);
}

#[tokio::test]
async fn range_stream_rejects_count_tag_and_trailing_bytes() {
    assert!(ranges(&[1], 0u32.to_le_bytes().to_vec()).await.is_err());
    let mut wire = 1u32.to_le_bytes().to_vec();
    wire.push(2);
    assert!(ranges(&[0], wire).await.unwrap().next_blob().await.is_err());
    let mut wire = 0u32.to_le_bytes().to_vec();
    wire.push(1);
    assert!(ranges(&[], wire).await.unwrap().next_blob().await.is_err());
}
