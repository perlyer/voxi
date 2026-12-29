use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use flacenc::{
    bitsink::ByteSink, component::BitRepr, config::Encoder as FlacConfig, error::Verify,
    source::MemSource,
};
use rubato::{FftFixedIn, Resampler};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error as SymphoniaError,
    formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

const MIN_VALID_SAMPLE_RATE: u32 = 4_000;
const MAX_VALID_SAMPLE_RATE: u32 = 384_000;
const MAX_FFMPEG_PCM_BYTES: usize = 1024 * 1024 * 1024;
const MAX_SYMPHONIA_MONO_SAMPLES: usize = MAX_FFMPEG_PCM_BYTES / std::mem::size_of::<f32>();
const MAX_IMPORT_DURATION_SECS: u64 = 6 * 3600;
const FFMPEG_DECODE_TIMEOUT: Duration = Duration::from_secs(180);

fn max_symphonia_mono_samples_for_rate(sample_rate: u32) -> usize {
    let by_duration = u64::from(sample_rate).saturating_mul(MAX_IMPORT_DURATION_SECS);
    usize::try_from(by_duration)
        .unwrap_or(usize::MAX)
        .min(MAX_SYMPHONIA_MONO_SAMPLES)
}

fn check_decoded_sample_cap(current: usize, incoming: usize, cap: usize) -> Result<(), String> {
    if current.saturating_add(incoming) > cap {
        return Err(format!(
            "Decoded audio exceeds maximum allowed size ({cap} mono samples)"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct DecodedAudioImport {
    pub pcm_48k_mono: Vec<f32>,
    pub pcm_16k_i16: Vec<i16>,
    pub duration_ms: u64,
}

/// Decodes common audio/video files (`.mp3`, `.m4a`, `.mp4`, `.wav`, `.flac`, `.ogg`, `.aiff`,
/// `.aac`, `.mov`, and `.webm`/`.opus` via local `ffmpeg` fallback) into mono 48 kHz (for native
/// Voxi FLAC storage/playback) and mono 16 kHz (for ASR).
pub fn decode_audio_file(path: &Path) -> Result<DecodedAudioImport, String> {
    match decode_with_symphonia(path) {
        Ok(decoded) => Ok(decoded),
        Err(symphonia_err) => {
            if !path.is_file() || symphonia_err.contains("exceeds maximum allowed size") {
                return Err(symphonia_err);
            }
            decode_with_ffmpeg(path, &symphonia_err)
        }
    }
}

fn decode_with_symphonia(path: &Path) -> Result<DecodedAudioImport, String> {
    let file = File::open(path).map_err(|e| format!("Open audio file: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Unsupported or corrupted audio format: {e}"))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| {
            t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL
                && t.codec_params.sample_rate.is_some()
        })
        .ok_or_else(|| "No audio track found in file".to_owned())?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| "Unknown sample rate in audio file".to_owned())?;
    if !(MIN_VALID_SAMPLE_RATE..=MAX_VALID_SAMPLE_RATE).contains(&sample_rate) {
        return Err(format!(
            "Unsupported audio sample rate {sample_rate} Hz (expected {MIN_VALID_SAMPLE_RATE}..={MAX_VALID_SAMPLE_RATE} Hz)"
        ));
    }

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Unsupported audio codec: {e}"))?;

    let mut mono_samples: Vec<f32> = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let max_mono_samples = max_symphonia_mono_samples_for_rate(sample_rate);

    loop {
        let packet = match format.next_packet() {
            Ok(pkt) => pkt,
            Err(SymphoniaError::IoError(err)) if err.kind() == io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => return Err(format!("Read audio packet failed: {err}")),
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(err) => return Err(format!("Decode audio packet failed: {err}")),
        };

        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let frames = decoded.frames();
        check_decoded_sample_cap(mono_samples.len(), frames, max_mono_samples)?;
        let capacity = decoded.capacity() as u64;

        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(capacity, spec));
        if buf.capacity() < frames * channels {
            *buf = SampleBuffer::<f32>::new(capacity, spec);
        }
        buf.copy_interleaved_ref(decoded);

        let interleaved = buf.samples();
        if channels == 1 {
            mono_samples.extend_from_slice(interleaved);
        } else {
            let inv = 1.0 / (channels as f32);
            for frame in interleaved.chunks_exact(channels) {
                let sum: f32 = frame.iter().copied().sum();
                mono_samples.push(sum * inv);
            }
        }
    }

    if mono_samples.is_empty() {
        return Err("Audio file contains no decodable samples".to_owned());
    }

    let pcm_48k_mono = resample_mono(&mono_samples, sample_rate, 48_000)?;
    let pcm_16k_f32 = resample_mono(&mono_samples, sample_rate, 16_000)?;
    drop(mono_samples);
    let pcm_16k_i16: Vec<i16> = pcm_16k_f32
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect();
    let duration_ms = ((pcm_48k_mono.len() as u64) * 1_000) / 48_000;

    Ok(DecodedAudioImport {
        pcm_48k_mono,
        pcm_16k_i16,
        duration_ms,
    })
}

fn safe_ffmpeg_input_path(path: &Path) -> PathBuf {
    if path.is_relative() && path.to_string_lossy().starts_with('-') {
        Path::new(".").join(path)
    } else {
        path.to_path_buf()
    }
}

fn run_command_stdout_bounded(
    mut cmd: Command,
    max_stdout_bytes: usize,
    timeout: Duration,
) -> Result<Vec<u8>, Result<String, io::ErrorKind>> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Err(Err(e.kind())),
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let overflowed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let overflowed_reader = std::sync::Arc::clone(&overflowed);

    let stdout_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let limit = max_stdout_bytes.saturating_add(1) as u64;
            let _ = (&mut pipe).take(limit).read_to_end(&mut buf);
            if buf.len() > max_stdout_bytes {
                overflowed_reader.store(true, std::sync::atomic::Ordering::Release);
                buf.truncate(max_stdout_bytes);
            }
        }
        buf
    });
    let stderr_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            let _ = pipe.take(64 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if overflowed.load(std::sync::atomic::Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            drop(stdout_reader);
            drop(stderr_reader);
            return Err(Ok(format!(
                "Decoded audio exceeds maximum allowed size ({} bytes)",
                max_stdout_bytes
            )));
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    drop(stdout_reader);
                    drop(stderr_reader);
                    return Err(Ok(format!(
                        "ffmpeg decode timed out after {}s",
                        timeout.as_secs()
                    )));
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                drop(stdout_reader);
                drop(stderr_reader);
                return Err(Ok(format!("ffmpeg wait failed: {e}")));
            }
        }
    };

    let stdout_bytes = stdout_reader.join().unwrap_or_default();
    let stderr_bytes = stderr_reader.join().unwrap_or_default();

    if overflowed.load(std::sync::atomic::Ordering::Acquire) {
        return Err(Ok(format!(
            "Decoded audio exceeds maximum allowed size ({} bytes)",
            max_stdout_bytes
        )));
    }
    if !status.success() {
        let stderr_msg = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();
        return Err(Ok(if stderr_msg.is_empty() {
            format!("ffmpeg exited with {status}")
        } else {
            format!("ffmpeg decode failed: {stderr_msg}")
        }));
    }
    Ok(stdout_bytes)
}

