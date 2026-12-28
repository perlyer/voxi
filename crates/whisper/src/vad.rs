use std::{fs::File, io, path::Path};

pub const WHISPER_SAMPLE_RATE: usize = 16_000;
pub const CAPTURE_SAMPLE_RATE: usize = 48_000;
const FRAME_SAMPLES_16K: usize = 320; // 20ms @ 16kHz
const FRAME_MS: u64 = 20;

#[derive(Clone, Copy, Debug)]
pub struct VadConfig {
    pub rms_threshold: f32,
    pub min_speech_ms: u64,
    pub min_silence_ms: u64,
    pub pad_ms: u64,
    pub max_segment_ms: u64,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            rms_threshold: 0.012,
            min_speech_ms: 250,
            min_silence_ms: 550,
            pad_ms: 200,
            max_segment_ms: 25_000,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpeechSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub pcm: Vec<i16>,
}

/// Downsamples interleaved `f32` PCM from 48 kHz (any channel count) to 16 kHz mono `i16`.
pub fn downsample_48k_to_16k_mono(samples: &[f32], channels: usize) -> Vec<i16> {
    if channels == 0 || samples.is_empty() {
        return Vec::new();
    }
    let frames = samples.len() / channels;
    let out_len = frames / 3;
    let mut out = Vec::with_capacity(out_len);
    for idx in 0..out_len {
        let mut acc = 0.0_f32;
        for step in 0..3 {
            let base = (idx * 3 + step) * channels;
            let mut ch_sum = 0.0_f32;
            for ch in 0..channels {
                ch_sum += samples[base + ch];
            }
            acc += ch_sum / channels as f32;
        }
        let mono = (acc / 3.0).clamp(-1.0, 1.0);
        out.push((mono * i16::MAX as f32).round() as i16);
    }
    out
}

/// Downsamples interleaved `i16` PCM from 48 kHz to 16 kHz mono `i16`.
pub fn downsample_i16_48k_to_16k_mono(samples: &[i16], channels: usize) -> Vec<i16> {
    if channels == 0 || samples.is_empty() {
        return Vec::new();
    }
    let frames = samples.len() / channels;
    let out_len = frames / 3;
    let mut out = Vec::with_capacity(out_len);
    for idx in 0..out_len {
        let mut acc = 0_i64;
        for step in 0..3 {
            let base = (idx * 3 + step) * channels;
            let mut ch_sum = 0_i64;
            for ch in 0..channels {
                ch_sum += i64::from(samples[base + ch]);
            }
            acc += ch_sum / channels as i64;
        }
        let val = (acc / 3).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        out.push(val);
    }
    out
}

/// Decodes a FLAC file to 16 kHz mono `i16` PCM and returns `(pcm_16k, duration_ms)`.
const MIN_VALID_SAMPLE_RATE: usize = 4_000;
const MAX_VALID_SAMPLE_RATE: usize = 384_000;

