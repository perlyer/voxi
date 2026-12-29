use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use voxi_domain::ConversationId;

use super::{AUDIO_CACHE_DIR, MAX_CACHED_CONVERSATIONS};

pub(super) type DecodeLockMap = Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>;

pub(super) fn lock_for_path(locks: &DecodeLockMap, path: &Path) -> Arc<Mutex<()>> {
    let mut map = locks.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        map.entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

pub(super) fn prune_decode_locks(locks: &DecodeLockMap, keep_dir: Option<&Path>) {
    let mut map = locks.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|path, lock| {
        keep_dir.is_some_and(|dir| path.starts_with(dir))
            || Arc::strong_count(lock) > 1
            || path.is_file()
    });
}

fn write_wav_header<W: Write>(
    writer: &mut W,
    sample_rate: u32,
    channels: u16,
    data_bytes: u32,
) -> io::Result<()> {
    let byte_rate = sample_rate
        .saturating_mul(u32::from(channels))
        .saturating_mul(2);
    let block_align = channels.saturating_mul(2);
    let riff_size = data_bytes.saturating_add(36);

    writer.write_all(b"RIFF")?;
    writer.write_all(&riff_size.to_le_bytes())?;
    writer.write_all(b"WAVE")?;
    writer.write_all(b"fmt ")?;
    writer.write_all(&16u32.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?;
    writer.write_all(&channels.to_le_bytes())?;
    writer.write_all(&sample_rate.to_le_bytes())?;
    writer.write_all(&byte_rate.to_le_bytes())?;
    writer.write_all(&block_align.to_le_bytes())?;
    writer.write_all(&16u16.to_le_bytes())?;
    writer.write_all(b"data")?;
    writer.write_all(&data_bytes.to_le_bytes())
}

fn decode_flac_to_wav(src: &Path, dst: &Path) -> io::Result<()> {
    let parent = dst
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing cache directory"))?;
    fs::create_dir_all(parent)?;

    let mut reader = claxon::FlacReader::open(src)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("FLAC open: {e}")))?;
    let info = reader.streaminfo();
    let channels = info.channels as usize;
    let src_rate = info.sample_rate;
    if channels == 0 || src_rate == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid FLAC streaminfo",
        ));
    }
    let shift = info.bits_per_sample.saturating_sub(16);
    let downsample_2x = src_rate == 48_000;
    let out_rate = if downsample_2x { 24_000 } else { src_rate };

    let tmp_path = dst.with_extension("wav.tmp");
    let decode_result = (|| -> io::Result<()> {
        let mut writer = BufWriter::with_capacity(64 * 1024, File::create(&tmp_path)?);
        write_wav_header(&mut writer, out_rate, 1, 0)?;

        let mut data_bytes: u64 = 0;
        let mut pending_sample: Option<i16> = None;
        let mut block_reader = reader.blocks();
        let mut block_buf = Vec::new();
        let mut byte_buf = Vec::with_capacity(32 * 1024);

        loop {
            let next = block_reader.read_next_or_eof(block_buf).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("FLAC block: {e}"))
            })?;
            let Some(block) = next else {
                break;
            };
            if (block.channels() as usize) < channels {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FLAC block channel count mismatch",
                ));
            }

            let frames = block.duration() as usize;
            byte_buf.clear();
            for frame_idx in 0..frames {
                let mut sum: i64 = 0;
                for ch in 0..channels {
                    let raw = block.sample(ch as u32, frame_idx as u32);
                    let s16 = if shift > 0 { raw >> shift } else { raw };
                    sum += i64::from(s16.clamp(i16::MIN as i32, i16::MAX as i32));
                }
                let mono = (sum / channels as i64) as i16;

                if downsample_2x {
                    match pending_sample.take() {
                        Some(prev) => {
                            let avg = ((i32::from(prev) + i32::from(mono)) / 2) as i16;
                            byte_buf.extend_from_slice(&avg.to_le_bytes());
                        }
                        None => {
                            pending_sample = Some(mono);
                        }
                    }
                } else {
                    byte_buf.extend_from_slice(&mono.to_le_bytes());
                }
            }

            if !byte_buf.is_empty() {
                data_bytes = data_bytes.saturating_add(byte_buf.len() as u64);
                writer.write_all(&byte_buf)?;
            }
            block_buf = block.into_buffer();
        }

        if let Some(last) = pending_sample.take() {
            data_bytes = data_bytes.saturating_add(2);
            writer.write_all(&last.to_le_bytes())?;
        }

        writer.flush()?;
        let mut file = writer.into_inner().map_err(|e| e.into_error())?;
        let clamped_bytes = u32::try_from(data_bytes).unwrap_or(u32::MAX - 36);
        file.seek(SeekFrom::Start(0))?;
        write_wav_header(&mut file, out_rate, 1, clamped_bytes)?;
        file.flush()?;
        drop(file);

        fs::rename(&tmp_path, dst)?;
        Ok(())
    })();
    if decode_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    decode_result
}

pub(super) fn prune_audio_cache(
    cache_root: &Path,
    keep: usize,
    protected_dir: Option<&Path>,
    locks: &DecodeLockMap,
) {
    let Ok(entries) = fs::read_dir(cache_root) else {
        return;
    };
    let active_dirs: std::collections::HashSet<PathBuf> = {
        let map = locks.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .filter(|(_, lock)| Arc::strong_count(lock) > 1)
            .filter_map(|(path, _)| path.parent().map(Path::to_path_buf))
            .collect()
    };
    let mut dirs: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_dir() {
                return None;
            }
            let path = entry.path();
            if protected_dir.is_some_and(|p| p == path) || active_dirs.contains(&path) {
                return None;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();
    if dirs.len() < keep {
        return;
    }
    dirs.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, path) in dirs.into_iter().skip(keep.saturating_sub(1)) {
        let _ = fs::remove_dir_all(path);
    }
}

/// Ensures `<data_root>/audio-cache/<conv_id>/<track_stem>.wav` exists and is fresh for
/// `<data_root>/recordings/<conv_id>/<track_stem>.flac`. Public for verification & tests.
pub fn ensure_cached_wav(
    data_root: &Path,
    conv_id: ConversationId,
    track_stem: &str,
    locks: &DecodeLockMap,
) -> io::Result<PathBuf> {
    let src_path = data_root
        .join("recordings")
        .join(conv_id.to_string())
        .join(format!("{track_stem}.flac"));
    let src_meta = fs::metadata(&src_path)?;
    if !src_meta.is_file() || src_meta.len() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Audio track not found",
        ));
    }

    let cache_root = data_root.join(AUDIO_CACHE_DIR);
    let cache_path = cache_root
        .join(conv_id.to_string())
        .join(format!("{track_stem}.wav"));

    let path_lock = lock_for_path(locks, &cache_path);
    let _guard = path_lock.lock().unwrap_or_else(|e| e.into_inner());

    if let Ok(cache_meta) = fs::metadata(&cache_path) {
        let src_mtime = src_meta.modified().ok();
        let cache_mtime = cache_meta.modified().ok();
        let fresh = match (src_mtime, cache_mtime) {
            (Some(s), Some(c)) => c >= s,
            _ => true,
        };
        if cache_meta.is_file() && cache_meta.len() > 44 && fresh {
            return Ok(cache_path);
        }
    }

    decode_flac_to_wav(&src_path, &cache_path)?;
    prune_audio_cache(
        &cache_root,
        MAX_CACHED_CONVERSATIONS,
        cache_path.parent(),
        locks,
    );
    prune_decode_locks(locks, cache_path.parent());
    Ok(cache_path)
}
