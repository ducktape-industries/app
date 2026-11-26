use super::*;

#[test]
fn a_lower_bitrate_codes_fewer_bytes_and_the_lowest_still_decodes() {
    let mut encoder = AudioEncoder::new(32_000).unwrap();
    let frames = tone(440., 0, 100);
    let bytes = |encoder: &mut AudioEncoder, frames: &[[f32; FRAME]]| -> usize {
        frames
            .iter()
            .map(|frame| encoder.encode(frame).unwrap().len())
            .sum()
    };
    let before = bytes(&mut encoder, &frames[..50]);
    encoder.set_bitrate(16_000).unwrap();
    let after = bytes(&mut encoder, &frames[50..]);
    assert!(
        after < before,
        "{before} bytes before, {after} after the halving"
    );
    encoder.set_bitrate(AudioEncoder::LOWEST_BITRATE).unwrap();
    let packet = encoder.encode(&frames[0]).unwrap();
    assert!(!packet.is_empty());
    let mut decoder = AudioDecoder::new().unwrap();
    assert!(decoder.decode(&packet).is_ok());
}
