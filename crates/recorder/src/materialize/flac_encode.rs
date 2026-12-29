use std::{
    io::{Seek, SeekFrom, Write},
    path::Path,
};

use flacenc::{
    bitsink::{BitSink, ByteSink},
    component::{BitRepr, StreamInfo},
    error::Verify,
    source::Fill,
};
use md5::Md5;
use sha2::Digest;
use voxi_storage::sync_file;

use super::{
    fs_verify::{
        create_private_file, hash_reader, open_no_follow, verify_identity, verify_regular_file,
        HashingReader, RoleFormat, SegmentRecord,
    },
    MaterializeError, MaterializedArtifact,
};

pub(super) const MIN_FLAC_BLOCK: usize = 64;
pub(super) const TARGET_FLAC_BLOCK: usize = 4096;

/// FLAC metadata block type tag for `STREAMINFO`, per the format
/// specification (<https://xiph.org/flac/format.html#metadata_block_streaminfo>).
/// This is stable, spec-mandated data, not a `flacenc`-internal detail.
const STREAMINFO_BLOCK_TYPE: u8 = 0;

/// Decodes ordered FLAC segments on demand, one segment at a time.
///
/// Only one segment's decoded PCM is ever resident in memory: segments are
/// bounded in length by the recorder's spool, so this keeps materialization
/// memory bounded regardless of how long the overall recording is.
pub(super) struct SegmentFeed<'a> {
    root: &'a Path,
    relative_paths: &'a [String],
    records: &'a [SegmentRecord],
    next_index: usize,
    current: Vec<i32>,
    cursor: usize,
    channels: usize,
}

impl<'a> SegmentFeed<'a> {
    pub(super) fn new(
        root: &'a Path,
        relative_paths: &'a [String],
        records: &'a [SegmentRecord],
        channels: usize,
    ) -> Self {
        Self {
            root,
            relative_paths,
            records,
            next_index: 0,
            current: Vec::new(),
            cursor: 0,
            channels,
        }
    }

    pub(super) fn take_frames(&mut self, want_frames: usize) -> Result<Vec<i32>, MaterializeError> {
        let want_samples = want_frames
            .checked_mul(self.channels)
            .ok_or(MaterializeError::Overflow)?;
        let mut out = Vec::with_capacity(want_samples);
        while out.len() < want_samples {
            if self.cursor >= self.current.len() && !self.advance_segment()? {
                return Err(MaterializeError::Decode);
            }
            let available = self.current.len() - self.cursor;
            let needed = want_samples - out.len();
            let take = available.min(needed);
            out.extend_from_slice(&self.current[self.cursor..self.cursor + take]);
            self.cursor += take;
        }
        Ok(out)
    }

    fn advance_segment(&mut self) -> Result<bool, MaterializeError> {
        if self.next_index >= self.relative_paths.len() {
            return Ok(false);
        }
        let index = self.next_index;
        let path = self.root.join(&self.relative_paths[index]);
        let expected = *self
            .records
            .get(index)
            .ok_or(MaterializeError::SourceMutated)?;
        self.next_index += 1;

        let stat_meta = verify_regular_file(&path)?;
        if stat_meta != expected.identity {
            return Err(MaterializeError::SourceMutated);
        }
        let file = open_no_follow(&path).map_err(|_| MaterializeError::Io)?;
        verify_identity(&file, &expected.identity)?;

        // Stream-hash the exact bytes fed to the decoder so an A->B->A swap
        // during decode can never inject unverified audio.
        let mut reader = claxon::FlacReader::new(HashingReader::new(file))
            .map_err(|_| MaterializeError::Decode)?;
        let declared = reader.streaminfo().samples;
        let mut samples = Vec::new();
        for sample in reader.samples() {
            samples.push(sample.map_err(|_| MaterializeError::Decode)?);
        }
        let mut hashing = reader.into_inner();
        hashing.drain_to_eof()?;
        let (read_bytes, actual_sha256, file) = hashing.finalize();
        verify_identity(&file, &expected.identity)?;
        if read_bytes != expected.identity.len || actual_sha256 != expected.sha256 {
            return Err(MaterializeError::SourceMutated);
        }

        if self.channels == 0 || samples.len() % self.channels != 0 {
            return Err(MaterializeError::Decode);
        }
        if let Some(limit) = declared {
            let limit_samples = usize::try_from(limit)
                .ok()
                .and_then(|frames| frames.checked_mul(self.channels))
                .ok_or(MaterializeError::Overflow)?;
            if limit_samples > samples.len() {
                return Err(MaterializeError::Decode);
            }
            // Ignore any trailing padding beyond the encoder-declared true length.
            samples.truncate(limit_samples);
        }
        self.current = samples;
        self.cursor = 0;
        Ok(true)
    }
}