fn decode_with_ffmpeg(path: &Path, symphonia_err: &str) -> Result<DecodedAudioImport, String> {
    let safe_path = safe_ffmpeg_input_path(path);
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error", "-i"])
        .arg(&safe_path)
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let raw_bytes =
        match run_command_stdout_bounded(cmd, MAX_FFMPEG_PCM_BYTES, FFMPEG_DECODE_TIMEOUT) {
            Ok(bytes) => bytes,
            Err(Err(io::ErrorKind::NotFound)) => {
                let is_webm_opus = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("webm") || ext.eq_ignore_ascii_case("opus")
                    });
                if is_webm_opus {
                    return Err("WebM/Opus import requires ffmpeg installed on PATH".to_owned());
                }
                return Err(symphonia_err.to_owned());
            }
            Err(Err(kind)) => {
                return Err(format!("{symphonia_err} (ffmpeg launch failed: {kind:?})"));
            }
            Err(Ok(msg)) => {
                return Err(msg);
            }
        };

    let pcm_48k_mono: Vec<f32> = raw_bytes
        .chunks_exact(4)
        .map(|chunk| {
            let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        })
        .collect();
    if pcm_48k_mono.is_empty() {
        return Err("Audio file contains no decodable samples".to_owned());
    }
    let pcm_16k_i16 = crate::vad::downsample_48k_to_16k_mono(&pcm_48k_mono, 1);
    let duration_ms = ((pcm_48k_mono.len() as u64) * 1_000) / 48_000;
    Ok(DecodedAudioImport {
        pcm_48k_mono,
        pcm_16k_i16,
        duration_ms,
    })
}

fn resample_mono(input: &[f32], from_rate: u32, to_rate: u32) -> Result<Vec<f32>, String> {
    if from_rate == to_rate || input.is_empty() {
        return Ok(input.to_vec());
    }
    let chunk_size = 1024usize;
    let mut resampler =
        FftFixedIn::<f32>::new(from_rate as usize, to_rate as usize, chunk_size, 2, 1)
            .map_err(|e| format!("Init resampler ({from_rate} -> {to_rate}): {e}"))?;

    let expected_len = ((input.len() as u64) * (to_rate as u64) / (from_rate as u64)) as usize;
    let mut output = Vec::with_capacity(expected_len + chunk_size);
    let mut offset = 0usize;

    while offset + chunk_size <= input.len() {
        let wave_in = [&input[offset..offset + chunk_size]];
        let wave_out = resampler
            .process(&wave_in, None)
            .map_err(|e| format!("Resample chunk failed: {e}"))?;
        output.extend_from_slice(&wave_out[0]);
        offset += chunk_size;
    }

    if offset < input.len() {
        let remaining = &input[offset..];
        let wave_in = [remaining];
        let wave_out = resampler
            .process_partial(Some(&wave_in), None)
            .map_err(|e| format!("Resample tail failed: {e}"))?;
        output.extend_from_slice(&wave_out[0]);
    }
    if let Ok(flushed) = resampler.process_partial::<&[f32]>(None, None) {
        output.extend_from_slice(&flushed[0]);
    }

    Ok(output)
}

