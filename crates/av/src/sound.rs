//! A sound file read as it arrives, with symphonia: WAV, FLAC, Ogg Vorbis, MP3 and, with `call`'s
//! libopus, Ogg Opus, told apart by their bytes, the name's extension a hint; each packet decoded
//! on demand into mono samples. Why its bytes stopped is kept as they do, since a decoder met by it says that the file
//! is no sound, or that it is over.
use std::io::{ErrorKind, Read};
use std::sync::{Arc, Mutex};

use ducktape_locale::{Phrase, phrase, told};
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
    cut: Cut,
}

#[derive(Clone, Default)]
struct Cut(Arc<Mutex<Option<Phrase>>>);

impl Cut {
    fn why(&self) -> Option<Phrase> {
        self.0.lock().expect("a sound's bytes").clone()
    }
}

struct Bytes<R> {
    from: R,
    cut: Cut,
}

impl<R: Read> Read for Bytes<R> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let read = self.from.read(into);
        if let Err(error) = &read {
            let why = told(error).unwrap_or_else(|| {
                phrase(
                    format!("its file stopped being read: {error}"),
                    format!("파일을 읽던 중에 멈췄습니다: {error}"),
                )
            });
            *self.cut.0.lock().expect("a sound's bytes") = Some(why);
        }
        read
    }
}

pub(crate) enum Decodes {
    Read(Box<dyn Decoder>),
    #[cfg(all(feature = "call", not(target_family = "wasm")))]
    Opus {
        decoder: crate::codec::AudioDecoder,
        behind: usize,
    },
}

impl Decodes {
    pub(crate) fn of(name: &str, params: &CodecParameters) -> Result<Self, Phrase> {
        let unread = |error: String| {
            phrase(
                format!("this app plays no sound coded as {name} is: {error}"),
                format!("이 앱은 {name}에 담긴 소리의 형식을 재생하지 못합니다: {error}"),
            )
        };
        #[cfg(all(feature = "call", not(target_family = "wasm")))]
        if params.codec == symphonia::core::codecs::CODEC_TYPE_OPUS {
            return Ok(Self::Opus {
                decoder: crate::codec::AudioDecoder::new().map_err(unread)?,
                behind: pre_skip(params.extra_data.as_deref()),
            });
        }
        symphonia::default::get_codecs()
            .make(params, &DecoderOptions::default())
            .map(Self::Read)
            .map_err(|error| unread(error.to_string()))
    }

    /// How many samples a second it decodes to.
    #[cfg(all(target_os = "linux", feature = "call"))]
    pub(crate) fn rate(&self) -> u32 {
        match self {
            Self::Read(decoder) => decoder.last_decoded().spec().rate,
            Self::Opus { .. } => crate::codec::SAMPLE_RATE,
        }
    }

    pub(crate) fn mono(&mut self, packet: &Packet) -> Result<Option<Vec<f32>>, Error> {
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
    pub fn open(name: &str, bytes: impl Read + Send + Sync + 'static) -> Result<Self, Phrase> {
        let cut = Cut::default();
        let bytes = Bytes {
            from: bytes,
            cut: cut.clone(),
        };
        let opened = Self::told_apart(name, bytes, cut.clone());
        opened.map_err(|said| cut.why().unwrap_or(said))
    }

    fn told_apart(
        name: &str,
        bytes: impl Read + Send + Sync + 'static,
        cut: Cut,
    ) -> Result<Self, Phrase> {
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
            .map_err(|error| {
                phrase(
                    format!("{name} is no sound this app plays: {error}"),
                    format!("{name}은(는) 이 앱이 재생하는 소리 파일이 아닙니다: {error}"),
                )
            })?;
        let format = probed.format;
        let (track, params) = match format.default_track() {
            Some(track) => (track.id, track.codec_params.clone()),
            None => {
                return Err(phrase(
                    format!("{name} holds no sound"),
                    format!("{name}에 소리가 들어 있지 않습니다"),
                ));
            }
        };
        let decoder = Decodes::of(name, &params)?;
        let rate = match params.sample_rate {
            Some(rate) if rate > 0 => rate,
            _ => {
                return Err(phrase(
                    format!("{name} names no sample rate"),
                    format!("{name}에 샘플링 속도가 적혀 있지 않습니다"),
                ));
            }
        };
        Ok(Self {
            name: name.to_owned(),
            format,
            decoder,
            track,
            rate,
            cut,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn next_samples(&mut self) -> Result<Option<Vec<f32>>, Phrase> {
        match self.decoded() {
            Ok(Some(samples)) => Ok(Some(samples)),
            over => self.cut.why().map_or(over, Err),
        }
    }

    fn decoded(&mut self) -> Result<Option<Vec<f32>>, Phrase> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(error) => return Err(self.undecoded(&error)),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let samples = match self.decoder.mono(&packet) {
                Ok(samples) => samples,
                Err(error) => return Err(self.undecoded(&error)),
            };
            if samples.is_some() {
                return Ok(samples);
            }
        }
    }

    fn undecoded(&self, error: &Error) -> Phrase {
        Phrase::as_is(format!("{}: {error}", self.name))
    }
}

#[cfg(test)]
mod tests {
    use super::Sound;
    use ducktape_locale::{Told, Tongue, phrase};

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

    fn why(opened: Result<Sound, ducktape_locale::Phrase>) -> ducktape_locale::Phrase {
        let mut sound = match opened {
            Ok(sound) => sound,
            Err(why) => return why,
        };
        loop {
            match sound.next_samples() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("it was heard to its end"),
                Err(why) => return why,
            }
        }
    }

    #[test]
    fn bytes_that_are_no_sound_are_refused_in_both_languages() {
        let notes = std::io::Cursor::new(b"not a sound".to_vec());
        let why = why(Sound::open("notes.wav", notes));
        let english = why.of(Tongue::English);
        assert!(
            english.starts_with("notes.wav is no sound this app plays: "),
            "{english}"
        );
        let korean = why.of(Tongue::Korean);
        assert!(
            korean.starts_with("notes.wav은(는) 이 앱이 재생하는 소리 파일이 아닙니다: "),
            "{korean}"
        );
    }

    struct Cut;

    impl std::io::Read for Cut {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other(Told(away())))
        }
    }

    fn away() -> ducktape_locale::Phrase {
        phrase("no node is connected", "연결된 노드가 없습니다")
    }

    #[test]
    fn a_file_the_app_stopped_reading_is_refused_as_the_app_said_it() {
        use std::io::Read as _;
        assert_eq!(why(Sound::open("a.wav", Cut)), away(), "before it opens");
        let begun = std::io::Cursor::new(wave(1, 8000, &[100; 200_000])).take(200_000);
        let sound = Sound::open("a.wav", begun.chain(Cut));
        assert!(sound.is_ok(), "its head is there");
        assert_eq!(why(sound), away(), "while it plays");
    }
}
