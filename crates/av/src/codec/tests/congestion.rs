use super::*;

#[test]
fn send_pressure_lowers_audio_bytes_without_disabling_the_codec() {
    let mut encoder = AudioEncoder::new(24_000).unwrap();
    let frames = tone(440., 0, 100);
    let bytes = |encoder: &mut AudioEncoder, frames: &[[f32; FRAME]]| -> usize {
        frames
            .iter()
            .map(|frame| encoder.encode(frame).unwrap().len())
            .sum()
    };
    let before = bytes(&mut encoder, &frames[..50]);
    let mut bitrate = encoder.lower_bitrate().unwrap();
    assert!(bitrate < 24_000);
    let after = bytes(&mut encoder, &frames[50..]);
    assert!(
        after < before,
        "{before} bytes before, {after} after pressure"
    );
    loop {
        let lowered = encoder.lower_bitrate().unwrap();
        if lowered == bitrate {
            break;
        }
        assert!(lowered < bitrate);
        bitrate = lowered;
    }
    let packet = encoder.encode(&frames[0]).unwrap();
    assert!(!packet.is_empty());
    let mut decoder = AudioDecoder::new().unwrap();
    assert!(decoder.decode(&packet).is_ok());
}
