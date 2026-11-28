//! Spec 019: minimal ISO-BMFF (MP4) writer for one VP9 video track.
//!
//! Layout: `ftyp`, `mdat` (samples streamed as they are encoded, its size patched at the
//! end) and `moov` last. One chunk holds every sample (`stsc` with a single entry and one
//! `stco` offset), the sample table carries variable durations (`stts`, VFR with the real
//! capture timestamps, timescale 1000) and keyframes (`stss`). VP9 uses the `vp09` sample
//! entry with a `vpcC` box (VP Codec ISO Media File Format Binding v1.0). The moov is not
//! moved to the front (no second pass over the file); players read it with a seek, which
//! local files and HTTP range requests support. No dependencies: the boxes are a few
//! hundred bytes and fully unit tested.

use std::io::{self, Seek, SeekFrom, Write};

/// Movie and media timescale: milliseconds, like the WebM timeline.
pub const MP4_TIMESCALE: u32 = 1_000;

/// `vpcC` fields for 8-bit 4:2:0 BT.709 limited range (what the recorder encodes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vp9Params {
    pub profile: u8,
    pub level: u8,
    pub bit_depth: u8,
    /// 1 = 4:2:0 colocated with luma (0,0).
    pub chroma_subsampling: u8,
    pub full_range: bool,
    pub colour_primaries: u8,
    pub transfer_characteristics: u8,
    pub matrix_coefficients: u8,
}
impl Vp9Params {
    /// Profile 0, 8-bit, BT.709, the level from the picture size and frame rate.
    pub fn bt709(width: u32, height: u32, fps: u32) -> Self {
        Self {
            profile: 0,
            level: vp9_level(width, height, fps),
            bit_depth: 8,
            chroma_subsampling: 1,
            full_range: false,
            colour_primaries: 1,
            transfer_characteristics: 1,
            matrix_coefficients: 1,
        }
    }
}

/// VP9 level (`10` = 1.0 ... `62` = 6.2) for the luma sample rate, from the VP9 levels
/// table (max luma picture size and sample rate).
pub fn vp9_level(width: u32, height: u32, fps: u32) -> u8 {
    let picture = u64::from(width) * u64::from(height);
    let rate = picture * u64::from(fps.max(1));
    const LEVELS: [(u8, u64, u64); 14] = [
        (10, 36_864, 829_440),
        (11, 73_728, 2_764_800),
        (20, 122_880, 4_608_000),
        (21, 245_760, 9_216_000),
        (30, 552_960, 20_736_000),
        (31, 983_040, 36_864_000),
        (40, 2_228_224, 83_558_400),
        (41, 2_228_224, 160_432_128),
        (50, 8_912_896, 311_951_360),
        (51, 8_912_896, 588_251_136),
        (52, 8_912_896, 1_176_502_272),
        (60, 35_651_584, 1_176_502_272),
        (61, 35_651_584, 2_353_004_544),
        (62, 35_651_584, 4_706_009_088),
    ];
    LEVELS
        .iter()
        .find(|(_, max_picture, max_rate)| picture <= *max_picture && rate <= *max_rate)
        .map_or(62, |(level, _, _)| *level)
}

/// Upper bound of the `moov` size for `samples` samples (fixed boxes + 16 bytes per
/// sample: `stsz`, worst-case `stts` and `stss`), so the quota keeps room for the index.
pub fn mp4_index_estimate(samples: u64) -> u64 {
    2_048 + 16 * samples
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    size: u32,
    ts_ms: u64,
    key: bool,
}

/// Streaming writer: [`Mp4Writer::new`] writes `ftyp` and opens `mdat`,
/// [`Mp4Writer::add_sample`] appends one encoded frame, [`Mp4Writer::finish`] patches the
/// `mdat` size and appends `moov`.
pub struct Mp4Writer<W: Write + Seek> {
    out: W,
    width: u32,
    height: u32,
    params: Vp9Params,
    mdat_start: u64,
    data_bytes: u64,
    samples: Vec<Sample>,
}

