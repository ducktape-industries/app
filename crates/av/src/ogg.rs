//! A voice as a file: Opus packets of 20 ms, mono at 48 kHz, laid into Ogg pages as they come
//! (RFC 3533, RFC 7845), the file ending at the last sample heard.
pub(crate) const PACKET: u64 = 960;

pub(crate) const CODER_DELAY: u64 = 312;

const PAGE_PACKETS: usize = 50;
const PAGE_LACES: usize = 255;
const STREAM: u32 = 1;
const FIRST: u8 = 2;
const LAST: u8 = 4;

pub(crate) struct Ogg {
    file: Vec<u8>,
    body: Vec<u8>,
    laces: Vec<u8>,
    held: usize,
    pages: u32,
    packets: u64,
}

impl Ogg {
    pub(crate) fn new() -> Self {
        let mut ogg = Self {
            file: Vec::new(),
            body: Vec::new(),
            laces: Vec::new(),
            held: 0,
            pages: 0,
            packets: 0,
        };
        let mut head = b"OpusHead\x01\x01".to_vec();
        head.extend((CODER_DELAY as u16).to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend([0; 3]);
        ogg.lay(&head);
        ogg.page(FIRST, 0);
        let mut tags = b"OpusTags".to_vec();
        tags.extend(8u32.to_le_bytes());
        tags.extend(b"ducktape");
        tags.extend(0u32.to_le_bytes());
        ogg.lay(&tags);
        ogg.page(0, 0);
        ogg
    }

    pub(crate) fn push(&mut self, packet: &[u8]) {
        let overflows = self.laces.len() + laces(packet) > PAGE_LACES;
        let full = overflows || self.held == PAGE_PACKETS;
        if full {
            self.page(0, self.packets * PACKET);
        }
        self.lay(packet);
        self.packets += 1;
    }

    pub(crate) fn finish(mut self, samples: u64) -> Vec<u8> {
        self.page(LAST, samples + CODER_DELAY);
        self.file
    }

    fn lay(&mut self, packet: &[u8]) {
        self.laces
            .extend(std::iter::repeat_n(255, packet.len() / 255));
        self.laces.push((packet.len() % 255) as u8);
        self.body.extend(packet);
        self.held += 1;
    }

    fn page(&mut self, flags: u8, granule: u64) {
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend(granule.to_le_bytes());
        page.extend(STREAM.to_le_bytes());
        page.extend(self.pages.to_le_bytes());
        page.extend([0; 4]);
        page.push(self.laces.len() as u8);
        page.append(&mut self.laces);
        page.append(&mut self.body);
        let sum = checksum(&page);
        page[22..26].copy_from_slice(&sum.to_le_bytes());
        self.file.append(&mut page);
        self.pages += 1;
        self.held = 0;
    }
}

fn laces(packet: &[u8]) -> usize {
    packet.len() / 255 + 1
}

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut at = 0;
    while at < 256 {
        let mut sum = (at as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            sum = match sum >> 31 {
                0 => sum << 1,
                _ => sum << 1 ^ 0x04c1_1db7,
            };
            bit += 1;
        }
        table[at] = sum;
        at += 1;
    }
    table
};

fn checksum(page: &[u8]) -> u32 {
    page.iter().fold(0, |sum, byte| {
        sum << 8 ^ TABLE[usize::from((sum >> 24) as u8 ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::formats::{FormatOptions, FormatReader};
    use symphonia::core::io::{MediaSourceStream, ReadOnlySource};

    const ONE_FRAME_OF_20_MS: u8 = 9 << 3;

    #[test]
    fn every_packet_comes_back_from_the_pages_it_was_laid_in() {
        let packets: Vec<Vec<u8>> = [1usize, 254, 255, 256, 510, 1276]
            .into_iter()
            .chain(std::iter::repeat_n(1276, 90))
            .chain(std::iter::repeat_n(80, 130))
            .enumerate()
            .map(|(at, size)| {
                let mut packet = vec![at as u8; size];
                packet[0] = ONE_FRAME_OF_20_MS;
                packet
            })
            .collect();
        let mut ogg = Ogg::new();
        for packet in &packets {
            ogg.push(packet);
        }
        let samples = packets.len() as u64 * PACKET - CODER_DELAY - 100;
        let file = ogg.finish(samples);
        let source = MediaSourceStream::new(
            Box::new(ReadOnlySource::new(std::io::Cursor::new(file))),
            Default::default(),
        );
        let options = FormatOptions::default();
        let mut read =
            symphonia::default::formats::OggReader::try_new(source, &options).expect("an Ogg file");
        let track = &read.default_track().expect("a track").codec_params;
        assert_eq!(track.sample_rate, Some(48_000));
        assert_eq!(track.delay, Some(CODER_DELAY as u32));
        for (at, packet) in packets.iter().enumerate() {
            let back = read.next_packet().expect("a packet");
            assert_eq!(back.buf(), &packet[..], "packet {at}");
        }
        assert!(read.next_packet().is_err(), "nothing past the last");
    }
}
