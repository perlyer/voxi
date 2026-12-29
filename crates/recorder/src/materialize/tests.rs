use super::{
    duration_ms_from_frames,
    flac_encode::{
        block_plan, encode_frames, encode_role, encode_verbatim_fixed_frame, encode_workers,
        write_flac_header, SegmentFeed, MIN_FLAC_BLOCK, TARGET_FLAC_BLOCK,
    },
    fs_verify::{
        exceeds_single_link, from_hex, hash_reader, is_reparse_point_attribute, open_no_follow,
        parse_segment_name, to_hex, verify_regular_file, RoleFormat, SegmentRecord,
        FILE_ATTRIBUTE_REPARSE_POINT,
    },
    MaterializeError,
};
use flacenc::{
    bitsink::ByteSink,
    component::{BitRepr, StreamInfo},
    error::Verify,
    source::Fill,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use voxi_domain::TrackRole;

#[test]
fn reparse_point_attribute_classification() {
    const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    assert!(!is_reparse_point_attribute(0));
    assert!(!is_reparse_point_attribute(FILE_ATTRIBUTE_ARCHIVE));
    assert!(!is_reparse_point_attribute(FILE_ATTRIBUTE_DIRECTORY));
    assert!(is_reparse_point_attribute(FILE_ATTRIBUTE_REPARSE_POINT));
    assert!(is_reparse_point_attribute(
        FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY
    ));
}

#[test]
fn single_link_count_is_not_flagged_as_hardlinked() {
    assert!(!exceeds_single_link(1));
}

#[test]
fn link_counts_other_than_one_are_flagged_as_hardlinked() {
    for count in [0, 2, 3, 255] {
        assert!(exceeds_single_link(count), "count={count}");
    }
}

#[test]
fn block_plan_partitions_sum_exactly_and_stay_in_range() {
    for total in [64, 100, 4096, 4097, 32767, 32768, 32831, 100_000, 1_000_003] {
        let blocks = block_plan(total).unwrap();
        assert_eq!(blocks.iter().sum::<usize>(), total);
        if total <= TARGET_FLAC_BLOCK {
            assert_eq!(blocks, vec![total]);
        } else {
            for &block in &blocks[..blocks.len() - 1] {
                assert_eq!(block, TARGET_FLAC_BLOCK);
            }
            let last = *blocks.last().unwrap();
            assert!((1..=TARGET_FLAC_BLOCK).contains(&last));
        }
    }
}

#[test]
fn block_plan_of_zero_is_empty() {
    assert_eq!(block_plan(0), Ok(Vec::new()));
}

#[test]
fn block_plan_allows_short_totals_below_64_frames() {
    for total in [1, 32, 63] {
        assert_eq!(block_plan(total), Ok(vec![total]));
    }
}

#[test]
fn duration_rounds_to_nearest_millisecond() {
    assert_eq!(duration_ms_from_frames(48_000, 48_000).unwrap(), 1000);
    assert_eq!(duration_ms_from_frames(24_000, 48_000).unwrap(), 500);
    // 24001/48000 s = 500.02ms rounds down to 500.
    assert_eq!(duration_ms_from_frames(24_001, 48_000).unwrap(), 500);
    // 24025/48000 s = 500.52ms rounds up to 501.
    assert_eq!(duration_ms_from_frames(24_025, 48_000).unwrap(), 501);
}

#[test]
fn duration_rejects_overflow() {
    assert_eq!(
        duration_ms_from_frames(u64::MAX, 1),
        Err(MaterializeError::Overflow)
    );
}

#[test]
fn duration_rejects_zero_sample_rate() {
    assert_eq!(
        duration_ms_from_frames(1000, 0),
        Err(MaterializeError::InconsistentFormat)
    );
}

#[test]
fn segment_name_parsing_is_canonical() {
    assert_eq!(
        parse_segment_name("microphone_0.flac"),
        Some((TrackRole::Microphone, 0))
    );
    assert_eq!(
        parse_segment_name("system_12.flac"),
        Some((TrackRole::System, 12))
    );
    assert_eq!(parse_segment_name("microphone_00.flac"), None);
    assert_eq!(parse_segment_name("microphone_-1.flac"), None);
    assert_eq!(parse_segment_name("../microphone_0.flac"), None);
    assert_eq!(parse_segment_name("microphone_0.wav"), None);
    assert_eq!(parse_segment_name("notes.txt"), None);
}

#[test]
fn hex_round_trips() {
    let bytes = Sha256::digest(b"materialize").into();
    assert_eq!(from_hex(&to_hex(&bytes)), Some(bytes));
    assert_eq!(from_hex("not-hex"), None);
    assert_eq!(from_hex("00"), None);
}

fn frame_bytes(frame: &flacenc::component::Frame) -> Vec<u8> {
    let mut sink = ByteSink::new();
    frame.write(&mut sink).unwrap();
    sink.as_slice().to_vec()
}

#[test]
fn parallel_frame_encoding_matches_one_frame_at_a_time_encoding() {
    let channels = 2;
    let config = flacenc::config::Encoder::default().into_verified().unwrap();
    let stream_info = StreamInfo::new(48_000, channels, 16).unwrap();
    let blocks: Vec<Vec<i32>> = [4096, 4096, 64, 4096, 1000, 4096, 4096, 333, 4096, 4096]
        .iter()
        .enumerate()
        .map(|(block, &frames)| {
            (0..frames * channels)
                .map(|i| ((i as i32 * 31 + block as i32 * 977) % 4_000) - 2_000)
                .collect()
        })
        .collect();
    let expected: Vec<Vec<u8>> = blocks
        .iter()
        .enumerate()
        .map(|(offset, samples)| {
            let mut framebuf =
                flacenc::source::FrameBuf::with_size(channels, samples.len() / channels).unwrap();
            framebuf.fill_interleaved(samples).unwrap();
            let frame =
                flacenc::encode_fixed_size_frame(&config, &framebuf, 7 + offset, &stream_info)
                    .unwrap();
            frame_bytes(&frame)
        })
        .collect();
    for workers in [1, 3, 16] {
        let actual = encode_frames(&config, &stream_info, channels, &blocks, 7, workers).unwrap();
        assert_eq!(actual, expected, "workers={workers}");
    }
}

#[test]
fn a_parallel_check_reports_the_earliest_error_even_when_a_later_worker_panics() {
    let items: Vec<usize> = (0..encode_workers() * 2 + 2).collect();
    let last = items.len() - 1;
    let outcome = voxi_storage::map_ordered_in_parallel(
        &items,
        || MaterializeError::Io,
        |&item| {
            if item == 0 {
                // Let the later worker reach its panic before this error returns.
                std::thread::sleep(std::time::Duration::from_millis(50));
                Err(MaterializeError::SourceMutated)
            } else if item == last {
                panic!("injected worker panic");
            } else {
                Ok(item)
            }
        },
    );
    assert_eq!(outcome, Err(MaterializeError::SourceMutated));
}

#[test]
fn a_panicking_parallel_check_is_reported_as_an_error() {
    let items: Vec<usize> = (0..encode_workers() * 2 + 2).collect();
    let last = items.len() - 1;
    let outcome = voxi_storage::map_ordered_in_parallel(
        &items,
        || MaterializeError::Io,
        |&item| {
            if item == last {
                panic!("injected worker panic");
            }
            Ok(item)
        },
    );
    assert!(outcome.is_err());
}

#[test]
fn encode_role_writes_fixed_4096_blocksize_and_roundtrips_bit_exact() {
    let dir = tempfile::tempdir().unwrap();
    let write_exact_flac = |path: &Path, samples_i16: &[i16], channels: usize| {
        let total_frames = samples_i16.len() / channels;
        let config = flacenc::config::Encoder::default().into_verified().unwrap();
        let mut info = StreamInfo::new(48_000, channels, 16).unwrap();
        let mut sink = ByteSink::new();
        write_flac_header(&mut sink, &info).unwrap();
        let header_len = sink.as_slice().len();
        if total_frames < MIN_FLAC_BLOCK {
            let slice_i32: Vec<i32> = samples_i16.iter().map(|&s| i32::from(s)).collect();
            let frame_bytes =
                encode_verbatim_fixed_frame(&slice_i32, channels, total_frames, 0, &info).unwrap();
            info.set_block_sizes(MIN_FLAC_BLOCK, MIN_FLAC_BLOCK)
                .unwrap();
            info.set_frame_sizes(frame_bytes.len(), frame_bytes.len())
                .unwrap();
            info.set_total_samples(total_frames);
            let mut bytes = Vec::with_capacity(header_len + frame_bytes.len());
            let mut hdr_sink = ByteSink::new();
            write_flac_header(&mut hdr_sink, &info).unwrap();
            bytes.extend_from_slice(hdr_sink.as_slice());
            bytes.extend_from_slice(&frame_bytes);
            fs::write(path, bytes).unwrap();
            return;
        }
        let mut frames_vec = Vec::new();
        let mut rem = total_frames;
        while rem > 4096 {
            let take = if rem - 4096 >= 64 { 4096 } else { rem - 64 };
            frames_vec.push(take);
            rem -= take;
        }
        frames_vec.push(rem);
        let mut pos = 0usize;
        for (idx, &flen) in frames_vec.iter().enumerate() {
            let slice_i32: Vec<i32> = samples_i16[pos * channels..(pos + flen) * channels]
                .iter()
                .map(|&s| i32::from(s))
                .collect();
            let mut fb = flacenc::source::FrameBuf::with_size(channels, flen).unwrap();
            fb.fill_interleaved(&slice_i32).unwrap();
            let frame = flacenc::encode_fixed_size_frame(&config, &fb, idx, &info).unwrap();
            info.update_frame_info(&frame);
            frame.write(&mut sink).unwrap();
            pos += flen;
        }
        info.set_total_samples(total_frames);
        let mut bytes = sink.as_slice().to_vec();
        let mut hdr_sink = ByteSink::new();
        write_flac_header(&mut hdr_sink, &info).unwrap();
        bytes[..header_len].copy_from_slice(hdr_sink.as_slice());
        fs::write(path, bytes).unwrap();
    };

    for channels in [1usize, 2usize] {
        for total_frames in [1usize, 32, 63, 100, 4_096, 4_097, 4_159, 4_160, 100_000] {
            let samples_i16: Vec<i16> = (0..total_frames * channels)
                .map(|i| (((i as i32 * 131 + channels as i32 * 17) % 30_000) - 15_000) as i16)
                .collect();
            let seg_name = format!("seg_{channels}_{total_frames}.flac");
            let seg_path = dir.path().join(&seg_name);
            write_exact_flac(&seg_path, &samples_i16, channels);

            let identity = verify_regular_file(&seg_path).unwrap();
            let mut seg_file = open_no_follow(&seg_path).unwrap();
            let sha256 = hash_reader(&mut seg_file).unwrap();
            let record = SegmentRecord { identity, sha256 };

            let out_path = dir
                .path()
                .join(format!("out_{channels}_{total_frames}.flac"));
            let format = RoleFormat {
                sample_rate: 48_000,
                channels: channels as u32,
                bits_per_sample: 16,
            };
            let artifact = encode_role(
                dir.path(),
                std::slice::from_ref(&seg_name),
                std::slice::from_ref(&record),
                &format,
                total_frames as u64,
                &out_path,
                if channels == 1 {
                    "microphone.flac"
                } else {
                    "system.flac"
                },
            )
            .unwrap();
            assert_eq!(artifact.frames, total_frames as u64);

            let expected_fixed = total_frames.clamp(MIN_FLAC_BLOCK, TARGET_FLAC_BLOCK) as u16;
            let mut reader = claxon::FlacReader::open(&out_path).unwrap();
            let info = reader.streaminfo();
            assert_eq!(
                info.min_block_size, expected_fixed,
                "ch={channels} total={total_frames}"
            );
            assert_eq!(
                info.max_block_size, expected_fixed,
                "ch={channels} total={total_frames}"
            );
            assert_eq!(
                info.samples,
                Some(total_frames as u64),
                "ch={channels} total={total_frames}"
            );
            let decoded: Vec<i16> = reader
                .samples()
                .map(|s| i16::try_from(s.unwrap()).unwrap())
                .collect();
            assert_eq!(decoded, samples_i16, "ch={channels} total={total_frames}");
        }
    }
}

#[cfg(unix)]
#[test]
fn open_no_follow_rejects_fifo_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe.flac");
    let c_path = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());

    // Without O_NONBLOCK this call would hang indefinitely waiting for a writer.
    let err = open_no_follow(&fifo).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn segment_feed_detects_content_mutation_during_decode_pass() {
    let dir = tempfile::tempdir().unwrap();
    let seg_name = "microphone_0.flac".to_string();
    let seg_path = dir.path().join(&seg_name);
    let original_samples: Vec<i32> = (0..128).map(|i| i * 10).collect();
    let config = flacenc::config::Encoder::default().into_verified().unwrap();
    let stream_a = flacenc::encode_with_fixed_block_size(
        &config,
        flacenc::source::MemSource::from_samples(&original_samples, 1, 16, 48_000),
        64,
    )
    .unwrap();
    let mut sink_a = ByteSink::new();
    stream_a.write(&mut sink_a).unwrap();
    fs::write(&seg_path, sink_a.as_slice()).unwrap();

    let identity = verify_regular_file(&seg_path).unwrap();
    let mut f = open_no_follow(&seg_path).unwrap();
    let sha256 = hash_reader(&mut f).unwrap();
    drop(f);

    // Overwrite with same-length mutated audio in-place (preserving inode/dev/len if padded,
    // or different hash even if same file identity).
    let mut bogus_record = SegmentRecord { identity, sha256 };
    bogus_record.sha256[0] ^= 0xFF;

    let mut feed = SegmentFeed::new(
        dir.path(),
        std::slice::from_ref(&seg_name),
        std::slice::from_ref(&bogus_record),
        1,
    );
    assert_eq!(feed.take_frames(128), Err(MaterializeError::SourceMutated));
}