/// Streams FLAC blocks incrementally so long 1h-3h recordings avoid multi-GB 48 kHz allocations.
pub fn decode_flac_to_16k_mono(path: &Path) -> Result<(Vec<i16>, u64), io::Error> {
    let file = File::open(path)?;
    let mut reader =
        claxon::FlacReader::new(file).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let info = reader.streaminfo();
    let channels = info.channels as usize;
    let sample_rate = info.sample_rate as usize;
    if channels == 0 || !(MIN_VALID_SAMPLE_RATE..=MAX_VALID_SAMPLE_RATE).contains(&sample_rate) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid FLAC stream info",
        ));
    }

    let down_shift = info.bits_per_sample.saturating_sub(16);
    let up_shift = 16_u32.saturating_sub(info.bits_per_sample);
    let mut total_src_frames = 0_u64;
    let mut block_reader = reader.blocks();
    let mut block_buf = Vec::new();

    if sample_rate == CAPTURE_SAMPLE_RATE {
        let est_16k = info
            .samples
            .map(|s| (s as usize / 3).min(48_000 * 60 * 4))
            .unwrap_or(0);
        let mut pcm_16k = Vec::with_capacity(est_16k);
        let mut carry_i16: Vec<i16> = Vec::new();
        while let Some(block) = block_reader
            .read_next_or_eof(block_buf)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        {
            if (block.channels() as usize) < channels {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FLAC block channel count mismatch",
                ));
            }
            let frames = block.duration() as usize;
            total_src_frames = total_src_frames.saturating_add(frames as u64);
            for frame_idx in 0..frames {
                for ch in 0..channels {
                    let raw = block.sample(ch as u32, frame_idx as u32);
                    let scaled = if down_shift > 0 {
                        raw >> down_shift
                    } else if up_shift > 0 {
                        raw << up_shift
                    } else {
                        raw
                    };
                    carry_i16.push(scaled.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
                }
            }
            let consumable = (carry_i16.len() / (channels * 3)) * (channels * 3);
            if consumable > 0 {
                pcm_16k.extend(downsample_i16_48k_to_16k_mono(
                    &carry_i16[..consumable],
                    channels,
                ));
                carry_i16.drain(..consumable);
            }
            block_buf = block.into_buffer();
        }
        let duration_ms = (total_src_frames * 1_000) / sample_rate as u64;
        return Ok((pcm_16k, duration_ms));
    }

    if sample_rate == WHISPER_SAMPLE_RATE && channels == 1 {
        let est = info
            .samples
            .map(|s| (s as usize).min(16_000 * 60 * 4))
            .unwrap_or(0);
        let mut pcm_16k = Vec::with_capacity(est);
        while let Some(block) = block_reader
            .read_next_or_eof(block_buf)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
        {
            if (block.channels() as usize) < channels {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "FLAC block channel count mismatch",
                ));
            }
            let frames = block.duration() as usize;
            total_src_frames = total_src_frames.saturating_add(frames as u64);
            for frame_idx in 0..frames {
                let raw = block.sample(0, frame_idx as u32);
                let scaled = if down_shift > 0 {
                    raw >> down_shift
                } else if up_shift > 0 {
                    raw << up_shift
                } else {
                    raw
                };
                pcm_16k.push(scaled.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
            }
            block_buf = block.into_buffer();
        }
        let duration_ms = (total_src_frames * 1_000) / sample_rate as u64;
        return Ok((pcm_16k, duration_ms));
    }

    let est_mono = info
        .samples
        .map(|s| (s as usize).min(48_000 * 60 * 4))
        .unwrap_or(0);
    let mut mono_i16 = Vec::with_capacity(est_mono);
    while let Some(block) = block_reader
        .read_next_or_eof(block_buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
    {
        if (block.channels() as usize) < channels {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "FLAC block channel count mismatch",
            ));
        }
        let frames = block.duration() as usize;
        total_src_frames = total_src_frames.saturating_add(frames as u64);
        for frame_idx in 0..frames {
            let mut sum = 0_i64;
            for ch in 0..channels {
                let raw = block.sample(ch as u32, frame_idx as u32);
                let scaled = if down_shift > 0 {
                    raw >> down_shift
                } else if up_shift > 0 {
                    raw << up_shift
                } else {
                    raw
                };
                sum += i64::from(scaled.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16);
            }
            mono_i16.push((sum / channels as i64) as i16);
        }
        block_buf = block.into_buffer();
    }
    let duration_ms = (total_src_frames * 1_000) / sample_rate as u64;
    let pcm_16k = resample_linear_i16_to_16k_mono(&mono_i16, 1, sample_rate);
    Ok((pcm_16k, duration_ms))
}

