//! A sound file read as it arrives, with symphonia: WAV, FLAC, Ogg Vorbis, MP3 and, with `call`'s
//! libopus, Ogg Opus, told apart by their bytes, the name's extension a hint; each packet decoded
//! on demand into mono samples.
use std::io::{ErrorKind, Read};

use symphonia::core::audio::{AudioBufferRef, SampleBuffer};
use symphonia::core::codecs::{CodecParameters, Decoder, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, Packet};
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub struct Sound {
    name: String,
    format: Box<dyn FormatReader>,
    decoder: Decodes,
    track: u32,
    rate: u32,
}

enum Decodes {
    Read(Box<dyn Decoder>),
    #[cfg(all(feature = "call", not(target_family = "wasm")))]
    Opus {
        decoder: crate::codec::AudioDecoder,
        behind: usize,
    },
}

impl Decodes {
    fn of(name: &str, params: &CodecParameters) -> Result<Self, String> {
        #[cfg(all(feature = "call", not(target_family = "wasm")))]
        if params.codec == symphonia::core::codecs::CODEC_TYPE_OPUS {
            return Ok(Self::Opus {
                decoder: crate::codec::AudioDecoder::new()?,
                behind: pre_skip(params.extra_data.as_deref()),
            });
        }
        symphonia::default::get_codecs()
            .make(params, &DecoderOptions::default())
            .map(Self::Read)
            .map_err(|error| format!("this app plays no sound coded as {name} is: {error}"))
    }

    fn mono(&mut self, packet: &Packet) -> Result<Option<Vec<f32>>, Error> {
        match self {
            Self::Read(decoder) => match decoder.decode(packet) {
                Ok(decoded) => Ok(Some(mixed(decoded))),
                Err(Error::DecodeError(_)) => Ok(None),
                Err(error) => Err(error),
            },
            #[cfg(all(feature = "call", not(target_family = "wasm")))]
            Self::Opus { decoder, behind } => {
                let Ok(mut samples) = decoder.decode_any(packet.buf()) else {
                    return Ok(None);
                };
                let early = samples.len().min(*behind);
                *behind -= early;
                samples.drain(..early);
                Ok(Some(samples))
            }
        }
    }
}

#[cfg(all(feature = "call", not(target_family = "wasm")))]
fn pre_skip(head: Option<&[u8]>) -> usize {
    match head.and_then(|head| head.get(10..12)) {
        Some(&[low, high]) => u16::from_le_bytes([low, high]).into(),
        _ => 0,
    }
}

fn mixed(decoded: AudioBufferRef<'_>) -> Vec<f32> {
    let spec = *decoded.spec();
    let channels = spec.channels.count().max(1);
    let mut interleaved = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
    interleaved.copy_interleaved_ref(decoded);
    let frames = interleaved.samples().chunks(channels);
    frames
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

impl Sound {
    pub fn open(name: &str, bytes: impl Read + Send + Sync + 'static) -> Result<Self, String> {
        let mut hint = Hint::new();
        if let Some((_, extension)) = name.rsplit_once('.') {
            hint.with_extension(extension);
        }
        let source =
            MediaSourceStream::new(Box::new(ReadOnlySource::new(bytes)), Default::default());
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                source,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|error| format!("{name} is no sound this app plays: {error}"))?;
        let format = probed.format;
        let (track, params) = match format.default_track() {
            Some(track) => (track.id, track.codec_params.clone()),
            None => return Err(format!("{name} holds no sound")),
        };
        let decoder = Decodes::of(name, &params)?;
        let rate = match params.sample_rate {
            Some(rate) if rate > 0 => rate,
            _ => return Err(format!("{name} names no sample rate")),
        };
        Ok(Self {
            name: name.to_owned(),
            format,
            decoder,
            track,
            rate,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn next_samples(&mut self) -> Result<Option<Vec<f32>>, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(error) => return Err(format!("{}: {error}", self.name)),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let samples =
                (self.decoder.mono(&packet)).map_err(|error| format!("{}: {error}", self.name))?;
            if samples.is_some() {
                return Ok(samples);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Sound;

    fn wave(channels: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + data.len() as u32).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(channels.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend((channels * 2).to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend((data.len() as u32).to_le_bytes());
        bytes.extend(data);
        bytes
    }

    struct SevenAtATime(std::collections::VecDeque<u8>);

    impl std::io::Read for SevenAtATime {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let count = into.len().min(7).min(self.0.len());
            for (at, byte) in self.0.drain(..count).enumerate() {
                into[at] = byte;
            }
            Ok(count)
        }
    }

    fn every_sample(mut sound: Sound) -> Vec<f32> {
        let mut samples = Vec::new();
        while let Some(more) = sound.next_samples().unwrap() {
            samples.extend(more);
        }
        samples
    }

    #[test]
    fn a_stereo_wave_plays_as_the_mean_of_its_channels_at_its_own_rate() {
        let stereo = wave(2, 22050, &[16384, 0, -16384, 0]);
        let sound = Sound::open("two.wav", std::io::Cursor::new(stereo)).unwrap();
        assert_eq!(sound.rate(), 22050);
        assert_eq!(every_sample(sound), [0.25, -0.25]);
    }

    #[test]
    fn a_sound_read_in_pieces_decodes_as_it_does_whole() {
        let samples: Vec<i16> = (0..20_000).map(|at| (at % 200) as i16 * 100).collect();
        let bytes = wave(1, 8000, &samples);
        let whole =
            every_sample(Sound::open("a.wav", std::io::Cursor::new(bytes.clone())).unwrap());
        let pieced = every_sample(Sound::open("a.wav", SevenAtATime(bytes.into())).unwrap());
        assert_eq!(whole.len(), samples.len());
        assert_eq!(pieced, whole);
    }

    #[test]
    fn bytes_that_are_no_sound_are_refused() {
        let refused = Sound::open("notes.wav", std::io::Cursor::new(b"not a sound".to_vec()));
        assert!(refused.is_err());
    }
}