/// Splits `total_frames` into RFC 9639 fixed-blocksize FLAC block lengths:
/// every non-final block is strictly `TARGET_FLAC_BLOCK` (4096 frames), and
/// the final block holds the remaining `1..=TARGET_FLAC_BLOCK` frames
/// (including `1..=63`-frame single-block tracks).
pub(super) fn block_plan(total_frames: usize) -> Result<Vec<usize>, MaterializeError> {
    if total_frames == 0 {
        return Ok(Vec::new());
    }
    let mut blocks = Vec::with_capacity(total_frames.div_ceil(TARGET_FLAC_BLOCK));
    let mut remaining = total_frames;
    while remaining > TARGET_FLAC_BLOCK {
        blocks.push(TARGET_FLAC_BLOCK);
        remaining -= TARGET_FLAC_BLOCK;
    }
    blocks.push(remaining);
    Ok(blocks)
}

/// Blocks handed to each encoding worker per batch. A batch is the only PCM
/// held in memory at once: with 4096-frame stereo blocks this is about
/// 256 KiB per worker.
const BLOCKS_PER_WORKER: usize = 8;

/// Encoding is the dominant cost of materialization, and every FLAC frame
/// encodes independently, so frames are spread over the available cores.
pub(super) fn encode_workers() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

/// Encodes consecutive blocks into fixed-size FLAC frame bytes numbered from
/// `first_frame_number`, in order. Blocks shorter than `flacenc`'s 64-frame
/// floor (only possible for the final block) are emitted as RFC 9639 verbatim
/// fixed-blocksize frames so audio is never padded with silence.
pub(super) fn encode_frames(
    config: &flacenc::error::Verified<flacenc::config::Encoder>,
    stream_info: &StreamInfo,
    channels: usize,
    blocks: &[Vec<i32>],
    first_frame_number: usize,
    workers: usize,
) -> Result<Vec<Vec<u8>>, MaterializeError> {
    let encode_one = |offset: usize, samples: &Vec<i32>| -> Result<Vec<u8>, MaterializeError> {
        let block_len = samples
            .len()
            .checked_div(channels)
            .ok_or(MaterializeError::Encode)?;
        let frame_number = first_frame_number
            .checked_add(offset)
            .ok_or(MaterializeError::Overflow)?;
        if block_len < flacenc::constant::MIN_BLOCK_SIZE {
            return encode_verbatim_fixed_frame(
                samples,
                channels,
                block_len,
                frame_number,
                stream_info,
            );
        }
        let mut framebuf = flacenc::source::FrameBuf::with_size(channels, block_len)
            .map_err(|_| MaterializeError::Encode)?;
        framebuf
            .fill_interleaved(samples)
            .map_err(|_| MaterializeError::Encode)?;
        let frame = flacenc::encode_fixed_size_frame(config, &framebuf, frame_number, stream_info)
            .map_err(|_| MaterializeError::Encode)?;
        let mut sink = ByteSink::new();
        frame
            .write(&mut sink)
            .map_err(|_| MaterializeError::Encode)?;
        Ok(sink.as_slice().to_vec())
    };
    voxi_storage::map_indexed_in_parallel(
        blocks,
        workers,
        || MaterializeError::Encode,
        |offset, samples| encode_one(offset, samples),
    )
}