fn resample_linear_i16_to_16k_mono(samples: &[i16], channels: usize, src_rate: usize) -> Vec<i16> {
    let frames = samples.len() / channels;
    if frames == 0 {
        return Vec::new();
    }
    let mono: Vec<f32> = samples
        .chunks_exact(channels)
        .map(|frame| {
            let sum: i64 = frame.iter().map(|&s| i64::from(s)).sum();
            sum as f32 / (channels as f32 * i16::MAX as f32)
        })
        .collect();

    let out_len = ((frames as u64 * WHISPER_SAMPLE_RATE as u64) / src_rate as u64) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * (src_rate as f64) / (WHISPER_SAMPLE_RATE as f64);
        let lo = (src_pos.floor() as usize).min(mono.len() - 1);
        let hi = (lo + 1).min(mono.len() - 1);
        let frac = (src_pos - lo as f64) as f32;
        let v = mono[lo] * (1.0 - frac) + mono[hi] * frac;
        out.push((v.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16);
    }
    out
}

/// Encodes 16 kHz mono `i16` PCM into a standard 44-byte RIFF/WAVE payload.
pub fn encode_wav_16k_mono(pcm: &[i16]) -> Vec<u8> {
    const MAX_WAV_DATA_BYTES: u32 = (u32::MAX - 36) & !1;
    let max_samples = (MAX_WAV_DATA_BYTES / 2) as usize;
    let clamped_pcm = &pcm[..pcm.len().min(max_samples)];
    let data_bytes = (clamped_pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&(WHISPER_SAMPLE_RATE as u32).to_le_bytes());
    out.extend_from_slice(&(WHISPER_SAMPLE_RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in clamped_pcm {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn frame_rms_i16(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = frame
        .iter()
        .map(|&s| {
            let f = f64::from(s) / f64::from(i16::MAX);
            f * f
        })
        .sum();
    (sum_sq / frame.len() as f64).sqrt() as f32
}

/// Segments 16 kHz mono PCM into timestamped speech regions, skipping silence.
pub fn segment_speech(pcm_16k: &[i16], config: VadConfig) -> Vec<SpeechSegment> {
    if pcm_16k.is_empty() {
        return Vec::new();
    }
    let total_frames = pcm_16k.len() / FRAME_SAMPLES_16K;
    if total_frames == 0 {
        return Vec::new();
    }

    let min_speech_frames = (config.min_speech_ms / FRAME_MS).max(1) as usize;
    let min_silence_frames = (config.min_silence_ms / FRAME_MS).max(1) as usize;
    let pad_frames = (config.pad_ms / FRAME_MS) as usize;
    let max_segment_frames =
        (config.max_segment_ms / FRAME_MS).max(min_speech_frames as u64) as usize;

    let active: Vec<bool> = (0..total_frames)
        .map(|idx| {
            let start = idx * FRAME_SAMPLES_16K;
            frame_rms_i16(&pcm_16k[start..start + FRAME_SAMPLES_16K]) >= config.rms_threshold
        })
        .collect();

    let mut raw_spans: Vec<(usize, usize, bool, bool)> = Vec::new();
    let mut in_speech = false;
    let mut speech_start = 0_usize;
    let mut continued_from_cut = false;
    let mut silence_run = 0_usize;

    for (idx, &is_active) in active.iter().enumerate() {
        if !in_speech {
            if is_active {
                in_speech = true;
                speech_start = idx;
                silence_run = 0;
            } else {
                continued_from_cut = false;
            }
        } else if is_active {
            silence_run = 0;
            if idx - speech_start + 1 >= max_segment_frames {
                raw_spans.push((speech_start, idx + 1, continued_from_cut, true));
                in_speech = false;
                continued_from_cut = true;
            }
        } else {
            silence_run += 1;
            if silence_run >= min_silence_frames {
                let end = idx + 1 - silence_run;
                if continued_from_cut || end.saturating_sub(speech_start) >= min_speech_frames {
                    raw_spans.push((speech_start, end, continued_from_cut, false));
                }
                in_speech = false;
                continued_from_cut = false;
                silence_run = 0;
            }
        }
    }

    if in_speech {
        let end = total_frames - silence_run;
        if continued_from_cut || end.saturating_sub(speech_start) >= min_speech_frames {
            raw_spans.push((speech_start, end, continued_from_cut, false));
        }
    }

    let mut segments = Vec::with_capacity(raw_spans.len());
    for (start_frame, end_frame, cut_start, cut_end) in raw_spans {
        let padded_start = if cut_start {
            start_frame
        } else {
            start_frame.saturating_sub(pad_frames)
        };
        let padded_end = if cut_end {
            end_frame
        } else {
            (end_frame + pad_frames).min(total_frames)
        };
        let start_sample = padded_start * FRAME_SAMPLES_16K;
        let end_sample = (padded_end * FRAME_SAMPLES_16K).min(pcm_16k.len());
        segments.push(SpeechSegment {
            start_ms: padded_start as u64 * FRAME_MS,
            end_ms: padded_end as u64 * FRAME_MS,
            pcm: pcm_16k[start_sample..end_sample].to_vec(),
        });
    }
    segments
}

/// Stateful per-track VAD for live streaming transcription during calls.
pub struct LiveVadTracker {
    config: VadConfig,
    carry_48k: Vec<f32>,
    pending_pcm: Vec<i16>,
    processed_frames: usize,
    dropped_48k_frames_rem: usize,
    pre_roll: std::collections::VecDeque<Vec<i16>>,
    utterance_frames: Vec<i16>,
    utterance_start_frame: usize,
    active_speech_frames: usize,
    in_speech: bool,
    silence_frames: usize,
}

impl LiveVadTracker {
    pub fn new(config: VadConfig) -> Self {
        Self {
            config,
            carry_48k: Vec::new(),
            pending_pcm: Vec::new(),
            processed_frames: 0,
            dropped_48k_frames_rem: 0,
            pre_roll: std::collections::VecDeque::new(),
            utterance_frames: Vec::new(),
            utterance_start_frame: 0,
            active_speech_frames: 0,
            in_speech: false,
            silence_frames: 0,
        }
    }

    /// Advances the internal timeline by `dropped_samples` interleaved 48 kHz samples that were
    /// dropped due to backpressure, flushing any active partial utterance so subsequent turn
    /// timestamps remain anchored to real recording time.
    pub fn advance_dropped_48k_pcm(
        &mut self,
        dropped_samples: usize,
        channels: usize,
    ) -> Option<SpeechSegment> {
        if channels == 0 || dropped_samples == 0 {
            return None;
        }
        let flushed = self.flush();
        self.pre_roll.clear();
        let total_48k_frames = self
            .dropped_48k_frames_rem
            .saturating_add(dropped_samples / channels);
        // 1 VAD frame = 20ms = 960 frames @ 48 kHz.
        const VAD_FRAME_48K: usize = CAPTURE_SAMPLE_RATE / (1_000 / FRAME_MS as usize);
        let skipped_vad_frames = total_48k_frames / VAD_FRAME_48K;
        self.dropped_48k_frames_rem = total_48k_frames % VAD_FRAME_48K;
        self.processed_frames = self.processed_frames.saturating_add(skipped_vad_frames);
        flushed
    }

    pub fn push_48k_pcm(&mut self, samples: &[f32], channels: usize) -> Vec<SpeechSegment> {
        if channels == 0 || samples.is_empty() {
            return Vec::new();
        }
        self.carry_48k.extend_from_slice(samples);
        let group = channels * 3;
        let consumable = (self.carry_48k.len() / group) * group;
        if consumable == 0 {
            return Vec::new();
        }
        let downsampled = downsample_48k_to_16k_mono(&self.carry_48k[..consumable], channels);
        self.carry_48k.drain(..consumable);
        self.push_16k_pcm(&downsampled)
    }

    pub fn push_16k_pcm(&mut self, samples_16k: &[i16]) -> Vec<SpeechSegment> {
        self.pending_pcm.extend_from_slice(samples_16k);
        let mut emitted = Vec::new();
        let pad_frames = (self.config.pad_ms / FRAME_MS).max(1) as usize;
        let min_speech_frames = (self.config.min_speech_ms / FRAME_MS).max(1) as usize;
        let min_silence_frames = (self.config.min_silence_ms / FRAME_MS).max(1) as usize;
        let max_frames =
            (self.config.max_segment_ms / FRAME_MS).max(min_speech_frames as u64) as usize;

        let mut offset = 0;
        while offset + FRAME_SAMPLES_16K <= self.pending_pcm.len() {
            let frame = &self.pending_pcm[offset..offset + FRAME_SAMPLES_16K];
            let active = frame_rms_i16(frame) >= self.config.rms_threshold;

            if !self.in_speech {
                if active {
                    self.in_speech = true;
                    self.silence_frames = 0;
                    self.active_speech_frames = 1;
                    let pre_count = self.pre_roll.len();
                    self.utterance_start_frame = self.processed_frames.saturating_sub(pre_count);
                    self.utterance_frames.clear();
                    for pre in self.pre_roll.drain(..) {
                        self.utterance_frames.extend_from_slice(&pre);
                    }
                    self.utterance_frames.extend_from_slice(frame);
                } else {
                    if self.pre_roll.len() >= pad_frames {
                        self.pre_roll.pop_front();
                    }
                    self.pre_roll.push_back(frame.to_vec());
                }
            } else {
                self.utterance_frames.extend_from_slice(frame);
                if active {
                    self.silence_frames = 0;
                    self.active_speech_frames += 1;
                } else {
                    self.silence_frames += 1;
                }

                let current_frames = self.utterance_frames.len() / FRAME_SAMPLES_16K;
                let reached_silence = self.silence_frames >= min_silence_frames;
                let reached_max = current_frames >= max_frames;

                if reached_silence || reached_max {
                    if self.active_speech_frames >= min_speech_frames {
                        let trim_silence = self.silence_frames.saturating_sub(pad_frames);
                        let keep_frames = current_frames.saturating_sub(trim_silence);
                        let mut pcm = std::mem::take(&mut self.utterance_frames);
                        pcm.truncate(keep_frames * FRAME_SAMPLES_16K);
                        let start_ms = self.utterance_start_frame as u64 * FRAME_MS;
                        let end_ms = start_ms + keep_frames as u64 * FRAME_MS;
                        emitted.push(SpeechSegment {
                            start_ms,
                            end_ms,
                            pcm,
                        });
                    } else {
                        self.utterance_frames.clear();
                    }
                    self.in_speech = false;
                    self.silence_frames = 0;
                    self.active_speech_frames = 0;
                }
            }

            self.processed_frames += 1;
            offset += FRAME_SAMPLES_16K;
        }

        if offset > 0 {
            self.pending_pcm.drain(..offset);
        }
        emitted
    }

    pub fn flush(&mut self) -> Option<SpeechSegment> {
        let min_speech_frames = (self.config.min_speech_ms / FRAME_MS).max(1) as usize;
        self.pending_pcm.clear();
        self.carry_48k.clear();
        if self.in_speech && self.active_speech_frames >= min_speech_frames {
            let total_frames = self.utterance_frames.len() / FRAME_SAMPLES_16K;
            let start_ms = self.utterance_start_frame as u64 * FRAME_MS;
            let end_ms = start_ms + total_frames as u64 * FRAME_MS;
            self.in_speech = false;
            self.silence_frames = 0;
            self.active_speech_frames = 0;
            return Some(SpeechSegment {
                start_ms,
                end_ms,
                pcm: std::mem::take(&mut self.utterance_frames),
            });
        }
        self.in_speech = false;
        self.silence_frames = 0;
        self.active_speech_frames = 0;
        self.utterance_frames.clear();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_48k_stereo_to_16k_mono_exact_ratio() {
        // 3 stereo frames @ 48kHz = 6 f32 samples -> 1 mono sample @ 16kHz
        let input = vec![
            0.5, 0.5, 0.5, 0.5, 0.5, 0.5, -0.5, -0.5, -0.5, -0.5, -0.5, -0.5,
        ];
        let out = downsample_48k_to_16k_mono(&input, 2);
        assert_eq!(out.len(), 2);
        assert!(out[0] > 16000);
        assert!(out[1] < -16000);
    }

    #[test]
    fn encodes_valid_wav_header() {
        let wav = encode_wav_16k_mono(&[100, -100, 0]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 6);
    }

    #[test]
    fn vad_skips_silence_and_splits_two_utterances() {
        let mut pcm = vec![0_i16; 16_000]; // 1s silence
        pcm.extend(vec![10_000_i16; 8_000]); // 0.5s speech
        pcm.extend(vec![0_i16; 16_000]); // 1s silence
        pcm.extend(vec![12_000_i16; 8_000]); // 0.5s speech
        pcm.extend(vec![0_i16; 8_000]); // 0.5s silence

        let segments = segment_speech(&pcm, VadConfig::default());
        assert_eq!(segments.len(), 2);
        assert!(segments[0].start_ms >= 750 && segments[0].end_ms <= 1800);
        assert!(segments[1].start_ms >= 2250 && segments[1].end_ms <= 3300);

        let silence_only = vec![0_i16; 32_000];
        assert!(segment_speech(&silence_only, VadConfig::default()).is_empty());
    }

    #[test]
    fn live_vad_emits_on_silence_and_flush() {
        let mut tracker = LiveVadTracker::new(VadConfig {
            min_silence_ms: 400,
            max_segment_ms: 15_000,
            ..VadConfig::default()
        });
        assert!(tracker.push_16k_pcm(&vec![10_000_i16; 8_000]).is_empty());
        let emitted = tracker.push_16k_pcm(&vec![0_i16; 9_600]);
        assert_eq!(emitted.len(), 1);
        assert!(tracker.push_16k_pcm(&vec![9_000_i16; 6_400]).is_empty());
        assert!(tracker.flush().is_some());
    }

    #[test]
    fn segment_speech_clears_continued_from_cut_after_silence() {
        let cfg = VadConfig {
            min_speech_ms: 200,
            min_silence_ms: 200,
            pad_ms: 100,
            max_segment_ms: 400,
            rms_threshold: 0.01,
        };
        let mut pcm = Vec::new();
        // Exactly 400ms active speech -> triggers max_segment_frames cut.
        pcm.extend(vec![10_000_i16; 16_000 * 400 / 1000]);
        // Followed immediately by 400ms silence -> must clear continued_from_cut.
        pcm.extend(vec![0_i16; 16_000 * 400 / 1000]);
        // Followed by a tiny 40ms transient (< min_speech_ms 200ms) -> must be ignored!
        pcm.extend(vec![10_000_i16; 16_000 * 40 / 1000]);
        pcm.extend(vec![0_i16; 16_000 * 400 / 1000]);
        // Followed by real 300ms speech -> must receive 100ms pre-roll padding (start <= 1140ms).
        pcm.extend(vec![10_000_i16; 16_000 * 300 / 1000]);
        pcm.extend(vec![0_i16; 16_000 * 400 / 1000]);

        let segments = segment_speech(&pcm, cfg);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].start_ms, 0);
        assert_eq!(segments[0].end_ms, 400);
        // Second real speech starts at 1240ms; with 100ms pre-roll padding -> 1140ms.
        assert_eq!(segments[1].start_ms, 1140);
    }

    #[test]
    fn live_vad_preserves_timestamps_across_dropped_48k_chunks() {
        let mut tracker = LiveVadTracker::new(VadConfig {
            min_silence_ms: 400,
            max_segment_ms: 15_000,
            ..VadConfig::default()
        });
        // Drop 5 seconds of stereo 48 kHz audio (5 * 48_000 * 2 samples).
        assert!(tracker.advance_dropped_48k_pcm(5 * 48_000 * 2, 2).is_none());
        // Push 0.5s active speech + 0.6s silence.
        assert!(tracker.push_16k_pcm(&vec![10_000_i16; 8_000]).is_empty());
        let emitted = tracker.push_16k_pcm(&vec![0_i16; 9_600]);
        assert_eq!(emitted.len(), 1);
        assert!(
            emitted[0].start_ms >= 5_000,
            "expected start_ms >= 5000 after 5s drop, got {}",
            emitted[0].start_ms
        );
    }
}
