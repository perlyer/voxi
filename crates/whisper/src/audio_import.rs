use std::{fs::File, io, path::Path};

use flacenc::{
    bitsink::ByteSink, component::BitRepr, config::Encoder as FlacConfig, error::Verify,
    source::MemSource,
};
use rubato::{FftFixedIn, Resampler};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error as SymphoniaError,
    formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

#[derive(Clone, Debug)]
pub struct DecodedAudioImport {
    pub pcm_48k_mono: Vec<f32>,
    pub pcm_16k_i16: Vec<i16>,
    pub duration_ms: u64,
}

/// Decodes any common audio/video file (`.mp3`, `.m4a`, `.mp4`, `.wav`, `.flac`, `.ogg`, `.aiff`)
/// into mono 48 kHz (for native Voxi FLAC storage/playback) and mono 16 kHz (for ASR).
pub fn decode_audio_file(path: &Path) -> Result<DecodedAudioImport, String> {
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

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Unsupported audio codec: {e}"))?;

    let mut mono_samples: Vec<f32> = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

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
        let capacity = decoded.capacity() as u64;

        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<f32>::new(capacity, spec));
        if buf.capacity() < decoded.frames() * channels {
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
}
