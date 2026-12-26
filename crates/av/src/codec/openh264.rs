//! Linux: Cisco's prebuilt OpenH264, loaded from where the app put it
//! ([`super::cisco`]). The `openh264` crate checks the file's sha256
//! against the builds it knows before it loads, so a file that is not
//! Cisco's is refused. Loaded again for each encoder or decoder made (a
//! few ms: a rung change is rare), so the switch holds from the next one.
use std::ffi::c_int;
use std::ptr::null_mut;
use std::time::Duration;

use openh264::OpenH264API;
use openh264::decoder::{DecodedYUV, Decoder as Inner, DecoderConfig};
use openh264::encoder::{
    BitRate, Encoder as Session, EncoderConfig, FrameRate, FrameType, RateControlMode,
};
use openh264::formats::{BgraSliceU8, YUVBuffer, YUVSource};
use openh264_sys2::{
    DECODER_OPTION, DECODER_OPTION_END_OF_STREAM, DECODER_OPTION_NUM_OF_FRAMES_REMAINING_IN_BUFFER,
    DECODING_STATE, ENCODER_OPTION_BITRATE, ENCODER_OPTION_MAX_BITRATE, SBitrateInfo, SBufferInfo,
    SPATIAL_LAYER_0,
};

use super::{VideoPacket, Yuv, cisco};
use crate::Picture;

fn api() -> Result<OpenH264API, String> {
    let path = cisco::library()?;
    OpenH264API::from_blob_path(&path)
        .map_err(|error| format!("openh264 at {}: {error}", path.display()))
}

pub(super) struct Encoder {
    session: Session,
    bitrate: u32,
    fps: u32,
    fresh: bool,
    size: (usize, usize),
    yuv: YUVBuffer,
}

impl Encoder {
    pub(super) fn new(width: u32, height: u32, bitrate: u32, fps: u32) -> Result<Self, String> {
        Ok(Self {
            session: session(bitrate, fps)?,
            bitrate,
            fps,
            fresh: true,
            size: (width as usize, height as usize),
            yuv: YUVBuffer::new(width as usize, height as usize),
        })
    }

    pub(super) fn set_bitrate(&mut self, bitrate: u32) -> Result<(), String> {
        if self.fresh {
            self.session = session(bitrate, self.fps)?;
            self.bitrate = bitrate;
            return Ok(());
        }
        let bps = i32::try_from(bitrate).unwrap_or(i32::MAX);
        let order = match bitrate > self.bitrate {
            true => [ENCODER_OPTION_MAX_BITRATE, ENCODER_OPTION_BITRATE],
            false => [ENCODER_OPTION_BITRATE, ENCODER_OPTION_MAX_BITRATE],
        };
        for option in order {
            let mut info = SBitrateInfo {
                iLayer: SPATIAL_LAYER_0,
                iBitrate: bps,
            };
            // SAFETY: the encoder has started (not `fresh`); both options
            // read one `SBitrateInfo`, live for the call
            let code = unsafe {
                self.session
                    .raw_api()
                    .set_option(option, (&raw mut info).cast())
            };
            if code != 0 {
                return Err(format!("openh264 refused the bitrate {bitrate} ({code})"));
            }
        }
        self.bitrate = bitrate;
        Ok(())
    }

    pub(super) fn keyframe(&mut self) {
        if !self.fresh {
            self.session.force_intra_frame();
        }
    }

    pub(super) fn encode(
        &mut self,
        bgra: &[u8],
        at: Duration,
    ) -> Result<Option<VideoPacket>, String> {
        self.yuv.read_bgra8(BgraSliceU8::new(bgra, self.size));
        let taken =
            openh264::Timestamp::from_millis(u64::try_from(at.as_millis()).unwrap_or(u64::MAX));
        let stream = self
            .session
            .encode_at(&self.yuv, taken)
            .map_err(|error| format!("openh264: {error}"))?;
        self.fresh = false;
        match stream.frame_type() {
            FrameType::Skip | FrameType::Invalid => Ok(None),
            kind => Ok(Some(VideoPacket {
                data: stream.to_vec(),
                keyframe: kind == FrameType::IDR,
                at,
            })),
        }
    }
}

fn session(bitrate: u32, fps: u32) -> Result<Session, String> {
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(bitrate))
        .rate_control_mode(RateControlMode::Bitrate)
        .max_frame_rate(FrameRate::from_hz(fps as f32));
    Session::with_api_config(api()?, config).map_err(|error| format!("openh264: {error}"))
}

pub(super) struct Decoder(Inner);

impl Decoder {
    pub(super) fn new() -> Result<Self, String> {
        Inner::with_api_config(api()?, DecoderConfig::new())
            .map(Self)
            .map_err(|error| format!("openh264: {error}"))
    }