/// Encodes mono 48 kHz float32 PCM to a standard 16-bit FLAC file compatible with Voxi's player & storage.
pub fn write_mono_48k_flac(path: &Path, pcm_48k: &[f32]) -> Result<(), String> {
    let i32_samples: Vec<i32> = pcm_48k
        .iter()
        .map(|&s| {
            let clamped = s.clamp(-1.0, 1.0);
            (clamped * 32767.0).round() as i32
        })
        .collect();

    let source = MemSource::from_samples(&i32_samples, 1, 16, 48_000);
    let config = FlacConfig::default()
        .into_verified()
        .map_err(|(_, e)| format!("Verify FLAC config: {e}"))?;
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| format!("Encode FLAC: {e:?}"))?;
    let mut sink = ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| format!("Serialize FLAC stream: {e:?}"))?;
    std::fs::write(path, sink.as_slice()).map_err(|e| format!("Write FLAC file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn encodes_and_decodes_imported_flac_roundtrip() {
        let dir = TempDir::new().unwrap();
        let flac_path = dir.path().join("sample.flac");
        let samples: Vec<f32> = (0..48_000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 48_000.0).sin() * 0.4)
            .collect();
        write_mono_48k_flac(&flac_path, &samples).unwrap();

        let decoded = decode_audio_file(&flac_path).unwrap();
        assert!(decoded.duration_ms >= 950 && decoded.duration_ms <= 1050);
        assert!(decoded.pcm_16k_i16.len() >= 15_000 && decoded.pcm_16k_i16.len() <= 17_000);
    }

    #[test]
    fn safe_ffmpeg_input_path_neutralizes_leading_dash() {
        assert_eq!(
            safe_ffmpeg_input_path(Path::new("-evil.opus")),
            PathBuf::from("./-evil.opus")
        );
        assert_eq!(
            safe_ffmpeg_input_path(Path::new("normal.webm")),
            PathBuf::from("normal.webm")
        );
        assert_eq!(
            safe_ffmpeg_input_path(Path::new("/abs/-dash.webm")),
            PathBuf::from("/abs/-dash.webm")
        );
    }

    #[test]
    fn rejects_invalid_wav_sample_rate_before_resampling() {
        let dir = TempDir::new().unwrap();
        let wav_path = dir.path().join("tiny_rate.wav");
        // Minimal valid 1-sample RIFF/WAVE with sample_rate = 1 Hz.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&1u32.to_le_bytes()); // 1 Hz (out of range!)
        wav.extend_from_slice(&2u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&2u32.to_le_bytes());
        wav.extend_from_slice(&0i16.to_le_bytes());
        std::fs::write(&wav_path, &wav).unwrap();

        let err = decode_with_symphonia(&wav_path).unwrap_err();
        assert!(err.contains("sample rate"), "unexpected err: {err}");
    }

    #[cfg(unix)]
    #[test]
    fn bounded_command_enforces_byte_cap_and_timeout() {
        let mut big = Command::new("sh");
        big.args(["-c", "head -c 2048 /dev/zero"]);
        let err = run_command_stdout_bounded(big, 128, Duration::from_secs(2)).unwrap_err();
        assert!(matches!(err, Ok(msg) if msg.contains("maximum allowed size")));

        let mut slow = Command::new("sh");
        slow.args(["-c", "exec sleep 10"]);
        let err = run_command_stdout_bounded(slow, 1024, Duration::from_millis(120)).unwrap_err();
        assert!(matches!(err, Ok(msg) if msg.contains("timed out")));
    }

    #[test]
    fn symphonia_sample_cap_bounds_high_rate_and_long_files() {
        assert_eq!(
            max_symphonia_mono_samples_for_rate(384_000),
            MAX_SYMPHONIA_MONO_SAMPLES
        );
        assert_eq!(
            max_symphonia_mono_samples_for_rate(8_000),
            8_000 * MAX_IMPORT_DURATION_SECS as usize
        );
        assert!(check_decoded_sample_cap(100, 50, 150).is_ok());
        let err = check_decoded_sample_cap(100, 51, 150).unwrap_err();
        assert!(err.contains("exceeds maximum allowed size"), "got {err}");
    }
}