fn encode_utf8_frame_number(out: &mut Vec<u8>, n: u32) {
    let v = n as u64;
    if v < 0x80 {
        out.push(v as u8);
    } else if v < 0x800 {
        out.push(0xC0 | ((v >> 6) as u8));
        out.push(0x80 | ((v & 0x3F) as u8));
    } else if v < 0x1_0000 {
        out.push(0xE0 | ((v >> 12) as u8));
        out.push(0x80 | (((v >> 6) & 0x3F) as u8));
        out.push(0x80 | ((v & 0x3F) as u8));
    } else if v < 0x20_0000 {
        out.push(0xF0 | ((v >> 18) as u8));
        out.push(0x80 | (((v >> 12) & 0x3F) as u8));
        out.push(0x80 | (((v >> 6) & 0x3F) as u8));
        out.push(0x80 | ((v & 0x3F) as u8));
    } else if v < 0x400_0000 {
        out.push(0xF8 | ((v >> 24) as u8));
        out.push(0x80 | (((v >> 18) & 0x3F) as u8));
        out.push(0x80 | (((v >> 12) & 0x3F) as u8));
        out.push(0x80 | (((v >> 6) & 0x3F) as u8));
        out.push(0x80 | ((v & 0x3F) as u8));
    } else {
        out.push(0xFC | ((v >> 30) as u8));
        out.push(0x80 | (((v >> 24) & 0x3F) as u8));
        out.push(0x80 | (((v >> 18) & 0x3F) as u8));
        out.push(0x80 | (((v >> 12) & 0x3F) as u8));
        out.push(0x80 | (((v >> 6) & 0x3F) as u8));
        out.push(0x80 | ((v & 0x3F) as u8));
    }
}