impl<W: Write + Seek> Mp4Writer<W> {
    pub fn new(mut out: W, width: u32, height: u32, params: Vp9Params) -> io::Result<Self> {
        let mut ftyp = Vec::new();
        ftyp.extend_from_slice(b"isom");
        ftyp.extend_from_slice(&0x200u32.to_be_bytes());
        for brand in [b"isom", b"iso6", b"mp41"] {
            ftyp.extend_from_slice(brand);
        }
        out.write_all(&boxed(b"ftyp", &ftyp))?;
        let mdat_start = out.stream_position()?;
        // Size placeholder, patched by `finish` (32-bit: recordings are at most 2 GiB).
        out.write_all(&8u32.to_be_bytes())?;
        out.write_all(b"mdat")?;
        Ok(Self {
            out,
            width,
            height,
            params,
            mdat_start,
            data_bytes: 0,
            samples: Vec::new(),
        })
    }

    /// Bytes written so far (header + samples), what the quota compares.
    pub fn bytes(&self) -> u64 {
        self.mdat_start + 8 + self.data_bytes
    }

    pub fn samples(&self) -> usize {
        self.samples.len()
    }

    /// One encoded frame at `ts_ms` (strictly increasing; an equal or older timestamp is
    /// moved 1 ms after the previous sample).
    pub fn add_sample(&mut self, data: &[u8], ts_ms: u64, key: bool) -> io::Result<()> {
        let size = u32::try_from(data.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "sample too large"))?;
        if self.data_bytes + u64::from(size) + 8 > u64::from(u32::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "mdat would exceed 4 GiB",
            ));
        }
        let ts_ms = match self.samples.last() {
            Some(last) if ts_ms <= last.ts_ms => last.ts_ms + 1,
            _ => ts_ms,
        };
        self.out.write_all(data)?;
        self.data_bytes += u64::from(size);
        self.samples.push(Sample { size, ts_ms, key });
        Ok(())
    }

    /// Duration declared for `last_duration_ms` on the final sample, in ms.
    pub fn duration_ms(&self, last_duration_ms: u32) -> u64 {
        match (self.samples.first(), self.samples.last()) {
            (Some(first), Some(last)) => last.ts_ms - first.ts_ms + u64::from(last_duration_ms),
            _ => 0,
        }
    }

    /// Patch the `mdat` size, append `moov` and return the writer (flushed).
    pub fn finish(mut self, last_duration_ms: u32) -> io::Result<W> {
        let end = self.out.stream_position()?;
        let mdat_size = (end - self.mdat_start) as u32;
        self.out.seek(SeekFrom::Start(self.mdat_start))?;
        self.out.write_all(&mdat_size.to_be_bytes())?;
        self.out.seek(SeekFrom::Start(end))?;
        let moov = self.moov(last_duration_ms.max(1));
        self.out.write_all(&moov)?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn durations(&self, last_duration_ms: u32) -> Vec<u32> {
        let mut durations: Vec<u32> = self
            .samples
            .windows(2)
            .map(|pair| (pair[1].ts_ms - pair[0].ts_ms).min(u64::from(u32::MAX)) as u32)
            .collect();
        if !self.samples.is_empty() {
            durations.push(last_duration_ms);
        }
        durations
    }

    fn moov(&self, last_duration_ms: u32) -> Vec<u8> {
        let duration = self.duration_ms(last_duration_ms).min(u64::from(u32::MAX)) as u32;
        let mut moov = Vec::new();
        moov.extend(mvhd(duration));
        let mut trak = tkhd(duration, self.width, self.height);
        let mut mdia = full_box(b"mdhd", 0, 0, &{
            let mut body = Vec::new();
            body.extend_from_slice(&[0; 8]); // creation/modification
            body.extend_from_slice(&MP4_TIMESCALE.to_be_bytes());
            body.extend_from_slice(&duration.to_be_bytes());
            body.extend_from_slice(&0x55C4u16.to_be_bytes()); // language "und"
            body.extend_from_slice(&[0, 0]);
            body
        });
        mdia.extend(full_box(b"hdlr", 0, 0, &{
            let mut body = vec![0; 4];
            body.extend_from_slice(b"vide");
            body.extend_from_slice(&[0; 12]);
            body.extend_from_slice(b"VideoHandler\0");
            body
        }));
        let mut minf = full_box(b"vmhd", 0, 1, &[0; 8]);
        minf.extend(boxed(
            b"dinf",
            &full_box(b"dref", 0, 0, &{
                let mut body = 1u32.to_be_bytes().to_vec();
                body.extend(full_box(b"url ", 0, 1, &[]));
                body
            }),
        ));
        minf.extend(boxed(b"stbl", &self.stbl(last_duration_ms)));
        mdia.extend(boxed(b"minf", &minf));
        trak.extend(boxed(b"mdia", &mdia));
        moov.extend(boxed(b"trak", &trak));
        boxed(b"moov", &moov)
    }

    fn stbl(&self, last_duration_ms: u32) -> Vec<u8> {
        let mut stbl = full_box(b"stsd", 0, 0, &{
            let mut body = 1u32.to_be_bytes().to_vec();
            body.extend(self.vp09());
            body
        });
        // stts: run-length of equal durations.
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for duration in self.durations(last_duration_ms) {
            match runs.last_mut() {
                Some((count, value)) if *value == duration => *count += 1,
                _ => runs.push((1, duration)),
            }
        }
        stbl.extend(full_box(b"stts", 0, 0, &{
            let mut body = (runs.len() as u32).to_be_bytes().to_vec();
            for (count, value) in runs {
                body.extend_from_slice(&count.to_be_bytes());
                body.extend_from_slice(&value.to_be_bytes());
            }
            body
        }));
        let keys: Vec<u32> = self
            .samples
            .iter()
            .enumerate()
            .filter(|(_, sample)| sample.key)
            .map(|(index, _)| index as u32 + 1)
            .collect();
        if keys.len() != self.samples.len() {
            stbl.extend(full_box(b"stss", 0, 0, &{
                let mut body = (keys.len() as u32).to_be_bytes().to_vec();
                for key in keys {
                    body.extend_from_slice(&key.to_be_bytes());
                }
                body
            }));
        }
        let count = self.samples.len() as u32;
        stbl.extend(full_box(b"stsc", 0, 0, &{
            let mut body = Vec::new();
            if count > 0 {
                body.extend_from_slice(&1u32.to_be_bytes());
                for value in [1u32, count, 1] {
                    body.extend_from_slice(&value.to_be_bytes());
                }
            } else {
                body.extend_from_slice(&0u32.to_be_bytes());
            }
            body
        }));
        stbl.extend(full_box(b"stsz", 0, 0, &{
            let mut body = 0u32.to_be_bytes().to_vec();
            body.extend_from_slice(&count.to_be_bytes());
            for sample in &self.samples {
                body.extend_from_slice(&sample.size.to_be_bytes());
            }
            body
        }));
        let data_start = (self.mdat_start + 8) as u32;
        stbl.extend(full_box(b"stco", 0, 0, &{
            let chunks = u32::from(count > 0);
            let mut body = chunks.to_be_bytes().to_vec();
            if chunks == 1 {
                body.extend_from_slice(&data_start.to_be_bytes());
            }
            body
        }));
        stbl
    }

    fn vp09(&self) -> Vec<u8> {
        let mut body = vec![0; 6];
        body.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
        body.extend_from_slice(&[0; 16]); // pre_defined/reserved
        body.extend_from_slice(&(self.width as u16).to_be_bytes());
        body.extend_from_slice(&(self.height as u16).to_be_bytes());
        body.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi
        body.extend_from_slice(&0x0048_0000u32.to_be_bytes());
        body.extend_from_slice(&[0; 4]);
        body.extend_from_slice(&1u16.to_be_bytes()); // frame_count
        let mut compressor = [0u8; 32];
        let name = b"Nautaz VP9";
        compressor[0] = name.len() as u8;
        compressor[1..=name.len()].copy_from_slice(name);
        body.extend_from_slice(&compressor);
        body.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
        body.extend_from_slice(&(-1i16).to_be_bytes());
        let p = self.params;
        let vpcc = [
            p.profile,
            p.level,
            (p.bit_depth << 4) | (p.chroma_subsampling << 1) | u8::from(p.full_range),
            p.colour_primaries,
            p.transfer_characteristics,
            p.matrix_coefficients,
            0,
            0, // codecInitializationDataSize
        ];
        body.extend(full_box(b"vpcC", 1, 0, &vpcc));
        boxed(b"vp09", &body)
    }
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

fn full_box(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut content = Vec::with_capacity(body.len() + 4);
    content.push(version);
    content.extend_from_slice(&flags.to_be_bytes()[1..]);
    content.extend_from_slice(body);
    boxed(kind, &content)
}

const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn mvhd(duration: u32) -> Vec<u8> {
    let mut body = vec![0; 8];
    body.extend_from_slice(&MP4_TIMESCALE.to_be_bytes());
    body.extend_from_slice(&duration.to_be_bytes());
    body.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    body.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
    body.extend_from_slice(&[0; 10]);
    for value in MATRIX {
        body.extend_from_slice(&value.to_be_bytes());
    }
    body.extend_from_slice(&[0; 24]);
    body.extend_from_slice(&2u32.to_be_bytes()); // next_track_ID
    full_box(b"mvhd", 0, 0, &body)
}

fn tkhd(duration: u32, width: u32, height: u32) -> Vec<u8> {
    let mut body = vec![0; 8];
    body.extend_from_slice(&1u32.to_be_bytes()); // track_ID
    body.extend_from_slice(&[0; 4]);
    body.extend_from_slice(&duration.to_be_bytes());
    body.extend_from_slice(&[0; 8]);
    body.extend_from_slice(&[0; 4]); // layer, alternate_group
    body.extend_from_slice(&[0; 4]); // volume 0 (video), reserved
    for value in MATRIX {
        body.extend_from_slice(&value.to_be_bytes());
    }
    body.extend_from_slice(&(width << 16).to_be_bytes());
    body.extend_from_slice(&(height << 16).to_be_bytes());
    // Flags: enabled | in movie | in preview.
    full_box(b"tkhd", 0, 0x7, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// (type, payload) of the boxes in `data`.
    fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 8 <= data.len() {
            let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            assert!(
                size >= 8 && at + size <= data.len(),
                "bad box at {at}: {size}"
            );
            let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
            out.push((kind, &data[at + 8..at + size]));
            at += size;
        }
        assert_eq!(at, data.len(), "trailing bytes");
        out
    }

    fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
        let (first, rest) = path.split_first().unwrap();
        let payload = boxes(data)
            .into_iter()
            .find(|(kind, _)| kind == *first)
            .unwrap_or_else(|| panic!("no {}", String::from_utf8_lossy(*first)))
            .1;
        if rest.is_empty() {
            payload
        } else {
            find(payload, rest)
        }
    }

    fn u32_at(data: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(data[at..at + 4].try_into().unwrap())
    }

    fn sample_file() -> Vec<u8> {
        let mut writer = Mp4Writer::new(
            Cursor::new(Vec::new()),
            1280,
            800,
            Vp9Params::bt709(1280, 800, 10),
        )
        .unwrap();
        writer.add_sample(&[1; 100], 0, true).unwrap();
        writer.add_sample(&[2; 50], 100, false).unwrap();
        writer.add_sample(&[3; 60], 200, false).unwrap();
        writer.add_sample(&[4; 70], 1_500, true).unwrap();
        assert_eq!(writer.duration_ms(100), 1_600);
        writer.finish(100).unwrap().into_inner()
    }

    #[test]
    fn s019_mp4_layout_is_ftyp_mdat_moov() {
        let file = sample_file();
        let top: Vec<[u8; 4]> = boxes(&file).iter().map(|(kind, _)| *kind).collect();
        assert_eq!(top, [*b"ftyp", *b"mdat", *b"moov"]);
        let mdat = find(&file, &[b"mdat"]);
        assert_eq!(mdat.len(), 280);
        assert_eq!(&mdat[..3], &[1, 1, 1]);
        let mvhd = find(&file, &[b"moov", b"mvhd"]);
        assert_eq!(u32_at(mvhd, 12), MP4_TIMESCALE);
        assert_eq!(u32_at(mvhd, 16), 1_600);
        let tkhd = find(&file, &[b"moov", b"trak", b"tkhd"]);
        assert_eq!(u32_at(tkhd, 76), 1280 << 16);
        assert_eq!(u32_at(tkhd, 80), 800 << 16);
    }

    #[test]
    fn s019_mp4_sample_table_has_vfr_durations_keys_and_offsets() {
        let file = sample_file();
        let stbl = find(&file, &[b"moov", b"trak", b"mdia", b"minf", b"stbl"]);
        let stts = find(stbl, &[b"stts"]);
        // (2 x 100 ms), (1 x 1300 ms), (1 x 100 ms)
        assert_eq!(u32_at(stts, 4), 3);
        assert_eq!(
            [
                u32_at(stts, 8),
                u32_at(stts, 12),
                u32_at(stts, 16),
                u32_at(stts, 20)
            ],
            [2, 100, 1, 1_300]
        );
        let stss = find(stbl, &[b"stss"]);
        assert_eq!(
            [u32_at(stss, 4), u32_at(stss, 8), u32_at(stss, 12)],
            [2, 1, 4]
        );
        let stsz = find(stbl, &[b"stsz"]);
        assert_eq!(u32_at(stsz, 8), 4);
        assert_eq!(u32_at(stsz, 12), 100);
        let stco = find(stbl, &[b"stco"]);
        let offset = u32_at(stco, 8) as usize;
        assert_eq!(&file[offset..offset + 100], &[1; 100]);
        let stsc = find(stbl, &[b"stsc"]);
        assert_eq!([u32_at(stsc, 4), u32_at(stsc, 12)], [1, 4]);
    }

    #[test]
    fn s019_mp4_vp09_entry_and_vpcc() {
        let file = sample_file();
        let stsd = find(
            &file,
            &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"],
        );
        assert_eq!(u32_at(stsd, 4), 1);
        let entry = &stsd[8..];
        assert_eq!(&entry[4..8], b"vp09");
        let vp09 = find(entry, &[b"vp09"]);
        assert_eq!(u16::from_be_bytes([vp09[24], vp09[25]]), 1280);
        assert_eq!(u16::from_be_bytes([vp09[26], vp09[27]]), 800);
        let vpcc = find(&vp09[78..], &[b"vpcC"]);
        assert_eq!(vpcc[0], 1, "vpcC version 1");
        assert_eq!(&vpcc[4..12], &[0, 40, 0x82, 1, 1, 1, 0, 0]);
        let hdlr = find(&file, &[b"moov", b"trak", b"mdia", b"hdlr"]);
        assert_eq!(&hdlr[8..12], b"vide");
    }

    #[test]
    fn s019_mp4_timestamps_strictly_increase_and_keyframes_only_omit_stss() {
        let mut writer = Mp4Writer::new(
            Cursor::new(Vec::new()),
            64,
            48,
            Vp9Params::bt709(64, 48, 30),
        )
        .unwrap();
        writer.add_sample(&[0; 4], 10, true).unwrap();
        writer.add_sample(&[0; 4], 10, true).unwrap();
        assert_eq!(writer.samples(), 2);
        assert_eq!(writer.bytes(), 28 + 8 + 8);
        let file = writer.finish(33).unwrap().into_inner();
        let stbl = find(&file, &[b"moov", b"trak", b"mdia", b"minf", b"stbl"]);
        assert!(boxes(stbl).iter().all(|(kind, _)| kind != b"stss"));
        let stts = find(stbl, &[b"stts"]);
        assert_eq!([u32_at(stts, 8), u32_at(stts, 12)], [1, 1]);
        let empty = Mp4Writer::new(
            Cursor::new(Vec::new()),
            64,
            48,
            Vp9Params::bt709(64, 48, 30),
        )
        .unwrap()
        .finish(1)
        .unwrap()
        .into_inner();
        assert_eq!(boxes(&empty).len(), 3);
    }

    #[test]
    fn s019_index_estimate_bounds_the_real_moov() {
        let mut writer = Mp4Writer::new(
            Cursor::new(Vec::new()),
            64,
            48,
            Vp9Params::bt709(64, 48, 30),
        )
        .unwrap();
        for n in 0..500u64 {
            writer
                .add_sample(&[0; 2], n * 33 + n % 7, n % 3 == 0)
                .unwrap();
        }
        let data_end = writer.bytes();
        let file = writer.finish(33).unwrap().into_inner();
        let moov = file.len() as u64 - data_end;
        assert!(moov <= mp4_index_estimate(500), "{moov}");
    }

    #[test]
    fn s019_vp9_levels() {
        assert_eq!(vp9_level(1280, 800, 10), 40);
        assert_eq!(vp9_level(1280, 720, 30), 31);
        assert_eq!(vp9_level(1920, 1080, 30), 40);
        assert_eq!(vp9_level(256, 144, 10), 10);
        assert_eq!(vp9_level(320, 180, 10), 11);
        assert_eq!(vp9_level(8192, 8192, 120), 62);
    }
}