    pub(super) fn decode(&mut self, packet: &[u8]) -> Result<Option<Picture>, String> {
        let Some(yuv) = self
            .0
            .decode(packet)
            .map_err(|error| format!("openh264: {error}"))?
        else {
            return Ok(None);
        };
        Ok(Some(picture(&yuv)))
    }
}

/// Decodes a film, whose pictures come later than their packets and not always in the order they are shown, so each
/// comes with the mark its packet was given. Never set its threads: with them Cisco's build crashes.
pub(crate) struct Marked(Inner);

type Out<'a> = &'a mut dyn FnMut(u64, Yuv<'_>);

impl Marked {
    pub(crate) fn new() -> Result<Self, String> {
        Decoder::new().map(|decoder| Self(decoder.0))
    }

    pub(crate) fn decode(&mut self, packet: &[u8], mark: u64, out: Out<'_>) -> Result<(), String> {
        let length = c_int::try_from(packet.len()).map_err(|error| format!("openh264: {error}"))?;
        let mut told = SBufferInfo {
            uiInBsTimeStamp: mark,
            ..Default::default()
        };
        let mut planes = [null_mut::<u8>(); 3];
        // SAFETY: `packet` is `length` bytes, and the decoder writes one `SBufferInfo` and three pointers, all live for
        // the call
        let state = unsafe {
            self.0.raw_api().decode_frame_no_delay(
                packet.as_ptr(),
                length,
                planes.as_mut_ptr(),
                &raw mut told,
            )
        };
        self.give(state, planes, &told, out)
    }

    /// Gives the pictures still held, once every packet was decoded.
    pub(crate) fn finish(&mut self, out: Out<'_>) -> Result<(), String> {
        let (mut over, mut held): (DECODER_OPTION, DECODER_OPTION) = (1, 0);
        // SAFETY: each option is one int, live for the call
        let codes = unsafe {
            let decoder = self.0.raw_api();
            let ended = decoder.set_option(DECODER_OPTION_END_OF_STREAM, (&raw mut over).cast());
            let left = DECODER_OPTION_NUM_OF_FRAMES_REMAINING_IN_BUFFER;
            [ended, decoder.get_option(left, (&raw mut held).cast())]
        };
        if codes != [0, 0] {
            return Err(format!("openh264 did not end the film ({codes:?})"));
        }
        for _ in 0..held {
            let mut told = SBufferInfo::default();
            let mut planes = [null_mut::<u8>(); 3];
            // SAFETY: the decoder writes one `SBufferInfo` and three pointers, both live for the call
            let state =
                unsafe { (self.0.raw_api()).flush_frame(planes.as_mut_ptr(), &raw mut told) };
            self.give(state, planes, &told, out)?;
        }
        Ok(())
    }

    fn give(
        &mut self,
        state: DECODING_STATE,
        planes: [*mut u8; 3],
        told: &SBufferInfo,
        out: Out<'_>,
    ) -> Result<(), String> {
        if state != 0 {
            return Err(format!("openh264 could not decode it ({state:#x})"));
        }
        // SAFETY: the union has this one member
        let laid = unsafe { told.UsrData.sSystemBuffer };
        let sides = [laid.iWidth, laid.iHeight, laid.iStride[0], laid.iStride[1]];
        let sides = sides.map(|side| usize::try_from(side).unwrap_or(0));
        let missing = planes.iter().any(|plane| plane.is_null()) || sides.contains(&0);
        let ready = told.iBufferStatus == 1 && !missing;
        if !ready {
            return Ok(());
        }
        let [width, height, light, tint] = sides;
        let plane = |at: usize, stride: usize, width: usize, height: usize| {
            // SAFETY: a ready picture's plane is `height` rows `stride` apart, each of `width` bytes, the decoder's own
            // until its next call, which waits for `self`
            unsafe { std::slice::from_raw_parts(planes[at], stride * (height - 1) + width) }
        };
        let (across, down) = (width.div_ceil(2), height.div_ceil(2));
        let yuv = Yuv {
            width,
            height,
            planes: [
                plane(0, light, width, height),
                plane(1, tint, across, down),
                plane(2, tint, across, down),
            ],
            strides: [light, tint, tint],
        };
        out(told.uiOutYuvTimeStamp, yuv);
        Ok(())
    }
}

fn picture(yuv: &DecodedYUV) -> Picture {
    let (width, height) = yuv.dimensions();
    let mut bgra = vec![0; width * height * 4];
    yuv.write_rgba8(&mut bgra);
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Picture {
        width: width as u32,
        height: height as u32,
        bgra,
    }
}