fn flac_crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in bytes {
        crc ^= b;
        for _ in 0..8 {
            if crc & 0x80 != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn flac_crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x8005;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

pub(super) fn encode_verbatim_fixed_frame(
    samples: &[i32],
    channels: usize,
    block_len: usize,
    frame_number: usize,
    stream_info: &StreamInfo,
) -> Result<Vec<u8>, MaterializeError> {
    if block_len == 0 || block_len > 256 || channels == 0 || channels > 8 {
        return Err(MaterializeError::Encode);
    }
    if frame_number >= (1usize << 31) || samples.len() != block_len * channels {
        return Err(MaterializeError::Encode);
    }
    if stream_info.sample_rate() == 0 {
        return Err(MaterializeError::Encode);
    }
    // RFC 9639 §9.1.3: 0b0000 means "get sample rate from STREAMINFO", which is
    // valid for every sample rate (including >65.5 kHz) and matches flacenc.
    const SR_CODE_FROM_STREAMINFO: u8 = 0b0000;
    let bps = stream_info.bits_per_sample();
    let bps_code: u8 = match bps {
        8 => 0b001,
        12 => 0b010,
        16 => 0b100,
        20 => 0b101,
        24 => 0b110,
        _ => 0b000,
    };
    if !matches!(bps, 8 | 16 | 24) {
        return Err(MaterializeError::Encode);
    }

    let mut out = Vec::with_capacity(16 + block_len * channels * (bps / 8));
    // Sync code (14 bits) + reserved 0 + blocking_strategy = 0 (fixed-blocksize).
    out.push(0xFF);
    out.push(0xF8);
    // Block size code 0b0110 (8-bit n-1 follows) + sample rate code (from STREAMINFO).
    out.push((0b0110 << 4) | SR_CODE_FROM_STREAMINFO);
    // Independent channel assignment (channels - 1) + sample size code + reserved 0.
    out.push((((channels - 1) as u8) << 4) | (bps_code << 1));
    encode_utf8_frame_number(&mut out, frame_number as u32);
    out.push((block_len - 1) as u8);
    let crc8 = flac_crc8(&out);
    out.push(crc8);

    // Byte-aligned verbatim subframes (0 wasted bits, subframe type 0b000001 -> 0x02).
    for ch in 0..channels {
        out.push(0x02);
        for f in 0..block_len {
            let s = samples[f * channels + ch];
            match bps {
                8 => out.push(s as i8 as u8),
                16 => out.extend_from_slice(&(s as i16).to_be_bytes()),
                24 => {
                    let be = s.to_be_bytes();
                    out.extend_from_slice(&be[1..4]);
                }
                _ => unreachable!(),
            }
        }
    }

    let crc16 = flac_crc16(&out);
    out.extend_from_slice(&crc16.to_be_bytes());
    Ok(out)
}

/// Writes the FLAC magic and the (fixed 34-byte) `STREAMINFO` metadata
/// block. `STREAMINFO` is always the sole, last metadata block this
/// materializer emits, so it is always tagged `is_last`. Since its encoded
/// size never depends on field values, this is called twice: once to
/// reserve/placeholder the header before any frame is written, and once
/// more at the end to patch it in place with final statistics.
pub(super) fn write_flac_header(
    sink: &mut ByteSink,
    info: &StreamInfo,
) -> Result<(), MaterializeError> {
    sink.write_bytes_aligned(&[0x66, 0x4c, 0x61, 0x43]) // "fLaC"
        .map_err(|_| MaterializeError::Encode)?;
    let block_type: u8 = STREAMINFO_BLOCK_TYPE | 0x80; // is_last = true
    sink.write(block_type)
        .map_err(|_| MaterializeError::Encode)?;
    let data_size = u32::try_from(info.count_bits() / 8).map_err(|_| MaterializeError::Encode)?;
    sink.write_lsbs(data_size, 24)
        .map_err(|_| MaterializeError::Encode)?;
    info.write(sink).map_err(|_| MaterializeError::Encode)?;
    Ok(())
}

/// Encodes one role's ordered segments into a canonical FLAC file, writing
/// each encoded frame to disk immediately after encoding it.
///
/// Memory is bounded by exactly one PCM block (via [`SegmentFeed`]) and one
/// encoded frame's bytes at a time -- the whole re-encoded track is never
/// buffered as a `flacenc::component::Stream` (which internally accumulates
/// every `Frame` in a `Vec`). The `STREAMINFO` header is written as a
/// placeholder up front, then patched in place with final block/frame-size
/// bounds, total sample count, and a real PCM MD5 once every frame has
/// already been flushed to disk.
pub(super) fn encode_role(
    root: &Path,
    relative_paths: &[String],
    records: &[SegmentRecord],
    format: &RoleFormat,
    total_frames: u64,
    output_path: &Path,
    canonical_name: &'static str,
) -> Result<MaterializedArtifact, MaterializeError> {
    let channels = usize::try_from(format.channels).map_err(|_| MaterializeError::Overflow)?;
    let total = usize::try_from(total_frames).map_err(|_| MaterializeError::Overflow)?;
    let blocks = block_plan(total)?;
    let bytes_per_sample = usize::try_from(format.bits_per_sample)
        .map_err(|_| MaterializeError::Overflow)?
        .div_ceil(8);

    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|_| MaterializeError::Encode)?;
    let mut stream_info = StreamInfo::new(
        format.sample_rate as usize,
        channels,
        format.bits_per_sample as usize,
    )
    .map_err(|_| MaterializeError::Encode)?;

    let mut file = create_private_file(output_path).map_err(|_| MaterializeError::Io)?;
    let mut header_sink = ByteSink::new();
    write_flac_header(&mut header_sink, &stream_info)?;
    let header_len = header_sink.as_slice().len();
    file.write_all(header_sink.as_slice())
        .map_err(|_| MaterializeError::Io)?;

    let mut feed = SegmentFeed::new(root, relative_paths, records, channels);
    let mut pcm_md5 = Md5::new();
    let mut frame_number = 0_usize;
    let mut frames_written = 0_u64;
    let mut min_frame_bytes = usize::MAX;
    let mut max_frame_bytes = 0_usize;
    let workers = encode_workers();
    for batch_plan in blocks.chunks(workers * BLOCKS_PER_WORKER) {
        let mut batch = Vec::with_capacity(batch_plan.len());
        for &block_len in batch_plan {
            let samples = feed.take_frames(block_len)?;
            for sample in &samples {
                // Matches the FLAC `STREAMINFO.md5sum` convention: the raw,
                // little-endian, interleaved PCM bytes actually encoded, with no
                // padding (every block here is fed at its exact, final length).
                pcm_md5.update(&sample.to_le_bytes()[..bytes_per_sample]);
            }
            batch.push(samples);
        }
        let frames = encode_frames(
            &config,
            &stream_info,
            channels,
            &batch,
            frame_number,
            workers,
        )?;
        for (frame_bytes, block_len) in frames.iter().zip(batch_plan) {
            min_frame_bytes = min_frame_bytes.min(frame_bytes.len());
            max_frame_bytes = max_frame_bytes.max(frame_bytes.len());
            file.write_all(frame_bytes)
                .map_err(|_| MaterializeError::Io)?;
            frame_number = frame_number
                .checked_add(1)
                .ok_or(MaterializeError::Overflow)?;
            frames_written = frames_written
                .checked_add(*block_len as u64)
                .ok_or(MaterializeError::Overflow)?;
        }
    }

    if let Some(&fixed_block) = blocks.first() {
        // RFC 9639 §8.2: fixed-blocksize streams set min_block_size == max_block_size
        // (the final block, including the sole block of a 1..=63-frame stream, may
        // be shorter than the fixed size declared in STREAMINFO).
        let stream_block_size = fixed_block.max(MIN_FLAC_BLOCK);
        stream_info
            .set_block_sizes(stream_block_size, stream_block_size)
            .map_err(|_| MaterializeError::Encode)?;
    }
    if max_frame_bytes > 0 {
        stream_info
            .set_frame_sizes(min_frame_bytes, max_frame_bytes)
            .map_err(|_| MaterializeError::Encode)?;
    }
    stream_info.set_total_samples(
        usize::try_from(frames_written).map_err(|_| MaterializeError::Overflow)?,
    );
    let digest: [u8; 16] = pcm_md5.finalize().into();
    stream_info.set_md5_digest(&digest);

    let mut final_header_sink = ByteSink::new();
    write_flac_header(&mut final_header_sink, &stream_info)?;
    // `STREAMINFO` is a fixed-size metadata block: this must never change.
    if final_header_sink.as_slice().len() != header_len {
        return Err(MaterializeError::Encode);
    }
    file.flush().map_err(|_| MaterializeError::Io)?;
    file.seek(SeekFrom::Start(0))
        .map_err(|_| MaterializeError::Io)?;
    file.write_all(final_header_sink.as_slice())
        .map_err(|_| MaterializeError::Io)?;
    file.flush().map_err(|_| MaterializeError::Io)?;
    drop(file);
    sync_file(output_path).map_err(|_| MaterializeError::Io)?;

    // Hash/size reopen verification: never trust the in-memory encode state.
    let mut reopened = open_no_follow(output_path).map_err(|_| MaterializeError::Io)?;
    let sha256 = hash_reader(&mut reopened)?;
    let disk_bytes = reopened.metadata().map_err(|_| MaterializeError::Io)?.len();

    Ok(MaterializedArtifact {
        relative_path: canonical_name,
        bytes: disk_bytes,
        sha256,
        frames: frames_written,
        sample_rate: format.sample_rate,
        channels: format.channels,
    })
}
